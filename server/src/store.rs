//! Hub mobile (mobile.epicube.ch) : catalogue public des applications Epicube.
//!
//! Sans compte : la boutique s'ouvre avant toute connexion, et l'application installée la garde en
//! cache pour s'afficher hors ligne. Rien de privé n'y figure (pas d'adresse de partie, pas de joueur).

use axum::{
    extract::State,
    http::header::CACHE_CONTROL,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{json, Value};

use crate::{error::AppResult, AppState};

#[derive(Serialize, sqlx::FromRow)]
struct StoreRow {
    slug: String,
    name: String,
    description: String,
    web_url: Option<String>,
    icon_url: Option<String>,
    mobile: String,
    github_repo: Option<String>,
    platforms: Vec<String>,
    latest: Option<String>,
    latest_at: Option<DateTime<Utc>>,
}

pub async fn catalog(State(state): State<AppState>) -> AppResult<Response> {
    let rows: Vec<StoreRow> = sqlx::query_as(
        "SELECT g.slug, g.name, g.description, g.web_url, g.icon_url, \
                CASE WHEN g.mobile = 'disponible' AND g.web_url IS NULL THEN 'bientot' ELSE g.mobile END AS mobile, \
                g.github_repo, \
                ARRAY(SELECT DISTINCT v.platform FROM game_versions v WHERE v.game_id = g.id ORDER BY 1) AS platforms, \
                (SELECT v.version FROM game_versions v WHERE v.game_id = g.id ORDER BY v.created_at DESC LIMIT 1) AS latest, \
                (SELECT max(v.created_at) FROM game_versions v WHERE v.game_id = g.id) AS latest_at \
         FROM games g ORDER BY (g.mobile = 'disponible') DESC, lower(g.name)",
    )
    .fetch_all(&state.db)
    .await?;
    let apps: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            let (servers, players) = state.servers.counts_for(&r.slug);
            let mut v = serde_json::to_value(&r).unwrap_or_default();
            v["live"] = json!({ "servers": servers, "players": players });
            v
        })
        .collect();
    Ok((
        [(CACHE_CONTROL, "public, max-age=60")],
        Json(json!({ "apps": apps, "updated_at": Utc::now() })),
    )
        .into_response())
}
