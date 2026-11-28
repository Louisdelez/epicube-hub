//! Bibliothèque de skins : les joueurs y publient l'apparence qu'ils ont dessinée, tout le monde
//! peut la feuilleter et s'en servir. Un skin est une image PNG de 64 × 64 pixels.
//!
//! Lire est ouvert à tous ; publier et retirer demandent un compte (le jeton de jeu ou la session).

use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::header,
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    error::{AppError, AppResult},
    friends::Player,
    AppState,
};

/// Skins montrés par page, skins qu'un compte peut publier, taille d'une image, longueur d'un nom.
const PER_PAGE: i64 = 24;
const PER_OWNER: i64 = 30;
const MAX_BYTES: usize = 24 << 10;
const NAME_MAX: usize = 24;

#[derive(Deserialize)]
pub struct Search {
    #[serde(default)]
    q: String,
    #[serde(default)]
    page: i64,
    /// Skins par page (24 si l'on ne dit rien).
    #[serde(default)]
    per: i64,
    /// « 1 » : seulement les skins de celui qui demande.
    #[serde(default)]
    mine: Option<Uuid>,
}

/// Une image PNG de 64 × 64 : la signature, puis l'en-tête qui dit sa taille.
fn is_skin(png: &[u8]) -> bool {
    png.len() <= MAX_BYTES
        && png.len() > 33
        && png.starts_with(b"\x89PNG\r\n\x1a\n")
        && &png[12..16] == b"IHDR"
        && png[16..20] == 64u32.to_be_bytes()
        && png[20..24] == 64u32.to_be_bytes()
}

/// GET /api/skins?q=...&page=... : les skins publiés, les plus récents d'abord.
pub async fn list(State(state): State<AppState>, Query(s): Query<Search>) -> AppResult<Json<Value>> {
    let like = format!("%{}%", s.q.trim().to_lowercase().replace(['%', '_'], ""));
    let page = s.page.clamp(0, 10_000);
    let per = if s.per <= 0 { PER_PAGE } else { s.per.min(48) };
    let (total,): (i64,) = sqlx::query_as("SELECT count(*) FROM skins s JOIN users u ON u.id = s.owner WHERE ($2::uuid IS NULL OR s.owner = $2) AND (lower(s.name) LIKE $1 OR lower(u.username) LIKE $1)")
        .bind(&like)
        .bind(s.mine)
        .fetch_one(&state.db)
        .await?;
    let rows: Vec<(Uuid, String, String, Uuid)> = sqlx::query_as(
        "SELECT s.id, s.name, u.username, s.owner FROM skins s JOIN users u ON u.id = s.owner \
         WHERE ($4::uuid IS NULL OR s.owner = $4) AND (lower(s.name) LIKE $1 OR lower(u.username) LIKE $1) \
         ORDER BY s.created_at DESC LIMIT $2 OFFSET $3",
    )
    .bind(&like)
    .bind(per)
    .bind(page * per)
    .bind(s.mine)
    .fetch_all(&state.db)
    .await?;
    let skins: Vec<Value> = rows.into_iter().map(|(id, name, author, owner)| json!({ "id": id, "name": name, "author": author, "owner": owner })).collect();
    Ok(Json(json!({ "skins": skins, "pages": ((total + per - 1) / per).max(1), "total": total })))
}

/// GET /api/skins/{id}/png : l'image.
pub async fn image(State(state): State<AppState>, Path(id): Path<Uuid>) -> AppResult<Response> {
    let row: Option<(Vec<u8>,)> = sqlx::query_as("SELECT png FROM skins WHERE id = $1").bind(id).fetch_optional(&state.db).await?;
    let (png,) = row.ok_or_else(|| AppError::not_found("Ce skin n'existe plus."))?;
    Ok(([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "public, max-age=86400")], png).into_response())
}

#[derive(Deserialize)]
pub struct Named {
    name: String,
}

/// POST /api/skins?name=... (le corps est l'image PNG) : publie un skin.
pub async fn publish(State(state): State<AppState>, Player(me): Player, Query(n): Query<Named>, body: Bytes) -> AppResult<Json<Value>> {
    let name = n.name.trim();
    if name.is_empty() || name.chars().count() > NAME_MAX || name.chars().any(char::is_control) {
        return Err(AppError::bad(format!("Un nom de 1 à {NAME_MAX} caractères.")));
    }
    if !is_skin(&body) {
        return Err(AppError::bad("Un skin est une image PNG de 64 × 64 pixels."));
    }
    let (count,): (i64,) = sqlx::query_as("SELECT count(*) FROM skins WHERE owner = $1").bind(me).fetch_one(&state.db).await?;
    if count >= PER_OWNER {
        return Err(AppError::bad(format!("Vous avez déjà publié {PER_OWNER} skins : retirez-en un d'abord.")));
    }
    let (id,): (Uuid,) = sqlx::query_as("INSERT INTO skins (owner, name, png) VALUES ($1, $2, $3) RETURNING id")
        .bind(me)
        .bind(name)
        .bind(body.as_ref())
        .fetch_one(&state.db)
        .await?;
    Ok(Json(json!({ "id": id })))
}

/// DELETE /api/skins/{id} : retire un de ses skins.
pub async fn remove(State(state): State<AppState>, Player(me): Player, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    let gone = sqlx::query("DELETE FROM skins WHERE id = $1 AND owner = $2").bind(id).bind(me).execute(&state.db).await?.rows_affected();
    if gone == 0 {
        return Err(AppError::not_found("Ce skin n'est pas à vous, ou n'existe plus."));
    }
    Ok(Json(json!({ "ok": true })))
}

/// GET /api/skins/me : le compte qui demande (pour reconnaître ses propres skins dans la liste).
pub async fn me(Player(me): Player) -> Json<Value> {
    Json(json!({ "id": me }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_64_by_64_pngs_are_skins() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(64u32.to_be_bytes());
        png.extend(64u32.to_be_bytes());
        png.extend([8, 6, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(is_skin(&png));
        let mut wide = png.clone();
        wide[19] = 128;
        assert!(!is_skin(&wide), "128 de large");
        assert!(!is_skin(b"pas une image"));
        let mut huge = png.clone();
        huge.resize(MAX_BYTES + 1, 0);
        assert!(!is_skin(&huge));
    }
}
