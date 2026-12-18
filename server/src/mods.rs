//! Bibliothèque de mods : les mods publiés pour un jeu. Leur liste et leur téléchargement sont
//! publics (le jeu les lit sans compte) ; leur publication exige le jeton administrateur.

use axum::{
    extract::{Multipart, Path, State},
    response::Response,
    Json,
};
use serde::Serialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    admin::{check_ident, receive_upload},
    panel::{log, Admin},
    error::{AppError, AppResult},
    games::serve_file,
    AppState,
};

/// Taille maximale de l'archive d'un mod : celle que le jeu accepte.
const MAX_BYTES: i64 = 32 << 20;

#[derive(Serialize, sqlx::FromRow)]
pub struct ModEntry {
    /// Identifiant du mod.
    pub slug: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub version: String,
    pub size_bytes: i64,
    pub sha256: String,
}

/// Mods publiés pour un jeu, par ordre alphabétique.
pub async fn list(State(state): State<AppState>, Path(game): Path<String>) -> AppResult<Json<Vec<ModEntry>>> {
    let mods: Vec<ModEntry> = sqlx::query_as(
        "SELECT m.slug, m.name, m.description, m.author, m.version, m.size_bytes, m.sha256 \
         FROM mods m JOIN games g ON g.id = m.game_id WHERE g.slug = $1 ORDER BY lower(m.name)",
    )
    .bind(&game)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(mods))
}

pub async fn download(State(state): State<AppState>, Path((game, slug)): Path<(String, String)>) -> AppResult<Response> {
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT m.file_path, m.version FROM mods m JOIN games g ON g.id = m.game_id \
         WHERE g.slug = $1 AND m.slug = $2",
    )
    .bind(&game)
    .bind(&slug)
    .fetch_optional(&state.db)
    .await?;
    let (file_path, version) = row.ok_or_else(|| AppError::not_found("Mod introuvable."))?;
    crate::telemetry::record(&state, "mod", &game, &slug, "", "", None).await;
    serve_file(&state.storage_dir.join(file_path), &format!("{slug}-{version}.zip")).await
}

/// Publie un mod, ou sa nouvelle version. Champs : `id`, `name`, `version`, `description` et
/// `author` (optionnels), `file` (archive .zip du mod).
pub async fn publish(
    State(state): State<AppState>,
    admin: Admin,
    Path(game): Path<String>,
    multipart: Multipart,
) -> AppResult<Json<Value>> {
    check_ident("Identifiant de jeu", &game)?;
    let game_id: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM games WHERE slug = $1")
        .bind(&game)
        .fetch_optional(&state.db)
        .await?;
    let (game_id,) = game_id.ok_or_else(|| AppError::not_found("Jeu introuvable."))?;

    let upload = receive_upload(&state, multipart).await?;
    let result: AppResult<Json<Value>> = async {
        let slug = upload.field("id")?;
        let name = upload.field("name")?;
        let version = upload.field("version")?;
        check_ident("Identifiant de mod", slug)?;
        if slug.len() < 2 || slug.len() > 32 || slug.contains('.') {
            return Err(AppError::bad("L'identifiant d'un mod fait de 2 à 32 caractères, sans point."));
        }
        if name.chars().count() > 48 || version.chars().count() > 24 {
            return Err(AppError::bad("Nom ou version du mod trop long."));
        }
        if upload.size_bytes > MAX_BYTES {
            return Err(AppError::bad("Mod trop gros (32 Mo au plus)."));
        }
        let text = |field: &str, max: usize| -> String {
            upload.fields.get(field).map(|s| s.trim().chars().take(max).collect()).unwrap_or_default()
        };
        // Une nouvelle version remplace l'archive précédente.
        let rel = format!("mods/{game}/{slug}.zip");
        upload.store(&state, &rel).await?;
        sqlx::query(
            "INSERT INTO mods (id, game_id, slug, name, description, author, version, file_path, size_bytes, sha256) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) \
             ON CONFLICT (game_id, slug) DO UPDATE SET name = EXCLUDED.name, description = EXCLUDED.description, \
             author = EXCLUDED.author, version = EXCLUDED.version, file_path = EXCLUDED.file_path, \
             size_bytes = EXCLUDED.size_bytes, sha256 = EXCLUDED.sha256, updated_at = now()",
        )
        .bind(Uuid::new_v4())
        .bind(game_id)
        .bind(slug)
        .bind(name.trim())
        .bind(text("description", 200))
        .bind(text("author", 48))
        .bind(version.trim())
        .bind(&rel)
        .bind(upload.size_bytes)
        .bind(&upload.sha256)
        .execute(&state.db)
        .await?;
        log(&state, &admin, "mod publié", &format!("{game}/{slug}"), version).await;
        Ok(Json(json!({
            "ok": true, "game": game, "id": slug, "version": version,
            "size_bytes": upload.size_bytes, "sha256": upload.sha256,
        })))
    }
    .await;
    if result.is_err() {
        upload.discard().await;
    }
    result
}

pub async fn delete(
    State(state): State<AppState>,
    admin: Admin,
    Path((game, slug)): Path<(String, String)>,
) -> AppResult<Json<Value>> {
    check_ident("Identifiant de jeu", &game)?;
    check_ident("Identifiant de mod", &slug)?;
    let res = sqlx::query("DELETE FROM mods m USING games g WHERE g.id = m.game_id AND g.slug = $1 AND m.slug = $2")
        .bind(&game)
        .bind(&slug)
        .execute(&state.db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::not_found("Mod introuvable."));
    }
    let _ = tokio::fs::remove_file(state.storage_dir.join(format!("mods/{game}/{slug}.zip"))).await;
    log(&state, &admin, "mod supprimé", &format!("{game}/{slug}"), "").await;
    Ok(Json(json!({ "ok": true })))
}
