//! Téléchargement vérifié, installation des jeux, lancement et mise à jour d'Epicube Hub.

use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use epicube_hub_shared::{GameVersionInfo, HubRelease};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::{
    api::Api,
    chunks::{self, Control},
    config::{InstalledGame, Paths},
};

/// Télécharge le corps de `res` vers `dest` en vérifiant la taille et l'empreinte SHA-256.
async fn download_verified(
    res: reqwest::Response,
    dest: &Path,
    expected_size: i64,
    expected_sha256: &str,
    mut progress: impl FnMut(u64, u64),
) -> Result<()> {
    let total = res.content_length().unwrap_or(expected_size.max(0) as u64);
    let mut file = tokio::fs::File::create(dest).await?;
    let mut hasher = Sha256::new();
    let mut done = 0u64;
    let mut last = Instant::now();
    let mut stream = res.bytes_stream();
    progress(0, total);
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.context("téléchargement interrompu")?;
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
        done += chunk.len() as u64;
        if last.elapsed() >= Duration::from_millis(50) {
            last = Instant::now();
            progress(done, total);
        }
    }
    file.flush().await?;
    drop(file);
    progress(done, total);

    if done != expected_size as u64 {
        bail!("téléchargement incomplet ({done} octets reçus sur {expected_size})");
    }
    if !hex::encode(hasher.finalize()).eq_ignore_ascii_case(expected_sha256) {
        bail!("le fichier téléchargé est corrompu (empreinte SHA-256 incorrecte)");
    }
    Ok(())
}

/// Où en est une installation, pour l'écran. Les nombres sont des octets.
pub enum Step {
    /// Téléchargement de l'archive du jeu.
    Downloading { done: u64, total: u64 },
    Extracting,
    /// Installation par morceaux : relecture de ce qui est déjà sur le disque.
    Checking { done: u64, total: u64 },
    /// Installation par morceaux : téléchargement de ce qui manque.
    Fetching { done: u64, total: u64 },
    /// Installation par morceaux : mise en place des nouveaux fichiers.
    Placing,
}

pub type Report = Arc<dyn Fn(Step) + Send + Sync>;

/// Résultat d'une installation ou d'une réparation.
pub struct Done {
    pub game: InstalledGame,
    /// Fichiers remplacés ou ajoutés (jeux installés par morceaux).
    pub rebuilt: usize,
}

/// Dossier des mods d'un jeu, toujours conservé.
const MODS_DIR: &str = "mods";

/// Éléments du dossier d'un jeu qui appartiennent au joueur : sauvegardes, réglages, mods. Ce sont
/// des chemins à n'importe quelle profondeur (« saves », « MonJeu/Saved »), comparés comme le fait
/// Windows, sans tenir compte des majuscules.
pub struct Kept(Vec<String>);

impl Kept {
    pub fn new(preserve: &[String]) -> Self {
        let usable = |path: &String| !path.split('/').any(|part| matches!(part, "" | "." | ".."));
        Self(preserve.iter().map(|p| Self::key(p)).filter(usable).collect())
    }

    fn key(path: &str) -> String {
        path.replace('\\', "/").trim_start_matches("./").trim_matches('/').to_lowercase()
    }

    /// Vrai si `path` (relatif au dossier du jeu) est l'un de ces éléments, ou se trouve dedans.
    pub fn contains(&self, path: &str) -> bool {
        let path = Self::key(path);
        self.0.iter().any(|kept| path.strip_prefix(kept.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')))
    }

    /// Vrai si l'un de ces éléments se trouve plus bas dans le dossier `dir` (vide : celui du jeu).
    fn below(&self, dir: &str) -> bool {
        let dir = Self::key(dir);
        self.0.iter().any(|kept| dir.is_empty() || kept.strip_prefix(dir.as_str()).is_some_and(|rest| rest.starts_with('/')))
    }
}

/// Installe ou met à jour un jeu ; `report` suit l'avancement. Les éléments de `preserve`
/// (sauvegardes, réglages) présents dans l'ancienne installation sont conservés.
///
/// Un gros jeu se publie par morceaux : son archive ne contient qu'une liste, et la suite se passe
/// dans `chunks`. `control` permet alors de mettre en pause, ou d'arrêter puis de reprendre.
///
/// Le jeu va dans le dossier de jeux de `paths`. `elsewhere` : les dossiers de jeux des autres
/// disques, où une ancienne installation a pu laisser les sauvegardes du joueur.
#[allow(clippy::too_many_arguments)]
pub async fn install_game(
    api: &Api,
    paths: &Paths,
    slug: &str,
    version: &GameVersionInfo,
    preserve: &[String],
    elsewhere: Vec<PathBuf>,
    control: Arc<Control>,
    report: Report,
) -> Result<Done> {
    // Les mods installés par le joueur survivent aux mises à jour du jeu, comme ses sauvegardes.
    let mut preserve = preserve.to_vec();
    if !preserve.iter().any(|p| p == MODS_DIR) {
        preserve.push(MODS_DIR.to_string());
    }
    if let Some(library) = paths.library() {
        // Seul le dossier de jeux est créé : si le disque a été débranché entre-temps, rien ne
        // doit s'écrire à sa place sur le disque système.
        if !library.is_dir() {
            fs::create_dir(library).with_context(|| format!("impossible de créer {}", library.display()))?;
        }
    }
    let archive = paths.downloads_dir().join(format!("{slug}.part"));
    let result = async {
        // L'archive vient soit de GitHub (adresse directe), soit du serveur Epicube Hub.
        let res = match &version.download_url {
            Some(url) => api.download_external(url).await,
            None => api.download_game(slug, &version.version).await,
        }
        .map_err(|e| anyhow::anyhow!(e.message))?;
        let r = report.clone();
        download_verified(res, &archive, version.size_bytes, &version.sha256, move |done, total| {
            r(Step::Downloading { done, total })
        })
        .await?;

        let final_dir = paths.game_dir(slug);
        let (to, keep, name) = (final_dir.clone(), preserve.clone(), slug.to_string());
        tokio::task::spawn_blocking(move || {
            elsewhere.iter().try_for_each(|games| bring_saves(&games.join(&name), &to, &keep))
        })
        .await?
        .context("vos sauvegardes n'ont pas pu être déplacées sur ce disque")?;

        if let Some(list) = chunks::read_list(&archive)? {
            let options = chunks::Options::default();
            let outcome = chunks::install(final_dir, list, Some(&version.version), &preserve, control, report, options).await?;
            return Ok(Done {
                game: InstalledGame { version: version.version.clone(), executable: outcome.executable, preserve, library: paths.library().cloned() },
                rebuilt: outcome.rebuilt,
            });
        }

        report(Step::Extracting);
        let staging = paths.games_dir().join(format!(".{slug}.new"));
        let backup = paths.games_dir().join(format!(".{slug}.old"));
        let (archive, executable) = (archive.clone(), version.executable.clone());
        let keep = preserve.clone();
        tokio::task::spawn_blocking(move || {
            extract_and_swap(&archive, &staging, &backup, &final_dir, &executable, &keep)
        })
        .await??;

        Ok(Done {
            game: InstalledGame {
                version: version.version.clone(),
                executable: version.executable.clone(),
                preserve,
                library: paths.library().cloned(),
            },
            rebuilt: 0,
        })
    }
    .await;
    let _ = tokio::fs::remove_file(&archive).await;
    result
}

/// Relit tous les fichiers d'un jeu installé par morceaux et ne retélécharge que ce qui est abîmé.
pub async fn repair_game(paths: &Paths, slug: &str, game: &InstalledGame, control: Arc<Control>, report: Report) -> Result<Done> {
    let dir = paths.game_dir(slug);
    let list = chunks::installed_list(&dir)?;
    let outcome = chunks::install(dir, list, None, &game.preserve, control, report, chunks::Options::default()).await?;
    Ok(Done { game: InstalledGame { executable: outcome.executable, ..game.clone() }, rebuilt: outcome.rebuilt })
}

/// Décompresse une archive `.zip` ou `.tar.gz` (reconnue à ses premiers octets).
/// Les deux bibliothèques refusent les chemins qui sortiraient du dossier de destination.
fn extract_archive(archive: &Path, dest: &Path) -> Result<()> {
    use std::io::Read;
    let mut magic = [0u8; 2];
    fs::File::open(archive)?.read_exact(&mut magic)?;
    match magic {
        [b'P', b'K'] => {
            let mut zip = zip::ZipArchive::new(fs::File::open(archive)?)
                .context("archive du jeu illisible")?;
            zip.extract(dest).context("décompression impossible")?;
        }
        [0x1f, 0x8b] => {
            let gz = flate2::read::GzDecoder::new(fs::File::open(archive)?);
            let mut tar = tar::Archive::new(gz);
            tar.set_preserve_permissions(true);
            for entry in tar.entries().context("décompression impossible")? {
                let mut entry = entry.context("décompression impossible")?;
                // Les archives créées sur macOS contiennent des fichiers de métadonnées
                // « ._nom » inutiles ailleurs : on ne les extrait pas.
                let metadata_only = entry
                    .path()?
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("._"));
                if metadata_only {
                    continue;
                }
                // `unpack_in` refuse les chemins qui sortiraient du dossier de destination.
                entry.unpack_in(dest).context("décompression impossible")?;
            }
        }
        _ => bail!("format d'archive non pris en charge (attendu : .zip ou .tar.gz)"),
    }
    Ok(())
}

/// Si l'archive ne contenait qu'un dossier racine (cas courant), remonte son contenu d'un niveau.
fn hoist_single_root(staging: &Path, exe: &str) -> Result<()> {
    if staging.join(exe).exists() {
        return Ok(());
    }
    let entries: Vec<PathBuf> = fs::read_dir(staging)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            !matches!(
                p.file_name().and_then(|n| n.to_str()),
                Some("__MACOSX" | ".DS_Store")
            )
        })
        .filter(|p| {
            !p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("._"))
        })
        .collect();
    if let [root] = entries.as_slice() {
        if root.is_dir() {
            let tmp = staging.with_extension("hoist");
            if tmp.exists() {
                fs::remove_dir_all(&tmp)?;
            }
            fs::rename(root, &tmp)?;
            fs::remove_dir_all(staging)?;
            fs::rename(&tmp, staging)?;
        }
    }
    Ok(())
}

/// Décompresse dans un dossier temporaire puis remplace l'ancienne installation. Un échec en
/// cours de route laisse le jeu déjà installé intact, sauvegardes comprises.
fn extract_and_swap(
    archive: &Path,
    staging: &Path,
    backup: &Path,
    final_dir: &Path,
    exe: &str,
    preserve: &[String],
) -> Result<()> {
    for dir in [staging, backup] {
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
    }
    fs::create_dir_all(staging)?;

    // 1. Préparer la nouvelle version à côté, sans toucher à l'ancienne.
    let prepared = (|| {
        extract_archive(archive, staging)?;
        hoist_single_root(staging, exe)?;
        let exe_path = staging.join(exe);
        if !exe_path.exists() {
            bail!("l'exécutable « {exe} » est absent de l'archive");
        }
        #[cfg(unix)]
        if exe_path.is_file() {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&exe_path)?.permissions();
            perms.set_mode(perms.mode() | 0o755);
            fs::set_permissions(&exe_path, perms)?;
        }
        Ok(())
    })();
    if let Err(e) = prepared {
        let _ = fs::remove_dir_all(staging);
        return Err(e);
    }

    // 2. Mettre l'ancienne version de côté (échoue si le jeu est en cours d'exécution).
    let had_previous = final_dir.exists();
    if had_previous {
        if let Err(e) = fs::rename(final_dir, backup) {
            let _ = fs::remove_dir_all(staging);
            return Err(e).context("impossible de remplacer l'ancienne version (jeu en cours ?)");
        }
    }

    // 3. Reprendre sauvegardes et réglages, puis mettre la nouvelle version en place.
    let swapped = (|| {
        if had_previous {
            for name in preserve {
                let (old, new) = (backup.join(name), staging.join(name));
                if old.exists() {
                    if new.is_dir() {
                        fs::remove_dir_all(&new)?;
                    } else if new.exists() {
                        fs::remove_file(&new)?;
                    } else if let Some(parent) = new.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    fs::rename(&old, &new)?;
                }
            }
        }
        fs::rename(staging, final_dir)?;
        Ok(())
    })();

    match swapped {
        Ok(()) => {
            let _ = fs::remove_dir_all(backup);
            Ok(())
        }
        Err(e) => {
            // Retour arrière : rendre les éléments déjà déplacés, puis restaurer l'ancienne version.
            if had_previous {
                for name in preserve {
                    let (old, new) = (backup.join(name), staging.join(name));
                    if new.exists() && !old.exists() {
                        let _ = fs::rename(&new, &old);
                    }
                }
                if !final_dir.exists() {
                    let _ = fs::rename(backup, final_dir);
                }
            }
            let _ = fs::remove_dir_all(staging);
            Err(e)
        }
    }
}

/// Désinstalle un jeu. Sauf si `wipe` est vrai, les éléments de `preserve` (sauvegardes,
/// réglages) restent sur le disque et seront repris à la prochaine installation.
pub fn uninstall_game(paths: &Paths, slug: &str, preserve: &[String], wipe: bool) -> Result<()> {
    let dir = paths.game_dir(slug);
    if !dir.exists() {
        return Ok(());
    }
    let kept = Kept::new(if wipe { &[] } else { preserve });
    remove_except(&dir, "", &kept).context("suppression impossible (jeu en cours ?)")?;
    // Dernier jeu de ce disque : on n'y laisse pas de dossier vide.
    if let Some(library) = paths.library() {
        let _ = fs::remove_dir(library);
    }
    Ok(())
}

/// Déplace les sauvegardes laissées dans `from` par une désinstallation vers `to`, le dossier du
/// même jeu sur un autre disque. Ne touche à rien si `from` contient encore un vrai jeu (celui d'un
/// autre ordinateur, sur un disque partagé) ou si `to` a déjà les siennes.
fn bring_saves(from: &Path, to: &Path, preserve: &[String]) -> Result<()> {
    if from == to || !from.is_dir() || to.exists() && fs::read_dir(to)?.next().is_some() {
        return Ok(());
    }
    if !only_kept(from, "", &Kept::new(preserve))? {
        return Ok(());
    }
    // Copie à côté, puis mise en place : une copie interrompue ne passe pas pour des sauvegardes.
    let copy = to.with_file_name(format!(".{}.saves", to.file_name().unwrap_or_default().to_string_lossy()));
    if copy.exists() {
        fs::remove_dir_all(&copy)?;
    }
    let copied = copy_dir(from, &copy).and_then(|()| {
        if to.exists() {
            fs::remove_dir(to)?;
        }
        fs::rename(&copy, to)
    });
    if let Err(e) = copied {
        let _ = fs::remove_dir_all(&copy);
        return Err(e.into());
    }
    // Les originaux ne partent qu'une fois la copie en place. S'ils résistent, ils ne gênent pas.
    let _ = fs::remove_dir_all(from);
    Ok(())
}

/// Vrai si `dir` (chemin `rel` dans le jeu) contient des éléments à conserver et rien d'autre.
fn only_kept(dir: &Path, rel: &str, kept: &Kept) -> io::Result<bool> {
    let mut some = false;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if added_by_macos(&entry.file_name()) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let child = if rel.is_empty() { name } else { format!("{rel}/{name}") };
        let ours = kept.contains(&child)
            || entry.file_type()?.is_dir() && kept.below(&child) && only_kept(&entry.path(), &child, kept)?;
        if !ours {
            return Ok(false);
        }
        some = true;
    }
    Ok(some)
}

fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        // Ceux-là seraient recréés, ou non, selon le disque d'arrivée.
        if added_by_macos(&entry.file_name()) {
            continue;
        }
        let (source, target, kind) = (entry.path(), to.join(entry.file_name()), entry.file_type()?);
        if kind.is_dir() {
            copy_dir(&source, &target)?;
        } else if kind.is_symlink() {
            // Suivre un lien copierait autre chose que des sauvegardes, l'ignorer en perdrait.
            #[cfg(unix)]
            std::os::unix::fs::symlink(fs::read_link(&source)?, &target)?;
            #[cfg(not(unix))]
            return Err(io::Error::other(format!("{} est un lien", source.display())));
        } else {
            fs::copy(&source, &target)?;
        }
    }
    Ok(())
}

/// Efface le dossier `dir` (chemin `rel` dans le jeu), sauf ce qui est à conserver.
fn remove_except(dir: &Path, rel: &str, kept: &Kept) -> io::Result<()> {
    if !kept.below(rel) {
        return gone(fs::remove_dir_all(dir));
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let (path, kind) = (entry.path(), entry.file_type()?);
        let name = entry.file_name();
        let child = if rel.is_empty() { name.to_string_lossy().into_owned() } else { format!("{rel}/{}", name.to_string_lossy()) };
        if kept.contains(&child) {
            continue;
        }
        if kind.is_dir() {
            remove_except(&path, &child, kept)?;
        } else if kind.is_symlink() {
            // Windows : un lien vers un dossier s'efface comme un dossier. Sa cible reste intacte.
            gone(fs::remove_file(&path).or_else(|_| fs::remove_dir(&path)))?;
        } else {
            gone(fs::remove_file(&path))?;
        }
    }
    // Il n'y avait finalement rien à conserver ici.
    if fs::read_dir(dir)?.next().is_none() {
        fs::remove_dir(dir)?;
    }
    Ok(())
}

/// Ce qui a déjà disparu est effacé. Sur un disque exFAT ou FAT, macOS range les attributs de « x »
/// dans un fichier « ._x », qui s'en va avec lui.
fn gone(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Fichiers que macOS ajoute lui-même dans les dossiers.
fn added_by_macos(name: &std::ffi::OsStr) -> bool {
    cfg!(target_os = "macos") && (name == ".DS_Store" || name.to_string_lossy().starts_with("._"))
}

/// Démarre le jeu dans son dossier d'installation.
/// `env` : variables remises au jeu (compte du joueur).
pub fn launch_game(
    paths: &Paths,
    slug: &str,
    game: &InstalledGame,
    env: &[(&str, &str)],
) -> Result<Child> {
    let dir = paths.game_dir(slug);
    let exe: PathBuf = dir.join(&game.executable);
    if !exe.exists() {
        bail!("exécutable introuvable : réinstallez le jeu");
    }
    // La sortie du jeu est gardée dans un journal, joint au rapport si la partie finit mal.
    // Sans ce fichier le jeu se lance quand même.
    let log_path = paths.game_log_file(slug);
    let log = fs::File::create(&log_path).ok();
    // Sur macOS, un bundle « .app » se lance avec `open` (-W : attendre sa fermeture).
    let mut cmd = if cfg!(target_os = "macos") && exe.extension().is_some_and(|e| e == "app") {
        let mut c = Command::new("open");
        c.arg("-W");
        if let Some(log) = log.as_ref().and_then(|_| log_path.to_str()) {
            c.args(["--stdout", log, "--stderr", log]);
        }
        // `open` ne transmet pas l'environnement : il faut le lui indiquer explicitement.
        for (name, value) in env {
            c.arg("--env").arg(format!("{name}={value}"));
        }
        c.arg(&exe);
        c
    } else {
        let mut c = Command::new(&exe);
        c.envs(env.iter().copied());
        if let Some((out, err)) = log.and_then(|f| Some((f.try_clone().ok()?, f))) {
            c.stdout(out).stderr(err);
        }
        c
    };
    cmd.current_dir(exe.parent().unwrap_or(&dir));
    cmd.spawn()
        .with_context(|| format!("lancement de {} impossible", exe.display()))
}

/// Vrai si l'application peut remplacer son propre exécutable. Ce n'est pas le cas quand elle
/// est installée par le système (paquet .deb dans /usr/bin, par exemple).
pub fn can_self_update() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(dir) = exe.parent() else {
        return false;
    };
    let probe = dir.join(".epicube-hub-ecriture");
    let writable = fs::File::create(&probe).is_ok();
    let _ = fs::remove_file(&probe);
    writable
}

/// Télécharge la nouvelle version d'Epicube Hub et remplace l'exécutable courant.
pub async fn self_update(
    api: &Api,
    paths: &Paths,
    release: &HubRelease,
    progress: impl FnMut(u64, u64),
) -> Result<()> {
    let tmp = paths.downloads_dir().join("epicube-hub-update.part");
    let result = async {
        // L'exécutable vient de GitHub (adresse directe) ou du serveur Epicube Hub.
        let res = match &release.download_url {
            Some(url) => api.download_external(url).await,
            None => api.download_hub().await,
        }
        .map_err(|e| anyhow::anyhow!(e.message))?;
        download_verified(res, &tmp, release.size_bytes, &release.sha256, progress).await?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))?;
        }
        self_replace::self_replace(&tmp).context("remplacement de l'exécutable impossible")?;
        Ok(())
    }
    .await;
    let _ = tokio::fs::remove_file(&tmp).await;
    result
}

/// Relance Epicube Hub (après une mise à jour) et termine le processus courant.
pub fn restart() -> ! {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).args(std::env::args_os().skip(1)).spawn();
    }
    std::process::exit(0)
}

#[cfg(test)]
mod disk_tests {
    use super::*;

    fn write(path: PathBuf, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn temp() -> PathBuf {
        std::env::temp_dir().join(format!("epicube-hub-test-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn saves_left_by_an_uninstall_follow_the_game_to_another_disk() {
        let root = temp();
        let preserve = vec!["Jeu/Saved".to_string(), "mods".into()];
        let a = Paths::at(root.join("app"));
        let b = a.in_library(Some(root.join("disque/JeuxEpicube")));
        fs::create_dir_all(b.games_dir()).unwrap();
        write(a.game_dir("jeu").join("jeu.exe"), "programme");
        write(a.game_dir("jeu").join("Jeu/Saved/monde/1.sav"), "partie");

        // Encore installé : ce n'est pas un reste, on n'y touche pas.
        bring_saves(&a.game_dir("jeu"), &b.game_dir("jeu"), &preserve).unwrap();
        assert!(!b.game_dir("jeu").exists() && a.game_dir("jeu").join("jeu.exe").exists());

        uninstall_game(&a, "jeu", &preserve, false).unwrap();
        bring_saves(&a.game_dir("jeu"), &b.game_dir("jeu"), &preserve).unwrap();
        assert_eq!(fs::read_to_string(b.game_dir("jeu").join("Jeu/Saved/monde/1.sav")).unwrap(), "partie");
        assert!(!a.game_dir("jeu").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn saves_already_on_the_disk_are_never_replaced() {
        let root = temp();
        let preserve = vec!["saves".to_string()];
        write(root.join("a/jeu/saves/1"), "ancienne");
        write(root.join("b/jeu/saves/1"), "actuelle");
        bring_saves(&root.join("a/jeu"), &root.join("b/jeu"), &preserve).unwrap();
        assert_eq!(fs::read_to_string(root.join("b/jeu/saves/1")).unwrap(), "actuelle");
        assert_eq!(fs::read_to_string(root.join("a/jeu/saves/1")).unwrap(), "ancienne");
        let _ = fs::remove_dir_all(root);
    }

    /// Essai sur un vrai disque : EPICUBE_HUB_DISQUE_ESSAI=/Volumes/CLE (exFAT de préférence).
    /// Sans cette variable, il se fait dans le dossier temporaire.
    #[test]
    fn a_game_with_macos_attributes_uninstalls_and_moves() {
        let root = temp();
        let disk = std::env::var_os("EPICUBE_HUB_DISQUE_ESSAI").map_or_else(|| root.join("disque"), PathBuf::from);
        let app = Paths::at(root.join("app"));
        let paths = app.in_library(Some(disk.join(format!("essai-{}", uuid::Uuid::new_v4()))));
        let preserve = vec!["saves".to_string()];
        let dir = paths.game_dir("jeu");
        for file in ["a.bin", "b.bin", "lib/c.bin", "saves/1"] {
            write(dir.join(file), "contenu");
            #[cfg(target_os = "macos")]
            Command::new("xattr").args(["-w", "ch.epicube.essai", "1"]).arg(dir.join(file)).status().unwrap();
        }
        uninstall_game(&paths, "jeu", &preserve, false).unwrap();
        assert!(!dir.join("a.bin").exists() && !dir.join("lib").exists() && dir.join("saves/1").exists());
        bring_saves(&dir, &app.game_dir("jeu"), &preserve).unwrap();
        assert!(app.game_dir("jeu").join("saves/1").exists() && !dir.exists());
        let _ = fs::remove_dir_all(paths.games_dir());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_last_uninstall_leaves_no_empty_folder_on_the_disk() {
        let root = temp();
        let paths = Paths::at(root.join("app")).in_library(Some(root.join("disque/JeuxEpicube")));
        for slug in ["un", "deux"] {
            write(paths.game_dir(slug).join("jeu"), "programme");
        }
        uninstall_game(&paths, "un", &[], false).unwrap();
        assert!(paths.game_dir("deux").join("jeu").exists());
        uninstall_game(&paths, "deux", &[], false).unwrap();
        assert!(!paths.games_dir().exists() && root.join("disque").exists());
        let _ = fs::remove_dir_all(root);
    }
}
