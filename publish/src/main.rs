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
