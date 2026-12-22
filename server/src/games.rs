//! Catalogue des jeux, téléchargements et versions d'Epicube Hub.

use std::path::Path as FsPath;

use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::header::{CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE},
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Utc};
use epicube_hub_shared::{GameInfo, GameVersionInfo, HubRelease, PLATFORMS};
use serde::Deserialize;
use tokio_util::io::ReaderStream;

use crate::{
    auth::AuthUser,
    error::{AppError, AppResult},
    AppState,
};

#[derive(Deserialize)]
pub struct PlatformQuery {
    pub platform: String,
    /// Architecture du client ("x86_64", "aarch64"). Absente : versions universelles seulement.
    pub arch: Option<String>,
    pub version: Option<String>,
}

pub fn check_platform(platform: &str) -> AppResult<()> {
    if PLATFORMS.contains(&platform) {
        Ok(())
    } else {
        Err(AppError::bad(format!(
            "Plateforme inconnue « {platform} » (attendu : windows, macos ou linux)."
        )))
    }
}

#[derive(sqlx::FromRow)]
struct GameRow {
    slug: String,
    name: String,
    description: String,
    preserve_paths: Vec<String>,
    owned: bool,
    version: Option<String>,
    size_bytes: Option<i64>,
    sha256: Option<String>,
    executable: Option<String>,
    changelog: Option<String>,
    published_at: Option<DateTime<Utc>>,
    download_url: Option<String>,
}

pub async fn list_games(
    State(state): State<AppState>,
    AuthUser(user_id): AuthUser,
    Query(q): Query<PlatformQuery>,
) -> AppResult<Json<Vec<GameInfo>>> {
    check_platform(&q.platform)?;
    // Un jeu seulement web (Hub mobile, sans aucune version à installer) n'est pas dans l'application.
    let rows: Vec<GameRow> = sqlx::query_as(
        "SELECT g.slug, g.name, g.description, g.preserve_paths, \
                EXISTS (SELECT 1 FROM library_entries le \
                        WHERE le.game_id = g.id AND le.user_id = $2) AS owned, \
                v.version, v.size_bytes, v.sha256, \
                v.executable, v.changelog, v.created_at AS published_at, v.download_url \
         FROM games g \
         LEFT JOIN LATERAL ( \
             SELECT * FROM game_versions gv \
             WHERE gv.game_id = g.id AND gv.platform = $1 \
               AND (gv.arch IS NULL OR gv.arch = $3) \
             ORDER BY gv.created_at DESC LIMIT 1 \
         ) v ON true \
         WHERE g.web_url IS NULL OR EXISTS (SELECT 1 FROM game_versions x WHERE x.game_id = g.id) \
         ORDER BY lower(g.name)",
    )
    .bind(&q.platform)
    .bind(user_id)
    .bind(&q.arch)
    .fetch_all(&state.db)
    .await?;

    let games = rows
        .into_iter()
        .map(|r| GameInfo {
            slug: r.slug,
            name: r.name,
            description: r.description,
            preserve: r.preserve_paths,
            owned: r.owned,
            latest: match (r.version, r.size_bytes, r.sha256, r.executable, r.published_at) {
                (Some(version), Some(size_bytes), Some(sha256), Some(executable), Some(at)) => {
                    Some(GameVersionInfo {
                        version,
                        size_bytes,
                        sha256,
                        executable,
                        changelog: r.changelog.unwrap_or_default(),
                        published_at: at,
                        download_url: r.download_url.clone(),
                    })
                }
                _ => None,
            },
        })
        .collect();
    Ok(Json(games))
}

pub async fn download_game(
    State(state): State<AppState>,
    AuthUser(user_id): AuthUser,
    Path(slug): Path<String>,
    Query(q): Query<PlatformQuery>,
) -> AppResult<Response> {
    check_platform(&q.platform)?;
    let owned: Option<(i32,)> = sqlx::query_as(
        "SELECT 1 FROM library_entries le JOIN games g ON g.id = le.game_id \
         WHERE g.slug = $1 AND le.user_id = $2",
    )
    .bind(&slug)
    .bind(user_id)
    .fetch_optional(&state.db)
    .await?;
    if owned.is_none() {
        return Err(AppError::Forbidden(
            "Ajoutez d'abord ce jeu à votre bibliothèque.".into(),
        ));
    }
    let row: Option<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT gv.file_path, gv.version, gv.download_url FROM game_versions gv \
         JOIN games g ON g.id = gv.game_id \
         WHERE g.slug = $1 AND gv.platform = $2 AND ($3::text IS NULL OR gv.version = $3) \
           AND (gv.arch IS NULL OR gv.arch = $4) \
         ORDER BY gv.created_at DESC LIMIT 1",
    )
    .bind(&slug)
    .bind(&q.platform)
    .bind(&q.version)
    .bind(&q.arch)
    .fetch_optional(&state.db)
    .await?;
    let (file_path, version, download_url) =
        row.ok_or_else(|| AppError::not_found("Aucune version disponible pour ce jeu."))?;
    crate::telemetry::record(&state, "download", &slug, &version, &q.platform, q.arch.as_deref().unwrap_or(""), Some(user_id)).await;
    // Archive hébergée ailleurs (GitHub) : on y renvoie le client.
    if let Some(url) = download_url {
        return Ok(axum::response::Redirect::temporary(&url).into_response());
    }
    serve_file(
        &state.storage_dir.join(file_path),
        &format!("{slug}-{version}.zip"),
    )
    .await
}

/// Ajoute un jeu à la bibliothèque du compte connecté.
pub async fn add_to_library(
    State(state): State<AppState>,
    AuthUser(user_id): AuthUser,
    Path(slug): Path<String>,
) -> AppResult<Json<serde_json::Value>> {
    let res = sqlx::query(
        "INSERT INTO library_entries (user_id, game_id) \
         SELECT $1, id FROM games WHERE slug = $2 \
         ON CONFLICT DO NOTHING",
    )
    .bind(user_id)
    .bind(&slug)
    .execute(&state.db)
    .await?;
    if res.rows_affected() == 0 {
        let exists: Option<(i32,)> = sqlx::query_as("SELECT 1 FROM games WHERE slug = $1")
            .bind(&slug)
            .fetch_optional(&state.db)
            .await?;
        if exists.is_none() {
            return Err(AppError::not_found("Jeu introuvable."));
        }
    }
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// Retire un jeu de la bibliothèque du compte connecté.
pub async fn remove_from_library(
    State(state): State<AppState>,
    AuthUser(user_id): AuthUser,
    Path(slug): Path<String>,
) -> AppResult<Json<serde_json::Value>> {
    sqlx::query(
        "DELETE FROM library_entries \
         WHERE user_id = $1 AND game_id = (SELECT id FROM games WHERE slug = $2)",
    )
    .bind(user_id)
    .bind(&slug)
    .execute(&state.db)
    .await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(sqlx::FromRow)]
struct ReleaseRow {
    version: String,
    notes: String,
    file_path: String,
    size_bytes: i64,
    sha256: String,
    created_at: DateTime<Utc>,
    download_url: Option<String>,
}

/// Version la plus élevée (au sens semver) publiée pour une plateforme.
async fn latest_release(state: &AppState, platform: &str) -> AppResult<Option<ReleaseRow>> {
    check_platform(platform)?;
    let rows: Vec<ReleaseRow> = sqlx::query_as(
        "SELECT version, notes, file_path, size_bytes, sha256, created_at, download_url \
         FROM hub_releases WHERE platform = $1",
    )
    .bind(platform)
    .fetch_all(&state.db)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| semver::Version::parse(&r.version).ok().map(|v| (v, r)))
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, r)| r))
}

pub async fn hub_latest(
    State(state): State<AppState>,
    Query(q): Query<PlatformQuery>,
) -> AppResult<Json<Option<HubRelease>>> {
    Ok(Json(latest_release(&state, &q.platform).await?.map(|r| {
        HubRelease {
            version: r.version,
            size_bytes: r.size_bytes,
            sha256: r.sha256,
            notes: r.notes,
            published_at: r.created_at,
            download_url: r.download_url,
        }
    })))
}

pub async fn hub_download(
    State(state): State<AppState>,
    Query(q): Query<PlatformQuery>,
) -> AppResult<Response> {
    let r = latest_release(&state, &q.platform)
        .await?
        .ok_or_else(|| AppError::not_found("Aucune version d'Epicube Hub publiée."))?;
    crate::telemetry::record(&state, "download", "epicube-hub", &r.version, &q.platform, q.arch.as_deref().unwrap_or(""), None).await;
    // Exécutable hébergé sur GitHub : on y renvoie l'application.
    if let Some(url) = &r.download_url {
        return Ok(axum::response::Redirect::temporary(url).into_response());
    }
    serve_file(
        &state.storage_dir.join(&r.file_path),
        &format!("epicube-hub-{}", r.version),
    )
    .await
}

pub(crate) async fn serve_file(path: &FsPath, download_name: &str) -> AppResult<Response> {
    let file = tokio::fs::File::open(path)
        .await
        .map_err(|e| anyhow::anyhow!("fichier manquant {} : {e}", path.display()))?;
    let len = file.metadata().await?.len();
    Ok(Response::builder()
        .header(CONTENT_TYPE, "application/octet-stream")
        .header(CONTENT_LENGTH, len)
        .header(
            CONTENT_DISPOSITION,
            format!("attachment; filename=\"{download_name}\""),
        )
        .body(Body::from_stream(ReaderStream::new(file)))?)
}
