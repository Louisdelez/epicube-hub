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
pub async fn install_game(
    api: &Api,
    paths: &Paths,
    slug: &str,
    version: &GameVersionInfo,
    preserve: &[String],
    control: Arc<Control>,
    report: Report,
) -> Result<Done> {
    // Les mods installés par le joueur survivent aux mises à jour du jeu, comme ses sauvegardes.
    let mut preserve = preserve.to_vec();
    if !preserve.iter().any(|p| p == MODS_DIR) {
        preserve.push(MODS_DIR.to_string());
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
        if let Some(list) = chunks::read_list(&archive)? {
            let options = chunks::Options::default();
            let outcome = chunks::install(final_dir, list, Some(&version.version), &preserve, control, report, options).await?;
            return Ok(Done {
                game: InstalledGame { version: version.version.clone(), executable: outcome.executable, preserve },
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
    remove_except(&dir, "", &kept).context("suppression impossible (jeu en cours ?)")
}

/// Efface le dossier `dir` (chemin `rel` dans le jeu), sauf ce qui est à conserver.
fn remove_except(dir: &Path, rel: &str, kept: &Kept) -> io::Result<()> {
    if !kept.below(rel) {
        return fs::remove_dir_all(dir);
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
            fs::remove_file(&path).or_else(|_| fs::remove_dir(&path))?;
        } else {
            fs::remove_file(&path)?;
        }
    }
    // Il n'y avait finalement rien à conserver ici.
    if fs::read_dir(dir)?.next().is_none() {
        fs::remove_dir(dir)?;
    }
    Ok(())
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
