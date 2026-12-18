//! Ce qui arrive aux jeux chez les joueurs : l'application signale une installation, une mise à
//! jour, une désinstallation ou un lancement ; le serveur note lui-même les téléchargements qu'il
//! sert. C'est ce que le panneau d'administration compte.

use axum::{extract::State, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{error::{AppError, AppResult}, friends::Player, AppState};

/// Événements que l'application peut signaler.
pub const CLIENT_EVENTS: [&str; 4] = ["install", "update", "uninstall", "launch"];

fn short(text: &str) -> String {
    text.trim().chars().filter(|c| !c.is_control()).take(64).collect()
}

/// Note un événement ; une erreur d'écriture ne doit jamais faire échouer ce qui l'a causé.
pub async fn record(state: &AppState, event: &str, game: &str, version: &str, platform: &str, arch: &str, user: Option<Uuid>) {
    let r = sqlx::query("INSERT INTO game_events (event, game, version, platform, arch, user_id) VALUES ($1, $2, $3, $4, $5, $6)")
        .bind(event)
        .bind(short(game))
        .bind(short(version))
        .bind(short(platform))
        .bind(short(arch))
        .bind(user)
        .execute(&state.db)
        .await;
    if let Err(e) = r {
        tracing::warn!("événement {event} non noté : {e}");
    }
}

#[derive(Deserialize)]
pub struct ClientEvent {
    event: String,
    game: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    platform: String,
    #[serde(default)]
    arch: String,
}

/// POST /api/telemetry : l'application signale ce qu'elle vient de faire d'un jeu.
pub async fn report(State(state): State<AppState>, Player(me): Player, Json(e): Json<ClientEvent>) -> AppResult<Json<Value>> {
    if !CLIENT_EVENTS.contains(&e.event.as_str()) {
        return Err(AppError::bad("Événement inconnu."));
    }
    let known: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM games WHERE slug = $1)")
        .bind(e.game.trim())
        .fetch_one(&state.db)
        .await?;
    if !known {
        return Err(AppError::not_found("Jeu introuvable."));
    }
    // Pas plus de 120 événements par compte et par heure : un client fou ne remplit pas la base.
    let recent: i64 = sqlx::query_scalar("SELECT count(*) FROM game_events WHERE user_id = $1 AND at > now() - interval '1 hour'")
        .bind(me)
        .fetch_one(&state.db)
        .await?;
    if recent >= 120 {
        return Err(AppError::RateLimited("Trop d'événements.".into()));
    }
    record(&state, &e.event, &e.game, &e.version, &e.platform, &e.arch, Some(me)).await;
    Ok(Json(json!({ "ok": true })))
}
