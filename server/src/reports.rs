//! Rapports : un joueur envoie le plantage d'un jeu ou signale un problème ;
//! l'administration les lit et les classe (en-tête `x-admin-token`).

use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    Json,
};
use epicube_hub_shared::{
    Report, ReportCreated, ReportRequest, ReportStatusRequest, REPORT_CRASH_MAX, REPORT_KINDS,
    REPORT_LOG_MAX, REPORT_MESSAGE_MAX, REPORT_STATUSES,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    admin::require_admin,
    auth::AuthUser,
    error::{AppError, AppResult},
    AppState,
};

/// Rapports acceptés par compte sur 24 heures.
const DAILY_LIMIT: i64 = 20;
/// Taille des champs courts (version, plateforme, code de fin).
const SHORT_MAX: usize = 64;

/// Texte sans octet nul (PostgreSQL les refuse), sans espaces autour.
fn clean(text: &str) -> String {
    text.replace('\0', "").trim().to_string()
}

/// Champ court : rogné plutôt que refusé, pour ne pas perdre un rapport pour si peu.
fn short(text: &str) -> String {
    clean(text).chars().take(SHORT_MAX).collect()
}

fn long(name: &str, text: &str, max: usize) -> AppResult<String> {
    let text = clean(text);
    if text.len() > max {
        return Err(AppError::bad(format!("{name} trop long ({} octets, {max} au plus).", text.len())));
    }
    Ok(text)
}

/// Vérifie un rapport reçu et le met en forme.
fn checked(req: ReportRequest) -> AppResult<ReportRequest> {
    if !REPORT_KINDS.contains(&req.kind.as_str()) {
        return Err(AppError::bad("Type de rapport inconnu."));
    }
    let checked = ReportRequest {
        game: short(&req.game),
        game_version: short(&req.game_version),
        kind: req.kind,
        hub_version: short(&req.hub_version),
        platform: short(&req.platform),
        arch: short(&req.arch),
        exit_code: short(&req.exit_code),
        message: long("Message", &req.message, REPORT_MESSAGE_MAX)?,
        crash: long("Rapport de plantage", &req.crash, REPORT_CRASH_MAX)?,
        log: long("Journal", &req.log, REPORT_LOG_MAX)?,
    };
    if checked.game.is_empty() {
        return Err(AppError::bad("Jeu manquant."));
    }
    if checked.message.is_empty() && checked.crash.is_empty() && checked.log.is_empty() {
        return Err(AppError::bad("Rapport vide : décrivez le problème."));
    }
    Ok(checked)
}

pub async fn create(
    State(state): State<AppState>,
    AuthUser(user_id): AuthUser,
    Json(req): Json<ReportRequest>,
) -> AppResult<Json<ReportCreated>> {
    let req = checked(req)?;
    let known: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM games WHERE slug = $1)")
        .bind(&req.game)
        .fetch_one(&state.db)
        .await?;
    if !known {
        return Err(AppError::not_found("Jeu introuvable."));
    }
    let recent: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM reports WHERE user_id = $1 AND created_at > now() - interval '24 hours'",
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await?;
    if recent >= DAILY_LIMIT {
        return Err(AppError::RateLimited(
            "Trop de rapports envoyés aujourd'hui. Réessayez demain.".into(),
        ));
    }

    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO reports \
             (id, user_id, game, game_version, kind, hub_version, platform, arch, exit_code, message, crash, log) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
    )
    .bind(id)
    .bind(user_id)
    .bind(&req.game)
    .bind(&req.game_version)
    .bind(&req.kind)
    .bind(&req.hub_version)
    .bind(&req.platform)
    .bind(&req.arch)
    .bind(&req.exit_code)
    .bind(&req.message)
    .bind(&req.crash)
    .bind(&req.log)
    .execute(&state.db)
    .await?;
    tracing::info!("rapport {id} reçu : {} {} ({}, {})", req.game, req.game_version, req.kind, req.platform);
    Ok(Json(ReportCreated { id }))
}

// ---------- Administration ----------

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    created_at: chrono::DateTime<chrono::Utc>,
    status: String,
    username: Option<String>,
    game: String,
    game_version: String,
    kind: String,
    hub_version: String,
    platform: String,
    arch: String,
    exit_code: String,
    message: String,
    crash: String,
    log: String,
}

impl From<Row> for Report {
    fn from(r: Row) -> Self {
        Report {
            id: r.id,
            created_at: r.created_at,
            status: r.status,
            username: r.username.unwrap_or_default(),
            game: r.game,
            game_version: r.game_version,
            kind: r.kind,
            hub_version: r.hub_version,
            platform: r.platform,
            arch: r.arch,
            exit_code: r.exit_code,
            message: r.message,
            crash: r.crash,
            log: r.log,
        }
    }
}

#[derive(Deserialize)]
pub struct ListQuery {
    /// « ouvert », « traite » ; absent : tous.
    status: Option<String>,
    game: Option<String>,
    limit: Option<i64>,
}

/// Les rapports les plus récents d'abord, sans leurs pièces jointes (plantage, journal).
pub async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> AppResult<Json<Vec<Report>>> {
    require_admin(&state, &headers)?;
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT r.id, r.created_at, r.status, u.username, r.game, r.game_version, r.kind, \
                r.hub_version, r.platform, r.arch, r.exit_code, r.message, \
                '' AS crash, '' AS log \
         FROM reports r LEFT JOIN users u ON u.id = r.user_id \
         WHERE ($1::text IS NULL OR r.status = $1) AND ($2::text IS NULL OR r.game = $2) \
         ORDER BY r.created_at DESC LIMIT $3",
    )
    .bind(&q.status)
    .bind(&q.game)
    .bind(q.limit.unwrap_or(50).clamp(1, 500))
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows.into_iter().map(Report::from).collect()))
}

pub async fn show(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Report>> {
    require_admin(&state, &headers)?;
    let row: Option<Row> = sqlx::query_as(
        "SELECT r.id, r.created_at, r.status, u.username, r.game, r.game_version, r.kind, \
                r.hub_version, r.platform, r.arch, r.exit_code, r.message, r.crash, r.log \
         FROM reports r LEFT JOIN users u ON u.id = r.user_id WHERE r.id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    row.map(|r| Json(r.into()))
        .ok_or_else(|| AppError::not_found("Rapport introuvable."))
}

pub async fn set_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(req): Json<ReportStatusRequest>,
) -> AppResult<Json<serde_json::Value>> {
    require_admin(&state, &headers)?;
    if !REPORT_STATUSES.contains(&req.status.as_str()) {
        return Err(AppError::bad("Statut inconnu (attendu : ouvert ou traite)."));
    }
    let done = sqlx::query("UPDATE reports SET status = $2 WHERE id = $1")
        .bind(id)
        .bind(&req.status)
        .execute(&state.db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(AppError::not_found("Rapport introuvable."));
    }
    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> AppResult<Json<serde_json::Value>> {
    require_admin(&state, &headers)?;
    let done = sqlx::query("DELETE FROM reports WHERE id = $1").bind(id).execute(&state.db).await?;
    if done.rows_affected() == 0 {
        return Err(AppError::not_found("Rapport introuvable."));
    }
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use epicube_hub_shared::{REPORT_CRASH, REPORT_PROBLEM};

    fn report() -> ReportRequest {
        ReportRequest {
            game: "epicube-craft".into(),
            kind: REPORT_CRASH.into(),
            crash: "panicked at client/src/main.rs".into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_crash_report_is_accepted() {
        assert!(checked(report()).is_ok());
    }

    #[test]
    fn unknown_kind_missing_game_and_empty_reports_are_refused() {
        assert!(checked(ReportRequest { kind: "autre".into(), ..report() }).is_err());
        assert!(checked(ReportRequest { game: "  ".into(), ..report() }).is_err());
        let empty = ReportRequest { crash: String::new(), kind: REPORT_PROBLEM.into(), ..report() };
        assert!(checked(empty.clone()).is_err());
        assert!(checked(ReportRequest { message: "Le son grésille.".into(), ..empty }).is_ok());
    }

    #[test]
    fn oversized_attachments_are_refused_and_short_fields_trimmed() {
        assert!(checked(ReportRequest { log: "x".repeat(REPORT_LOG_MAX + 1), ..report() }).is_err());
        assert!(checked(ReportRequest { message: "x".repeat(REPORT_MESSAGE_MAX + 1), ..report() }).is_err());
        let r = checked(ReportRequest { platform: "w".repeat(500), log: "a\0b".into(), ..report() }).ok().expect("rapport refusé");
        assert_eq!(r.platform.len(), SHORT_MAX);
        assert_eq!(r.log, "ab");
    }
}
