//! Synchronisation des jeux avec les releases GitHub de leur dépôt.
//!
//! Pour chaque jeu lié à un dépôt, on lit régulièrement sa dernière release publiée et on
//! enregistre une version par archive (une par système et architecture). Les archives restent
//! hébergées par GitHub : les clients les téléchargent directement et vérifient leur SHA-256.

use std::time::Duration;

use anyhow::{bail, Context, Result};
use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use reqwest::{header, StatusCode};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::AppState;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    published_at: Option<DateTime<Utc>>,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: i64,
    browser_download_url: String,
    /// « sha256:… », fourni par GitHub pour les fichiers récents.
    #[serde(default)]
    digest: Option<String>,
}

#[derive(sqlx::FromRow)]
pub struct LinkedGame {
    pub id: Uuid,
    pub slug: String,
    pub github_repo: String,
    pub github_executable: String,
    pub github_etag: Option<String>,
}

/// Résultat d'une synchronisation.
pub enum Outcome {
    /// Rien n'a changé depuis la dernière lecture.
    Unchanged,
    Synced { version: String, targets: Vec<String> },
}

/// Déduit le système et l'architecture visés par une archive à partir de son nom.
/// Renvoie `None` si le fichier n'est pas une archive de jeu reconnue.
pub fn classify(name: &str) -> Option<(&'static str, Option<&'static str>)> {
    let n = name.to_lowercase();
    if !(n.ends_with(".zip") || n.ends_with(".tar.gz") || n.ends_with(".tgz")) {
        return None;
    }
    let platform = if n.contains("windows") || n.contains("win64") || n.contains("win32") {
        "windows"
    } else if n.contains("macos") || n.contains("darwin") || n.contains("osx") {
        "macos"
    } else if n.contains("linux") {
        "linux"
    } else {
        return None;
    };
    let arch = if n.contains("arm64") || n.contains("aarch64") {
        Some("aarch64")
    } else if n.contains("x86_64") || n.contains("amd64") || n.contains("x64") {
        Some("x86_64")
    } else {
        None
    };
    Some((platform, arch))
}

/// Numéro de version tiré de l'étiquette de la release (« v1.2.0 » → « 1.2.0 »).
fn version_from_tag(tag: &str) -> Result<String> {
    let version = tag.trim().trim_start_matches(['v', 'V']).to_lowercase();
    let ok = !version.is_empty()
        && version.len() <= 64
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'));
    if !ok {
        bail!("étiquette de version inutilisable : « {tag} »");
    }
    Ok(version)
}

pub(crate) fn request(state: &AppState, url: &str) -> reqwest::RequestBuilder {
    let mut req = state
        .http
        .get(url)
        .header(header::USER_AGENT, "epicube-hub-server")
        .header(header::ACCEPT, "application/vnd.github+json");
    if let Some(token) = &state.github_token {
        req = req.bearer_auth(token);
    }
    req
}

/// Calcule l'empreinte d'un fichier distant quand GitHub ne la fournit pas.
async fn remote_sha256(state: &AppState, url: &str) -> Result<String> {
    let res = state
        .http
        .get(url)
        .header(header::USER_AGENT, "epicube-hub-server")
        .send()
        .await?
        .error_for_status()?;
    let mut hasher = Sha256::new();
    let mut stream = res.bytes_stream();
    while let Some(chunk) = stream.next().await {
        hasher.update(&chunk?);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Lit la dernière release du dépôt et met à jour les versions du jeu.
/// `force` ignore le cache (utile juste après avoir lié ou modifié un jeu).
pub async fn sync_game(state: &AppState, game: &LinkedGame, force: bool) -> Result<Outcome> {
    let url = format!(
        "https://api.github.com/repos/{}/releases/latest",
        game.github_repo
    );
    let mut req = request(state, &url);
    if let (false, Some(etag)) = (force, &game.github_etag) {
        req = req.header(header::IF_NONE_MATCH, etag);
    }
    let res = req.send().await.context("GitHub injoignable")?;

    match res.status() {
        StatusCode::NOT_MODIFIED => return Ok(Outcome::Unchanged),
        StatusCode::NOT_FOUND => bail!(
            "dépôt « {} » introuvable, privé sans jeton, ou sans release publiée",
            game.github_repo
        ),
        s if !s.is_success() => bail!("GitHub a répondu {s}"),
        _ => {}
    }
    let etag = res
        .headers()
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let release: Release = res.json().await.context("réponse GitHub illisible")?;
    let version = version_from_tag(&release.tag_name)?;
    let changelog = release.body.unwrap_or_default();

    let mut targets = Vec::new();
    for asset in &release.assets {
        let Some((platform, arch)) = classify(&asset.name) else {
            continue;
        };
        let sha256 = match asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")) {
            Some(hex) => hex.to_lowercase(),
            None => remote_sha256(state, &asset.browser_download_url)
                .await
                .with_context(|| format!("empreinte de {} impossible à calculer", asset.name))?,
        };
        let executable = if platform == "windows" {
            format!("{}.exe", game.github_executable)
        } else {
            game.github_executable.clone()
        };
        sqlx::query(
            "INSERT INTO game_versions \
             (id, game_id, version, platform, arch, executable, changelog, file_path, \
              size_bytes, sha256, download_url, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, '', $8, $9, $10, COALESCE($11, now())) \
             ON CONFLICT (game_id, version, platform, (COALESCE(arch, ''))) DO UPDATE SET \
               executable = EXCLUDED.executable, changelog = EXCLUDED.changelog, \
               size_bytes = EXCLUDED.size_bytes, sha256 = EXCLUDED.sha256, \
               download_url = EXCLUDED.download_url",
        )
        .bind(Uuid::new_v4())
        .bind(game.id)
        .bind(&version)
        .bind(platform)
        .bind(arch)
        .bind(&executable)
        .bind(&changelog)
        .bind(asset.size)
        .bind(&sha256)
        .bind(&asset.browser_download_url)
        .bind(release.published_at)
        .execute(&state.db)
        .await?;
        targets.push(match arch {
            Some(a) => format!("{platform}-{a}"),
            None => platform.to_string(),
        });
    }

    sqlx::query("UPDATE games SET github_etag = $1 WHERE id = $2")
        .bind(&etag)
        .bind(game.id)
        .execute(&state.db)
        .await?;
    Ok(Outcome::Synced { version, targets })
}

/// Synchronise un jeu et consigne le résultat (date, erreur éventuelle).
pub async fn sync_and_record(state: &AppState, game: &LinkedGame, force: bool) -> Result<Outcome> {
    let result = sync_game(state, game, force).await;
    let error = result.as_ref().err().map(|e| format!("{e:#}"));
    let _ = sqlx::query("UPDATE games SET github_synced_at = now(), github_error = $1 WHERE id = $2")
        .bind(&error)
        .bind(game.id)
        .execute(&state.db)
        .await;
    match &result {
        Ok(Outcome::Synced { version, targets }) => tracing::info!(
            "GitHub : {} → version {version} ({})",
            game.slug,
            targets.join(", ")
        ),
        Ok(Outcome::Unchanged) => {}
        Err(e) => tracing::warn!("GitHub : synchronisation de {} échouée : {e:#}", game.slug),
    }
    result
}

pub async fn linked_games(state: &AppState, slug: Option<&str>) -> Result<Vec<LinkedGame>> {
    Ok(sqlx::query_as(
        "SELECT id, slug, github_repo, github_executable, github_etag FROM games \
         WHERE github_repo IS NOT NULL AND github_executable IS NOT NULL \
           AND ($1::text IS NULL OR slug = $1)",
    )
    .bind(slug)
    .fetch_all(&state.db)
    .await?)
}

/// Système visé par un exécutable d'Epicube Hub publié dans une release, d'après son nom.
fn hub_platform(asset: &str) -> Option<&'static str> {
    match asset {
        "epicube-hub-windows-x86_64.exe" => Some("windows"),
        "epicube-hub-macos-universal" => Some("macos"),
        "epicube-hub-linux-x86_64" => Some("linux"),
        _ => None,
    }
}

/// Lit la dernière release d'Epicube Hub et enregistre sa version pour chaque système :
/// les applications installées se mettent alors à jour toutes seules.
/// Renvoie la version lue, ou `None` si rien n'a changé depuis la dernière lecture.
pub async fn sync_hub(state: &AppState, repo: &str, etag: &mut Option<String>) -> Result<Option<String>> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let mut req = request(state, &url);
    if let Some(etag) = etag.as_deref() {
        req = req.header(header::IF_NONE_MATCH, etag);
    }
    let res = req.send().await.context("GitHub injoignable")?;
    match res.status() {
        StatusCode::NOT_MODIFIED => return Ok(None),
        StatusCode::NOT_FOUND => bail!("dépôt « {repo} » introuvable ou sans release publiée"),
        s if !s.is_success() => bail!("GitHub a répondu {s}"),
        _ => {}
    }
    let new_etag = res
        .headers()
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let release: Release = res.json().await.context("réponse GitHub illisible")?;
    let version = version_from_tag(&release.tag_name)?;
    if semver::Version::parse(&version).is_err() {
        bail!("étiquette « {} » : une version du type 1.2.3 est attendue", release.tag_name);
    }
    // Première ligne des notes de la release, pour l'afficher dans l'application.
    let notes: String = release
        .body
        .as_deref()
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .unwrap_or_default()
        .chars()
        .take(160)
        .collect();

    for asset in &release.assets {
        let Some(platform) = hub_platform(&asset.name) else {
            continue;
        };
        let sha256 = match asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")) {
            Some(hex) => hex.to_lowercase(),
            None => remote_sha256(state, &asset.browser_download_url).await?,
        };
        sqlx::query(
            "INSERT INTO hub_releases \
             (id, version, platform, notes, file_path, size_bytes, sha256, download_url) \
             VALUES ($1, $2, $3, $4, '', $5, $6, $7) \
             ON CONFLICT (version, platform) DO UPDATE SET \
               notes = EXCLUDED.notes, size_bytes = EXCLUDED.size_bytes, \
               sha256 = EXCLUDED.sha256, download_url = EXCLUDED.download_url, file_path = ''",
        )
        .bind(Uuid::new_v4())
        .bind(&version)
        .bind(platform)
        .bind(&notes)
        .bind(asset.size)
        .bind(&sha256)
        .bind(&asset.browser_download_url)
        .execute(&state.db)
        .await?;
    }
    *etag = new_etag;
    Ok(Some(version))
}

/// Tâche de fond : relit périodiquement les releases d'Epicube Hub et de tous les jeux liés.
pub fn spawn_sync_loop(state: AppState, every: Duration, hub_repo: Option<String>) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(every);
        let mut hub_etag = None;
        loop {
            ticker.tick().await;
            if let Some(repo) = &hub_repo {
                match sync_hub(&state, repo, &mut hub_etag).await {
                    Ok(Some(version)) => tracing::info!("GitHub : Epicube Hub → version {version}"),
                    Ok(None) => {}
                    Err(e) => tracing::warn!("GitHub : synchronisation d'Epicube Hub échouée : {e:#}"),
                }
            }
            match linked_games(&state, None).await {
                Ok(games) => {
                    for game in games {
                        let _ = sync_and_record(&state, &game, false).await;
                    }
                }
                Err(e) => tracing::warn!("GitHub : lecture des jeux liés impossible : {e:#}"),
            }
        }
    });
}
