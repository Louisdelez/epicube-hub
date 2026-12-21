//! Outil en ligne de commande pour publier des jeux et des versions d'Epicube Hub.

use std::{
    fs::File,
    io::{self, Write},
    path::{Path, PathBuf},
};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use epicube_hub_shared::{
    current_platform, ApiError, GithubLinkRequest, Report, ReportStatusRequest, UpsertGameRequest,
    ADMIN_HEADER, REPORT_CLOSED, REPORT_OPEN,
};
use reqwest::blocking::{multipart::Form, Client, Response};
use zip::write::SimpleFileOptions;

#[derive(Parser)]
#[command(about = "Publie des jeux et des mises à jour sur le serveur d'Epicube Hub")]
struct Cli {
    /// Adresse du serveur
    #[arg(long, env = "EPICUBE_HUB_SERVER", default_value = "http://127.0.0.1:8080", global = true)]
    server: String,
    /// Jeton administrateur (ADMIN_TOKEN du serveur)
    #[arg(long, env = "ADMIN_TOKEN", hide_env_values = true, global = true)]
    admin_token: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Crée un jeu ou met à jour son nom / sa description
    Game {
        /// Identifiant court (minuscules, chiffres, tirets), ex. "mon-jeu"
        #[arg(long)]
        slug: String,
        #[arg(long)]
        name: String,
        #[arg(long, default_value = "")]
        description: String,
    },
    /// Lie un jeu aux releases d'un dépôt GitHub : ses versions suivent alors le dépôt
    Github {
        #[arg(long)]
        slug: String,
        /// Dépôt GitHub, ex. "MonCompte/mon-jeu"
        #[arg(long)]
        repo: String,
        /// Nom de l'exécutable dans les archives, sans ".exe" (ajouté sous Windows)
        #[arg(long)]
        executable: String,
        /// Fichier ou dossier du jeu à conserver lors des mises à jour (répétable),
        /// ex. --preserve saves --preserve reglages.cfg
        #[arg(long)]
        preserve: Vec<String>,
    },
    /// Supprime un jeu et toutes ses versions
    DeleteGame {
        #[arg(long)]
        slug: String,
    },
    /// Publie une nouvelle version d'un jeu
    Version {
        #[arg(long)]
        slug: String,
        /// Numéro de version, ex. "1.0.0"
        #[arg(long)]
        version: String,
        /// windows, macos ou linux (par défaut : la plateforme courante)
        #[arg(long, default_value_t = current_platform().to_string())]
        platform: String,
        /// Exécutable à lancer, relatif à la racine du dossier du jeu, ex. "MonJeu.exe"
        #[arg(long)]
        executable: String,
        /// Dossier du jeu à compresser et envoyer
        #[arg(long, conflicts_with = "zip", required_unless_present = "zip")]
        dir: Option<PathBuf>,
        /// Ou bien une archive .zip déjà prête
        #[arg(long)]
        zip: Option<PathBuf>,
        #[arg(long, default_value = "")]
        changelog: String,
    },
    /// Publie un mod dans la bibliothèque d'un jeu (ou sa nouvelle version)
    Mod {
        /// Identifiant du jeu
        #[arg(long, default_value = "epicube-craft")]
        game: String,
        /// Dossier du mod (celui qui contient mod.json), ou son archive .zip
        path: PathBuf,
    },
    /// Retire un mod de la bibliothèque d'un jeu
    DeleteMod {
        #[arg(long, default_value = "epicube-craft")]
        game: String,
        /// Identifiant du mod
        id: String,
    },
    /// Publie une nouvelle version d'Epicube Hub lui-même
    Hub {
        /// Version semver, ex. "0.2.0" (doit correspondre à celle du binaire)
        #[arg(long)]
        version: String,
        #[arg(long, default_value_t = current_platform().to_string())]
        platform: String,
        /// Binaire d'Epicube Hub compilé pour cette plateforme
        #[arg(long)]
        file: PathBuf,
        #[arg(long, default_value = "")]
        notes: String,
    },
    /// Liste les rapports envoyés par les joueurs (plantages et problèmes), les plus récents d'abord
    Reports {
        /// Affiche aussi les rapports déjà traités
        #[arg(long)]
        all: bool,
        /// Ne garde que les rapports de ce jeu
        #[arg(long)]
        slug: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    /// Affiche un rapport en entier : message, rapport du jeu et journal de la partie
    Report {
        /// Identifiant du rapport, ou son début tel que la liste l'affiche
        id: String,
        /// Marque le rapport comme traité
        #[arg(long, conflicts_with_all = ["reopen", "delete"])]
        close: bool,
        /// Rouvre un rapport traité
        #[arg(long, conflicts_with = "delete")]
        reopen: bool,
        /// Supprime le rapport
        #[arg(long)]
        delete: bool,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let token = cli
        .admin_token
        .context("jeton administrateur manquant (--admin-token ou variable ADMIN_TOKEN)")?;
    let base = cli.server.trim_end_matches('/').to_string();
    let client = Client::builder().timeout(None).build()?;

    match cli.command {
        Command::Game {
            slug,
            name,
            description,
        } => {
            let res = client
                .post(format!("{base}/api/admin/games"))
                .header(ADMIN_HEADER, &token)
                .json(&UpsertGameRequest {
                    slug: slug.clone(),
                    name,
                    description,
                    web_url: None,
                    icon_url: None,
                    mobile: None,
                })
                .send()?;
            check(res)?;
            println!("Jeu « {slug} » enregistré.");
        }
        Command::Github {
            slug,
            repo,
            executable,
            preserve,
        } => {
            let res = client
                .post(format!("{base}/api/admin/games/{slug}/github"))
                .header(ADMIN_HEADER, &token)
                .json(&GithubLinkRequest {
                    repo,
                    executable,
                    preserve,
                })
                .send()?;
            let status = res.status();
            let body: serde_json::Value = res.json().unwrap_or_default();
            if !status.is_success() {
                bail!(
                    "le serveur a répondu {status} : {}",
                    body["error"].as_str().unwrap_or("erreur inconnue")
                );
            }
            let targets: Vec<&str> = body["targets"]
                .as_array()
                .map(|a| a.iter().filter_map(|t| t.as_str()).collect())
                .unwrap_or_default();
            println!(
                "« {slug} » suit maintenant {}. Version {} disponible pour : {}.",
                body["repo"].as_str().unwrap_or("le dépôt"),
                body["version"].as_str().unwrap_or("?"),
                if targets.is_empty() { "aucune plateforme reconnue".to_string() } else { targets.join(", ") }
            );
        }
        Command::DeleteGame { slug } => {
            let res = client
                .delete(format!("{base}/api/admin/games/{slug}"))
                .header(ADMIN_HEADER, &token)
                .send()?;
            check(res)?;
            println!("Jeu « {slug} » supprimé.");
        }
        Command::Version {
            slug,
            version,
            platform,
            executable,
            dir,
            zip,
            changelog,
        } => {
            let (archive, temporary) = match (dir, zip) {
                (Some(dir), _) => {
                    if !dir.join(&executable).exists() {
                        bail!(
                            "l'exécutable « {executable} » est introuvable dans {}",
                            dir.display()
                        );
                    }
                    let out = std::env::temp_dir()
                        .join(format!("epicube-hub-publish-{}.zip", std::process::id()));
                    println!("Compression de {} …", dir.display());
                    zip_dir(&dir, &out)?;
                    (out, true)
                }
                (None, Some(zip)) => (zip, false),
                (None, None) => unreachable!("clap exige --dir ou --zip"),
            };
            let size = std::fs::metadata(&archive)?.len();
            println!("Envoi de l'archive ({:.1} Mo) …", size as f64 / 1e6);
            let form = Form::new()
                .text("version", version.clone())
                .text("platform", platform.clone())
                .text("executable", executable)
                .text("changelog", changelog)
                .file("file", &archive)?;
            let res = client
                .post(format!("{base}/api/admin/games/{slug}/versions"))
                .header(ADMIN_HEADER, &token)
                .multipart(form)
                .send();
            if temporary {
                let _ = std::fs::remove_file(&archive);
            }
            check(res?)?;
            println!("« {slug} » {version} publié pour {platform}.");
        }
        Command::Mod { game, path } => {
            let (archive, temporary) = if path.is_dir() {
                let out = std::env::temp_dir().join(format!("epicube-hub-mod-{}.zip", std::process::id()));
                zip_mod(&path, &out)?;
                (out, true)
            } else {
                (path, false)
            };
            let sent = (|| -> Result<String> {
                let manifest = read_mod_manifest(&archive)?;
                let field = |name: &str| manifest[name].as_str().unwrap_or_default().to_string();
                let (id, version) = (field("id"), field("version"));
                let name = if field("name").is_empty() { field("nom") } else { field("name") };
                if id.is_empty() || name.is_empty() || version.is_empty() {
                    bail!("mod.json doit donner « id », « name » et « version »");
                }
                let author = if field("author").is_empty() { field("auteur") } else { field("author") };
                let form = Form::new()
                    .text("id", id.clone())
                    .text("name", name.clone())
                    .text("version", version.clone())
                    .text("description", field("description"))
                    .text("author", author)
                    .file("file", &archive)?;
                check(client.post(format!("{base}/api/admin/games/{game}/mods")).header(ADMIN_HEADER, &token).multipart(form).send()?)?;
                Ok(format!("Mod « {name} » {version} ({id}) publié pour {game}."))
            })();
            if temporary {
                let _ = std::fs::remove_file(&archive);
            }
            println!("{}", sent?);
        }
        Command::DeleteMod { game, id } => {
            check(client.delete(format!("{base}/api/admin/games/{game}/mods/{id}")).header(ADMIN_HEADER, &token).send()?)?;
            println!("Mod « {id} » retiré de {game}.");
        }
        Command::Hub {
            version,
            platform,
            file,
            notes,
        } => {
            let form = Form::new()
                .text("version", version.clone())
                .text("platform", platform.clone())
                .text("notes", notes)
                .file("file", &file)
                .with_context(|| format!("lecture de {}", file.display()))?;
            let res = client
                .post(format!("{base}/api/admin/hub"))
                .header(ADMIN_HEADER, &token)
                .multipart(form)
                .send()?;
            check(res)?;
            println!("Epicube Hub {version} publié pour {platform}.");
        }
        Command::Reports { all, slug, limit } => {
            let reports = list_reports(&client, &base, &token, all, slug.as_deref(), limit)?;
            if reports.is_empty() {
                println!("Aucun rapport{}.", if all { "" } else { " ouvert" });
            }
            for r in reports {
                println!(
                    "{}  {}  {:<8} {:<7} {} {} · {} {} · {}",
                    &r.id.to_string()[..8],
                    r.created_at.format("%d/%m/%Y %H:%M"),
                    r.kind,
                    r.status,
                    r.game,
                    r.game_version,
                    r.platform,
                    r.arch,
                    if r.username.is_empty() { "compte supprimé" } else { &r.username },
                );
                if let Some(line) = r.message.lines().find(|l| !l.trim().is_empty()) {
                    println!("          {}", line.trim());
                }
            }
        }
        Command::Report { id, close, reopen, delete } => {
            // La liste n'affiche que le début de l'identifiant : on retrouve le rapport entier.
            let id = if id.len() < 36 {
                let found: Vec<_> = list_reports(&client, &base, &token, true, None, 500)?
                    .into_iter()
                    .filter(|r| r.id.to_string().starts_with(&id.to_lowercase()))
                    .collect();
                match found.as_slice() {
                    [one] => one.id.to_string(),
                    [] => bail!("aucun rapport ne commence par « {id} »"),
                    _ => bail!("plusieurs rapports commencent par « {id} » : précisez l'identifiant"),
                }
            } else {
                id
            };
            let url = format!("{base}/api/admin/reports/{id}");
            if delete {
                check(client.delete(&url).header(ADMIN_HEADER, &token).send()?)?;
                println!("Rapport supprimé.");
            } else if close || reopen {
                let status = if close { REPORT_CLOSED } else { REPORT_OPEN };
                let res = client
                    .post(format!("{url}/status"))
                    .header(ADMIN_HEADER, &token)
                    .json(&ReportStatusRequest { status: status.into() })
                    .send()?;
                check(res)?;
                println!("Rapport marqué « {status} ».");
            } else {
                let r: Report = checked(client.get(&url).header(ADMIN_HEADER, &token).send()?)?.json()?;
                println!("Rapport {} — {} ({})", r.id, r.kind, r.status);
                println!("Reçu le {} de {}", r.created_at.format("%d/%m/%Y à %H:%M UTC"), if r.username.is_empty() { "compte supprimé" } else { &r.username });
                println!("Jeu : {} {} · Epicube Hub {} · {} {}", r.game, r.game_version, r.hub_version, r.platform, r.arch);
                if !r.exit_code.is_empty() {
                    println!("Code de fin : {}", r.exit_code);
                }
                for (title, text) in [("Message", &r.message), ("Rapport du jeu", &r.crash), ("Journal de la partie", &r.log)] {
                    if !text.is_empty() {
                        println!("\n— {title} —\n{text}");
                    }
                }
            }
        }
    }
    Ok(())
}

fn list_reports(client: &Client, base: &str, token: &str, all: bool, slug: Option<&str>, limit: u32) -> Result<Vec<Report>> {
    let mut query = vec![("limit", limit.to_string())];
    if !all {
        query.push(("status", REPORT_OPEN.to_string()));
    }
    if let Some(slug) = slug {
        query.push(("game", slug.to_string()));
    }
    let res = client
        .get(format!("{base}/api/admin/reports"))
        .header(ADMIN_HEADER, token)
        .query(&query)
        .send()?;
    Ok(checked(res)?.json()?)
}

fn check(res: Response) -> Result<()> {
    checked(res).map(|_| ())
}

/// Rend la réponse si le serveur a accepté la demande, son message d'erreur sinon.
fn checked(res: Response) -> Result<Response> {
    let status = res.status();
    if status.is_success() {
        return Ok(res);
    }
    let body = res.text().unwrap_or_default();
    let msg = serde_json::from_str::<ApiError>(&body)
        .map(|e| e.error)
        .unwrap_or(body);
    bail!("le serveur a répondu {status} : {msg}")
}

/// Compresse récursivement `dir` dans `out` (chemins relatifs, permissions Unix conservées).
fn zip_dir(dir: &Path, out: &Path) -> Result<()> {
    let mut zip = zip::ZipWriter::new(File::create(out)?);
    for entry in walkdir::WalkDir::new(dir).min_depth(1).sort_by_file_name() {
        let entry = entry?;
        let rel = entry.path().strip_prefix(dir)?;
        let name = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        let mut options = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .large_file(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            options = options.unix_permissions(entry.metadata()?.permissions().mode());
        }
        #[cfg(not(unix))]
        {
            options = options.unix_permissions(0o755);
        }
        if entry.file_type().is_dir() {
            zip.add_directory(name, options)?;
        } else if entry.file_type().is_file() {
            zip.start_file(name, options)?;
            io::copy(&mut File::open(entry.path())?, &mut zip)?;
        }
    }
    zip.finish()?.flush()?;
    Ok(())
}

/// Dossiers et fichiers d'un mod qui partent dans son archive ; ses sources restent chez son créateur.
const MOD_FOLDERS: [&str; 4] = ["textures", "sons", "modeles", "donnees"];
const MOD_FILES: [&str; 5] = [".json", ".lua", ".wasm", ".png", ".txt"];

/// Compresse le dossier d'un mod.
fn zip_mod(dir: &Path, out: &Path) -> Result<()> {
    if !dir.join("mod.json").exists() {
        bail!("{} ne contient pas de mod.json", dir.display());
    }
    let mut writer = zip::ZipWriter::new(File::create(out)?);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut entries: Vec<_> = walkdir::WalkDir::new(dir).min_depth(1).into_iter().collect::<Result<_, _>>()?;
    entries.sort_by(|a, b| a.path().cmp(b.path()));
    for entry in entries {
        if !entry.file_type().is_file() {
            continue;
        }
        let rel = entry.path().strip_prefix(dir)?;
        let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        let kept = match parts.as_slice() {
            [file] => MOD_FILES.iter().any(|ext| file.ends_with(ext)),
            [folder, ..] => MOD_FOLDERS.contains(&folder.as_str()),
            [] => false,
        };
        if !kept || parts.iter().any(|p| p.starts_with('.')) {
            continue;
        }
        writer.start_file(parts.join("/"), options)?;
        std::io::copy(&mut File::open(entry.path())?, &mut writer)?;
    }
    writer.finish()?;
    Ok(())
}

/// Lit mod.json dans l'archive d'un mod (à la racine, ou dans son dossier unique).
fn read_mod_manifest(archive: &Path) -> Result<serde_json::Value> {
    let mut zip = zip::ZipArchive::new(File::open(archive).with_context(|| format!("lecture de {}", archive.display()))?)?;
    // mod.json : à la racine, ou dans le dossier unique qui entoure le mod.
    let mut name: Option<String> = None;
    for i in 0..zip.len() {
        let n = zip.by_index(i)?.name()?.to_string();
        if (n == "mod.json" || n.ends_with("/mod.json")) && name.as_ref().is_none_or(|best| n.len() < best.len()) {
            name = Some(n);
        }
    }
    let name = name.context("mod.json absent de l'archive")?;
    let mut text = String::new();
    std::io::Read::read_to_string(&mut zip.by_name(&name)?, &mut text)?;
    serde_json::from_str(&text).context("mod.json illisible")
}
