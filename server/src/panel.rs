//! Panneau d'administration d'Epicube (admin.epicube.ch) : l'API que lit l'interface web.
//!
//! On y entre avec un compte Epicube administrateur (colonne `users.is_admin`, ou adresse listée
//! dans `ADMIN_EMAILS`), ou avec le jeton d'administration (`x-admin-token`) qui sert aussi à
//! l'outil de publication. Chaque action qui change quelque chose est inscrite au journal.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{
    extract::{FromRequestParts, Path, Query, State},
    http::{header::AUTHORIZATION, request::Parts},
    Json,
};
use chrono::{DateTime, NaiveDate, Utc};
use epicube_hub_shared::{AuthResponse, LoginRequest, ADMIN_HEADER};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    error::{AppError, AppResult},
    github, AppState,
};

/// Fuseau des journées comptées (inscriptions par jour, joueurs actifs…).
pub const TZ: &str = "Europe/Zurich";
/// Une session administrateur vérifiée reste valable ce temps-là sans redemander à Supabase.
const SESSION_CACHE: Duration = Duration::from_secs(60);
/// Les chiffres de GitHub (téléchargements des releases) sont relus au plus toutes les 10 minutes.
const GITHUB_CACHE: Duration = Duration::from_secs(600);

pub struct PanelState {
    /// Adresses e-mail toujours administratrices (`ADMIN_EMAILS`).
    pub admin_emails: Vec<String>,
    sessions: Mutex<HashMap<String, (Uuid, String, Instant)>>,
    github: Mutex<HashMap<String, (Instant, Value)>>,
}

impl PanelState {
    pub fn from_env() -> PanelState {
        let admin_emails = std::env::var("ADMIN_EMAILS")
            .unwrap_or_default()
            .split(',')
            .map(|e| e.trim().to_lowercase())
            .filter(|e| e.contains('@'))
            .collect();
        PanelState { admin_emails, sessions: Mutex::default(), github: Mutex::default() }
    }

    fn forget_sessions(&self) {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

// ---------- Accès ----------

/// Celui qui administre : son pseudo, ou « jeton » s'il est venu avec le jeton d'administration.
pub struct Admin {
    pub actor: String,
    pub user: Option<Uuid>,
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

impl FromRequestParts<AppState> for Admin {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        if let Some(given) = parts.headers.get(ADMIN_HEADER) {
            return if same(given.as_bytes(), state.admin_token.as_bytes()) {
                Ok(Admin { actor: "jeton".into(), user: None })
            } else {
                Err(AppError::Unauthorized("Jeton administrateur invalide.".into()))
            };
        }
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|h| h.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .filter(|s| !s.is_empty() && s.len() <= 16384)
            .ok_or_else(|| AppError::Unauthorized("Connectez-vous.".into()))?;
        let key = hex::encode(Sha256::digest(token.as_bytes()));
        if let Some((id, name, at)) = state.panel.sessions.lock().unwrap_or_else(|e| e.into_inner()).get(&key).cloned() {
            if at.elapsed() < SESSION_CACHE {
                return Ok(Admin { actor: name, user: Some(id) });
            }
        }
        let id = crate::auth::verified_user(state, token).await?;
        let name = admin_name(state, id).await?;
        let mut sessions = state.panel.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions.retain(|_, (_, _, at)| at.elapsed() < SESSION_CACHE);
        sessions.insert(key, (id, name.clone(), Instant::now()));
        Ok(Admin { actor: name, user: Some(id) })
    }
}

/// Le pseudo de ce compte s'il est administrateur ; sinon, accès refusé.
async fn admin_name(state: &AppState, id: Uuid) -> AppResult<String> {
    let row: Option<(String, String, bool)> = sqlx::query_as("SELECT username, email, is_admin FROM users WHERE id = $1")
        .bind(id)
        .fetch_optional(&state.db)
        .await?;
    match row {
        Some((name, email, is_admin)) if is_admin || state.panel.admin_emails.contains(&email.to_lowercase()) => Ok(name),
        _ => Err(AppError::Forbidden("Ce compte n'a pas accès à l'administration.".into())),
    }
}

/// Inscrit une action au journal.
pub async fn log(state: &AppState, admin: &Admin, action: &str, target: &str, detail: &str) {
    let r = sqlx::query("INSERT INTO admin_log (actor, action, target, detail) VALUES ($1, $2, $3, $4)")
        .bind(&admin.actor)
        .bind(action)
        .bind(target)
        .bind(detail)
        .execute(&state.db)
        .await;
    if let Err(e) = r {
        tracing::warn!("journal d'administration : {e}");
    }
    tracing::info!("administration : {} — {action} {target} {detail}", admin.actor);
}

/// POST /api/admin/session : connexion au panneau avec un compte Epicube.
pub async fn session(State(state): State<AppState>, Json(req): Json<LoginRequest>) -> AppResult<Json<AuthResponse>> {
    let Json(auth) = crate::auth::login(State(state.clone()), Json(req)).await?;
    let name = admin_name(&state, auth.user.id).await?;
    log(&state, &Admin { actor: name, user: Some(auth.user.id) }, "connexion", "", "").await;
    Ok(Json(auth))
}

pub async fn me(State(state): State<AppState>, admin: Admin) -> AppResult<Json<Value>> {
    let email: Option<String> = match admin.user {
        Some(id) => sqlx::query_scalar("SELECT email FROM users WHERE id = $1").bind(id).fetch_optional(&state.db).await?,
        None => None,
    };
    Ok(Json(json!({ "name": admin.actor, "id": admin.user, "email": email, "token": admin.user.is_none() })))
}

// ---------- GitHub : téléchargements des releases ----------

/// Releases d'un dépôt avec le nombre de téléchargements de chaque fichier (gardé 10 minutes).
pub async fn github_downloads(state: &AppState, repo: &str) -> Option<Value> {
    if let Some((at, v)) = state.panel.github.lock().unwrap_or_else(|e| e.into_inner()).get(repo).cloned() {
        if at.elapsed() < GITHUB_CACHE {
            return Some(v);
        }
    }
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=100");
    let res = github::request(state, &url).timeout(Duration::from_secs(10)).send().await.ok()?;
    if !res.status().is_success() {
        tracing::warn!("GitHub : statistiques de {repo} illisibles ({})", res.status());
        return None;
    }
    let releases: Vec<Value> = res.json().await.ok()?;
    let mut total = 0i64;
    let mut platforms: HashMap<&str, i64> = HashMap::new();
    let list: Vec<Value> = releases
        .iter()
        .map(|r| {
            let assets: Vec<Value> = r["assets"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|a| {
                            let name = a["name"].as_str().unwrap_or_default();
                            let n = a["download_count"].as_i64().unwrap_or(0);
                            *platforms.entry(platform_of(name)).or_default() += n;
                            json!({ "name": name, "downloads": n, "size": a["size"] })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let downloads: i64 = assets.iter().map(|a| a["downloads"].as_i64().unwrap_or(0)).sum();
            total += downloads;
            json!({
                "tag": r["tag_name"], "name": r["name"], "published_at": r["published_at"],
                "prerelease": r["prerelease"], "downloads": downloads, "assets": assets,
            })
        })
        .collect();
    let v = json!({ "repo": repo, "total": total, "platforms": platforms, "releases": list });
    state.panel.github.lock().unwrap_or_else(|e| e.into_inner()).insert(repo.to_string(), (Instant::now(), v.clone()));
    Some(v)
}

fn platform_of(name: &str) -> &'static str {
    let n = name.to_lowercase();
    if n.contains("windows") || n.contains("win64") || n.ends_with(".exe") || n.ends_with(".msi") {
        "windows"
    } else if n.contains("macos") || n.contains("darwin") || n.contains("osx") || n.ends_with(".dmg") {
        "macos"
    } else if n.contains("linux") || n.ends_with(".deb") || n.ends_with(".appimage") || n.ends_with(".rpm") {
        "linux"
    } else if n.contains("android") || n.ends_with(".apk") || n.ends_with(".aab") {
        "android"
    } else if n.contains("web") || n.contains("wasm") {
        "web"
    } else {
        "autre"
    }
}

/// Dépôts suivis : celui de l'application et ceux des jeux liés.
async fn repos(state: &AppState) -> AppResult<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = Vec::new();
    if let Some(repo) = &state.hub_repo {
        out.push(("epicube-hub".into(), repo.to_string()));
    }
    let games: Vec<(String, String)> = sqlx::query_as("SELECT slug, github_repo FROM games WHERE github_repo IS NOT NULL")
        .fetch_all(&state.db)
        .await?;
    out.extend(games);
    Ok(out)
}

/// Téléchargements GitHub de chaque dépôt suivi, lus en parallèle.
async fn github_totals(state: &AppState) -> AppResult<HashMap<String, Value>> {
    let repos = repos(state).await?;
    let reads = repos.into_iter().map(|(slug, repo)| async move { (slug, github_downloads(state, &repo).await) });
    Ok(futures_util::future::join_all(reads)
        .await
        .into_iter()
        .filter_map(|(slug, v)| v.map(|v| (slug, v)))
        .collect())
}

// ---------- Vue d'ensemble ----------

#[derive(Serialize, sqlx::FromRow)]
struct Day {
    day: NaiveDate,
    signups: i64,
    active: i64,
    installs: i64,
    updates: i64,
    launches: i64,
    downloads: i64,
}

async fn days(state: &AppState, n: i32, game: Option<&str>) -> AppResult<Vec<Day>> {
    Ok(sqlx::query_as(
        "WITH d AS (SELECT generate_series((now() AT TIME ZONE $2)::date - ($1 - 1), (now() AT TIME ZONE $2)::date, interval '1 day')::date AS day), \
         ev AS (SELECT (at AT TIME ZONE $2)::date AS day, event FROM game_events \
                WHERE at > now() - make_interval(days => $1 + 1) AND ($3::text IS NULL OR game = $3)) \
         SELECT d.day, \
           (SELECT count(*) FROM users u WHERE (u.created_at AT TIME ZONE $2)::date = d.day) AS signups, \
           (SELECT count(*) FROM user_activity a WHERE a.day = d.day) AS active, \
           (SELECT count(*) FROM ev WHERE ev.day = d.day AND ev.event = 'install') AS installs, \
           (SELECT count(*) FROM ev WHERE ev.day = d.day AND ev.event = 'update') AS updates, \
           (SELECT count(*) FROM ev WHERE ev.day = d.day AND ev.event = 'launch') AS launches, \
           (SELECT count(*) FROM ev WHERE ev.day = d.day AND ev.event = 'download') AS downloads \
         FROM d ORDER BY d.day",
    )
    .bind(n)
    .bind(TZ)
    .bind(game)
    .fetch_all(&state.db)
    .await?)
}

pub async fn overview(State(state): State<AppState>, _: Admin) -> AppResult<Json<Value>> {
    let (users, users_7d, users_prev_7d, admins, suspended): (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT count(*), \
                count(*) FILTER (WHERE created_at > now() - interval '7 days'), \
                count(*) FILTER (WHERE created_at <= now() - interval '7 days' AND created_at > now() - interval '14 days'), \
                count(*) FILTER (WHERE is_admin), count(*) FILTER (WHERE suspended_at IS NOT NULL) FROM users",
    )
    .fetch_one(&state.db)
    .await?;
    let (active_1, active_7, active_30): (i64, i64, i64) = sqlx::query_as(
        "SELECT count(DISTINCT user_id) FILTER (WHERE day = (now() AT TIME ZONE $1)::date), \
                count(DISTINCT user_id) FILTER (WHERE day > (now() AT TIME ZONE $1)::date - 7), \
                count(DISTINCT user_id) FROM user_activity WHERE day > (now() AT TIME ZONE $1)::date - 30",
    )
    .bind(TZ)
    .fetch_one(&state.db)
    .await?;
    let (installs, installs_30, launches_30, uninstalls): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE event = 'install'), \
                count(*) FILTER (WHERE event = 'install' AND at > now() - interval '30 days'), \
                count(*) FILTER (WHERE event = 'launch' AND at > now() - interval '30 days'), \
                count(*) FILTER (WHERE event = 'uninstall') FROM game_events",
    )
    .fetch_one(&state.db)
    .await?;
    let (games, owned, open_reports, skins, mods): (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM games), (SELECT count(*) FROM library_entries), \
                (SELECT count(*) FROM reports WHERE status = 'ouvert'), (SELECT count(*) FROM skins), (SELECT count(*) FROM mods)",
    )
    .fetch_one(&state.db)
    .await?;
    let peak: Option<i32> = sqlx::query_scalar("SELECT max(online) FROM metric_samples WHERE at > now() - interval '24 hours'")
        .fetch_one(&state.db)
        .await?;
    let gh = github_totals(&state).await?;
    let hub_downloads = gh.get("epicube-hub").and_then(|v| v["total"].as_i64()).unwrap_or(0);
    let game_downloads: i64 = gh.iter().filter(|(k, _)| *k != "epicube-hub").filter_map(|(_, v)| v["total"].as_i64()).sum();
    let (online, in_game) = state.presence.counts();
    let (servers, server_players) = state.servers.counts();
    Ok(Json(json!({
        "users": { "total": users, "new_7d": users_7d, "prev_7d": users_prev_7d, "admins": admins, "suspended": suspended },
        "active": { "day": active_1, "week": active_7, "month": active_30 },
        "online": { "now": online, "in_game": in_game, "peak_24h": peak.unwrap_or(0) },
        "servers": { "count": servers, "players": server_players, "relay_rooms": state.relay.rooms() },
        "downloads": { "hub": hub_downloads, "games": game_downloads, "total": hub_downloads + game_downloads },
        "installs": { "total": installs, "last_30d": installs_30, "uninstalls": uninstalls, "active": installs - uninstalls },
        "launches_30d": launches_30,
        "games": games, "owned": owned, "open_reports": open_reports, "skins": skins, "mods": mods,
        "days": days(&state, 30, None).await?,
        "machine": state.metrics.machine(),
        "services": state.metrics.services(),
    })))
}

// ---------- Serveur ----------

#[derive(Deserialize)]
pub struct Range {
    #[serde(default)]
    range: String,
}

#[derive(Serialize, sqlx::FromRow)]
struct Point {
    t: DateTime<Utc>,
    cpu: f64,
    mem: f64,
    mem_total: f64,
    load: f64,
    online: i32,
    in_game: i32,
    servers: i32,
    server_players: i32,
    requests: i64,
    errors: i64,
    latency: f64,
}

/// Courbes de la machine et de la fréquentation : `range` = 1h, 24h, 7d, 30d ou 90d.
pub async fn metrics(State(state): State<AppState>, _: Admin, Query(q): Query<Range>) -> AppResult<Json<Value>> {
    let (span_h, bucket_s): (f64, f64) = match q.range.as_str() {
        "1h" => (1.0, 60.0),
        "7d" => (168.0, 3600.0),
        "30d" => (720.0, 6.0 * 3600.0),
        "90d" => (2160.0, 86400.0),
        _ => (24.0, 600.0),
    };
    let points: Vec<Point> = sqlx::query_as(
        "SELECT date_bin(make_interval(secs => $1), at, TIMESTAMPTZ '2000-01-01') AS t, \
                avg(cpu)::float8 AS cpu, avg(mem_used)::float8 AS mem, max(mem_total)::float8 AS mem_total, avg(load1)::float8 AS load, \
                max(online) AS online, max(in_game) AS in_game, max(servers) AS servers, max(server_players) AS server_players, \
                sum(requests)::int8 AS requests, sum(errors)::int8 AS errors, \
                COALESCE(sum(latency_ms * requests) / NULLIF(sum(requests), 0), 0)::float8 AS latency \
         FROM metric_samples WHERE at > now() - make_interval(hours => $2::int) GROUP BY 1 ORDER BY 1",
    )
    .bind(bucket_s)
    .bind(span_h as i32)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!({ "bucket_s": bucket_s, "points": points })))
}

#[derive(Serialize, sqlx::FromRow)]
struct Table {
    name: String,
    bytes: i64,
    rows: i64,
}

pub async fn system(State(state): State<AppState>, _: Admin) -> AppResult<Json<Value>> {
    let db_size: Option<i64> = sqlx::query_scalar("SELECT pg_database_size(current_database())").fetch_one(&state.db).await.ok();
    let db_version: Option<String> = sqlx::query_scalar("SHOW server_version").fetch_one(&state.db).await.ok();
    let tables: Vec<Table> = sqlx::query_as(
        "SELECT c.relname::text AS name, pg_total_relation_size(c.oid) AS bytes, GREATEST(c.reltuples, 0)::int8 AS rows \
         FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = 'epicube_hub' AND c.relkind = 'r' AND c.relname NOT LIKE '\\_sqlx%' ORDER BY 2 DESC",
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();
    let (games_bytes, hub_bytes, mods_bytes, skins_bytes): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT COALESCE((SELECT sum(size_bytes) FROM game_versions WHERE download_url IS NULL), 0)::int8, \
                COALESCE((SELECT sum(size_bytes) FROM hub_releases WHERE download_url IS NULL), 0)::int8, \
                COALESCE((SELECT sum(size_bytes) FROM mods), 0)::int8, \
                COALESCE((SELECT sum(length(png)) FROM skins), 0)::int8",
    )
    .fetch_one(&state.db)
    .await?;
    let start = Instant::now();
    let _ = sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(&state.db).await;
    let db_latency = start.elapsed().as_secs_f64() * 1000.0;
    let peaks: (Option<i32>, Option<f64>, Option<i64>) = sqlx::query_as(
        "SELECT max(online), max(cpu)::float8, sum(requests)::int8 FROM metric_samples WHERE at > now() - interval '24 hours'",
    )
    .fetch_one(&state.db)
    .await?;
    Ok(Json(json!({
        "machine": state.metrics.machine(),
        "services": state.metrics.services(),
        "started_at": state.metrics.started_at,
        "requests_total": state.metrics.requests.total.load(std::sync::atomic::Ordering::Relaxed),
        "requests_24h": peaks.2.unwrap_or(0),
        "cpu_peak_24h": peaks.1.unwrap_or(0.0),
        "database": {
            "size": db_size, "version": db_version, "latency_ms": db_latency, "tables": tables,
            "pool": { "size": state.db.size(), "idle": state.db.num_idle() },
        },
        "storage": { "games": games_bytes, "hub": hub_bytes, "mods": mods_bytes, "skins": skins_bytes },
        "relay": { "public": state.relay.public, "rooms": state.relay.rooms() },
        "github_sync": { "hub_repo": state.hub_repo.as_deref(), "token": state.github_token.is_some() },
    })))
}

// ---------- Joueurs ----------

#[derive(Deserialize)]
pub struct UserQuery {
    #[serde(default)]
    q: String,
    /// all, online, admins, suspended, new, inactive
    #[serde(default)]
    filter: String,
    /// recent, name, seen
    #[serde(default)]
    sort: String,
    #[serde(default)]
    page: i64,
}

#[derive(Serialize, sqlx::FromRow)]
struct UserRow {
    id: Uuid,
    username: String,
    email: String,
    created_at: DateTime<Utc>,
    last_seen_at: Option<DateTime<Utc>>,
    is_admin: bool,
    suspended: bool,
    games: i64,
}

const PER_PAGE: i64 = 50;

pub async fn users(State(state): State<AppState>, _: Admin, Query(q): Query<UserQuery>) -> AppResult<Json<Value>> {
    let like = format!("%{}%", q.q.trim().to_lowercase().replace(['%', '_'], ""));
    let online = state.presence.online_ids();
    let order = match q.sort.as_str() {
        "name" => "lower(u.username)",
        "seen" => "u.last_seen_at DESC NULLS LAST",
        "games" => "games DESC, u.created_at DESC",
        _ => "u.created_at DESC",
    };
    let filter = match q.filter.as_str() {
        "online" => "u.id = ANY($2)",
        "admins" => "(u.is_admin OR lower(u.email) = ANY($3))",
        "suspended" => "u.suspended_at IS NOT NULL",
        "new" => "u.created_at > now() - interval '7 days'",
        "inactive" => "(u.last_seen_at IS NULL OR u.last_seen_at < now() - interval '30 days')",
        _ => "true",
    };
    let base = format!(
        "FROM users u WHERE (lower(u.username) LIKE $1 OR lower(u.email) LIKE $1 OR u.id::text = $4) AND {filter}"
    );
    let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) {base}")))
        .bind(&like)
        .bind(&online)
        .bind(&state.panel.admin_emails)
        .bind(q.q.trim())
        .fetch_one(&state.db)
        .await?;
    let page = q.page.clamp(0, 100_000);
    let rows: Vec<UserRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT u.id, u.username, u.email, u.created_at, u.last_seen_at, \
                (u.is_admin OR lower(u.email) = ANY($3)) AS is_admin, u.suspended_at IS NOT NULL AS suspended, \
                (SELECT count(*) FROM library_entries l WHERE l.user_id = u.id) AS games \
         {base} ORDER BY {order} LIMIT {PER_PAGE} OFFSET $5"
    )))
    .bind(&like)
    .bind(&online)
    .bind(&state.panel.admin_emails)
    .bind(q.q.trim())
    .bind(page * PER_PAGE)
    .fetch_all(&state.db)
    .await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            let mut v = serde_json::to_value(&r).unwrap_or_default();
            v["online"] = json!(online.contains(&r.id));
            v
        })
        .collect();
    Ok(Json(json!({ "total": total, "page": page, "per_page": PER_PAGE, "items": items })))
}

pub async fn user(State(state): State<AppState>, _: Admin, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    #[derive(Serialize, sqlx::FromRow)]
    struct Profile {
        id: Uuid,
        username: String,
        email: String,
        created_at: DateTime<Utc>,
        last_seen_at: Option<DateTime<Utc>>,
        is_admin: bool,
        admin_by_email: bool,
        suspended_at: Option<DateTime<Utc>>,
        suspended_reason: String,
        friends: i64,
        skins: i64,
        messages: i64,
        active_days_30: i64,
    }
    let profile: Profile = sqlx::query_as(
        "SELECT u.id, u.username, u.email, u.created_at, u.last_seen_at, u.is_admin, lower(u.email) = ANY($2) AS admin_by_email, \
                u.suspended_at, u.suspended_reason, \
                (SELECT count(*) FROM friendships f WHERE f.accepted AND (f.requester = u.id OR f.addressee = u.id)) AS friends, \
                (SELECT count(*) FROM skins s WHERE s.owner = u.id) AS skins, \
                (SELECT count(*) FROM messages m WHERE m.sender = u.id) AS messages, \
                (SELECT count(*) FROM user_activity a WHERE a.user_id = u.id AND a.day > (now() AT TIME ZONE $3)::date - 30) AS active_days_30 \
         FROM users u WHERE u.id = $1",
    )
    .bind(id)
    .bind(&state.panel.admin_emails)
    .bind(TZ)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::not_found("Joueur introuvable."))?;
    let library: Vec<(String, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT g.slug, g.name, l.added_at FROM library_entries l JOIN games g ON g.id = l.game_id WHERE l.user_id = $1 ORDER BY l.added_at DESC",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;
    let events: Vec<(DateTime<Utc>, String, String, String, String)> = sqlx::query_as(
        "SELECT at, event, game, version, platform FROM game_events WHERE user_id = $1 ORDER BY at DESC LIMIT 30",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;
    let reports: Vec<(Uuid, DateTime<Utc>, String, String, String)> = sqlx::query_as(
        "SELECT id, created_at, game, kind, status FROM reports WHERE user_id = $1 ORDER BY created_at DESC LIMIT 20",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;
    let presence = state.presence.of_user(id);
    Ok(Json(json!({
        "profile": profile,
        "presence": presence,
        "library": library.into_iter().map(|(slug, name, at)| json!({ "slug": slug, "name": name, "at": at })).collect::<Vec<_>>(),
        "events": events.into_iter().map(|(at, event, game, version, platform)| json!({ "at": at, "event": event, "game": game, "version": version, "platform": platform })).collect::<Vec<_>>(),
        "reports": reports.into_iter().map(|(id, at, game, kind, status)| json!({ "id": id, "at": at, "game": game, "kind": kind, "status": status })).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
pub struct UserChange {
    username: Option<String>,
    is_admin: Option<bool>,
    suspended: Option<bool>,
    #[serde(default)]
    reason: String,
}

pub async fn update_user(State(state): State<AppState>, admin: Admin, Path(id): Path<Uuid>, Json(c): Json<UserChange>) -> AppResult<Json<Value>> {
    let username: String = sqlx::query_scalar("SELECT username FROM users WHERE id = $1")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::not_found("Joueur introuvable."))?;
    if admin.user == Some(id) && (c.is_admin == Some(false) || c.suspended == Some(true)) {
        return Err(AppError::bad("Vous ne pouvez pas vous retirer l'accès à vous-même."));
    }
    if let Some(name) = &c.username {
        let name = name.trim();
        let ok = (3..=crate::game_tokens::NAME_MAX).contains(&name.len())
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if !ok {
            return Err(AppError::bad("Le pseudo doit faire 3 à 16 caractères : lettres, chiffres, _ et -."));
        }
        sqlx::query("UPDATE users SET username = $2 WHERE id = $1")
            .bind(id)
            .bind(name)
            .execute(&state.db)
            .await
            .map_err(|e| {
                if e.as_database_error().is_some_and(|d| d.is_unique_violation()) {
                    AppError::Conflict("Ce pseudo est déjà pris.".into())
                } else {
                    e.into()
                }
            })?;
        log(&state, &admin, "pseudo changé", &username, &format!("→ {name}")).await;
    }
    if let Some(on) = c.is_admin {
        sqlx::query("UPDATE users SET is_admin = $2 WHERE id = $1").bind(id).bind(on).execute(&state.db).await?;
        log(&state, &admin, if on { "accès admin donné" } else { "accès admin retiré" }, &username, "").await;
    }
    if let Some(on) = c.suspended {
        let reason: String = c.reason.trim().chars().take(200).collect();
        sqlx::query("UPDATE users SET suspended_at = CASE WHEN $2 THEN now() END, suspended_reason = $3 WHERE id = $1")
            .bind(id)
            .bind(on)
            .bind(if on { reason.as_str() } else { "" })
            .execute(&state.db)
            .await?;
        if on {
            state.presence.forget(id);
        }
        log(&state, &admin, if on { "compte suspendu" } else { "compte réactivé" }, &username, &reason).await;
    }
    state.panel.forget_sessions();
    Ok(Json(json!({ "ok": true })))
}

// ---------- Jeux ----------

#[derive(Serialize, sqlx::FromRow)]
struct GameRow {
    slug: String,
    name: String,
    description: String,
    created_at: DateTime<Utc>,
    github_repo: Option<String>,
    github_executable: Option<String>,
    github_synced_at: Option<DateTime<Utc>>,
    github_error: Option<String>,
    preserve_paths: Vec<String>,
    web_url: Option<String>,
    icon_url: Option<String>,
    mobile: String,
    owners: i64,
    installs: i64,
    uninstalls: i64,
    updates: i64,
    launches: i64,
    launches_7d: i64,
    downloads: i64,
    mods: i64,
    open_reports: i64,
    latest: Option<String>,
    latest_at: Option<DateTime<Utc>>,
    platforms: Vec<String>,
}

const GAME_SELECT: &str = "SELECT g.slug, g.name, g.description, g.created_at, g.github_repo, g.github_executable, \
        g.github_synced_at, g.github_error, g.preserve_paths, g.web_url, g.icon_url, g.mobile, \
        (SELECT count(*) FROM library_entries l WHERE l.game_id = g.id) AS owners, \
        (SELECT count(*) FROM game_events e WHERE e.game = g.slug AND e.event = 'install') AS installs, \
        (SELECT count(*) FROM game_events e WHERE e.game = g.slug AND e.event = 'uninstall') AS uninstalls, \
        (SELECT count(*) FROM game_events e WHERE e.game = g.slug AND e.event = 'update') AS updates, \
        (SELECT count(*) FROM game_events e WHERE e.game = g.slug AND e.event = 'launch') AS launches, \
        (SELECT count(*) FROM game_events e WHERE e.game = g.slug AND e.event = 'launch' AND e.at > now() - interval '7 days') AS launches_7d, \
        (SELECT count(*) FROM game_events e WHERE e.game = g.slug AND e.event = 'download') AS downloads, \
        (SELECT count(*) FROM mods m WHERE m.game_id = g.id) AS mods, \
        (SELECT count(*) FROM reports r WHERE r.game = g.slug AND r.status = 'ouvert') AS open_reports, \
        (SELECT v.version FROM game_versions v WHERE v.game_id = g.id ORDER BY v.created_at DESC LIMIT 1) AS latest, \
        (SELECT max(v.created_at) FROM game_versions v WHERE v.game_id = g.id) AS latest_at, \
        ARRAY(SELECT DISTINCT v.platform FROM game_versions v WHERE v.game_id = g.id ORDER BY 1) AS platforms \
        FROM games g";

fn live_of(state: &AppState, slug: &str, name: &str) -> Value {
    let (servers, players) = state.servers.counts_for(slug);
    json!({ "servers": servers, "players": players, "in_game": state.presence.playing(name) })
}

pub async fn games(State(state): State<AppState>, _: Admin) -> AppResult<Json<Value>> {
    let rows: Vec<GameRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{GAME_SELECT} ORDER BY lower(g.name)"))).fetch_all(&state.db).await?;
    let gh = github_totals(&state).await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            let mut v = serde_json::to_value(&r).unwrap_or_default();
            v["live"] = live_of(&state, &r.slug, &r.name);
            v["github_downloads"] = gh.get(&r.slug).map(|g| g["total"].clone()).unwrap_or(Value::Null);
            v
        })
        .collect();
    Ok(Json(json!({ "items": items })))
}

pub async fn game(State(state): State<AppState>, _: Admin, Path(slug): Path<String>) -> AppResult<Json<Value>> {
    let row: GameRow = sqlx::query_as(sqlx::AssertSqlSafe(format!("{GAME_SELECT} WHERE g.slug = $1")))
        .bind(&slug)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::not_found("Jeu introuvable."))?;
    #[derive(Serialize, sqlx::FromRow)]
    struct Version {
        id: Uuid,
        version: String,
        platform: String,
        arch: Option<String>,
        size_bytes: i64,
        sha256: String,
        executable: String,
        created_at: DateTime<Utc>,
        external: bool,
    }
    let versions: Vec<Version> = sqlx::query_as(
        "SELECT v.id, v.version, v.platform, v.arch, v.size_bytes, v.sha256, v.executable, v.created_at, v.download_url IS NOT NULL AS external \
         FROM game_versions v JOIN games g ON g.id = v.game_id WHERE g.slug = $1 ORDER BY v.created_at DESC, v.platform LIMIT 200",
    )
    .bind(&slug)
    .fetch_all(&state.db)
    .await?;
    let by_platform: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT event, platform, count(*) FROM game_events WHERE game = $1 GROUP BY 1, 2 ORDER BY 1, 2",
    )
    .bind(&slug)
    .fetch_all(&state.db)
    .await?;
    let by_version: Vec<(String, i64)> = sqlx::query_as(
        "SELECT version, count(*) FROM game_events WHERE game = $1 AND event IN ('install', 'update') AND version <> '' \
         GROUP BY 1 ORDER BY 2 DESC LIMIT 12",
    )
    .bind(&slug)
    .fetch_all(&state.db)
    .await?;
    #[derive(Serialize, sqlx::FromRow)]
    struct Mod {
        slug: String,
        name: String,
        version: String,
        author: String,
        size_bytes: i64,
        updated_at: DateTime<Utc>,
        downloads: i64,
    }
    let mods: Vec<Mod> = sqlx::query_as(
        "SELECT m.slug, m.name, m.version, m.author, m.size_bytes, m.updated_at, \
                (SELECT count(*) FROM game_events e WHERE e.event = 'mod' AND e.game = g.slug AND e.version = m.slug) AS downloads \
         FROM mods m JOIN games g ON g.id = m.game_id WHERE g.slug = $1 ORDER BY lower(m.name)",
    )
    .bind(&slug)
    .fetch_all(&state.db)
    .await?;
    let github = match &row.github_repo {
        Some(repo) => github_downloads(&state, repo).await,
        None => None,
    };
    let live = live_of(&state, &row.slug, &row.name);
    Ok(Json(json!({
        "game": row,
        "live": live,
        "versions": versions,
        "events": by_platform.into_iter().map(|(event, platform, n)| json!({ "event": event, "platform": platform, "count": n })).collect::<Vec<_>>(),
        "top_versions": by_version.into_iter().map(|(version, n)| json!({ "version": version, "count": n })).collect::<Vec<_>>(),
        "mods": mods,
        "servers": state.servers.snapshot(Some(&slug)),
        "github": github,
        "days": days(&state, 30, Some(&slug)).await?,
    })))
}

/// Relit tout de suite la dernière release GitHub du jeu.
pub async fn sync_game(State(state): State<AppState>, admin: Admin, Path(slug): Path<String>) -> AppResult<Json<Value>> {
    let game = github::linked_games(&state, Some(&slug))
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| AppError::not_found("Ce jeu n'est pas lié à un dépôt GitHub."))?;
    log(&state, &admin, "synchronisation GitHub", &slug, "").await;
    match github::sync_and_record(&state, &game, true).await {
        Ok(github::Outcome::Synced { version, targets }) => Ok(Json(json!({ "ok": true, "version": version, "targets": targets }))),
        Ok(github::Outcome::Unchanged) => Ok(Json(json!({ "ok": true }))),
        Err(e) => Err(AppError::bad(format!("Synchronisation échouée : {e:#}"))),
    }
}

/// Retire le lien GitHub d'un jeu (ses versions déjà publiées restent).
pub async fn unlink_github(State(state): State<AppState>, admin: Admin, Path(slug): Path<String>) -> AppResult<Json<Value>> {
    let done = sqlx::query("UPDATE games SET github_repo = NULL, github_executable = NULL, github_etag = NULL, github_error = NULL WHERE slug = $1")
        .bind(&slug)
        .execute(&state.db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(AppError::not_found("Jeu introuvable."));
    }
    log(&state, &admin, "lien GitHub retiré", &slug, "").await;
    Ok(Json(json!({ "ok": true })))
}

/// Supprime une version publiée (et son archive si elle est stockée ici).
pub async fn delete_version(State(state): State<AppState>, admin: Admin, Path((slug, id)): Path<(String, Uuid)>) -> AppResult<Json<Value>> {
    let row: Option<(String, String, String, bool)> = sqlx::query_as(
        "DELETE FROM game_versions v USING games g WHERE g.id = v.game_id AND g.slug = $1 AND v.id = $2 \
         RETURNING v.version, v.platform, v.file_path, v.download_url IS NOT NULL",
    )
    .bind(&slug)
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let (version, platform, file, external) = row.ok_or_else(|| AppError::not_found("Version introuvable."))?;
    if !external && !file.is_empty() && !file.contains("..") {
        let _ = tokio::fs::remove_file(state.storage_dir.join(&file)).await;
    }
    log(&state, &admin, "version supprimée", &slug, &format!("{version} ({platform})")).await;
    Ok(Json(json!({ "ok": true })))
}

// ---------- Téléchargements ----------

#[derive(Deserialize)]
pub struct Days {
    #[serde(default)]
    days: Option<i32>,
}

pub async fn downloads(State(state): State<AppState>, _: Admin, Query(q): Query<Days>) -> AppResult<Json<Value>> {
    let n = q.days.unwrap_or(30).clamp(7, 365);
    let gh = github_totals(&state).await?;
    let names: Vec<(String, String)> = sqlx::query_as("SELECT slug, name FROM games ORDER BY lower(name)").fetch_all(&state.db).await?;
    let mut sources: Vec<Value> = Vec::new();
    if let Some(hub) = gh.get("epicube-hub") {
        sources.push(json!({ "slug": "epicube-hub", "name": "Epicube Hub (application)", "github": hub }));
    }
    for (slug, name) in &names {
        if let Some(g) = gh.get(slug) {
            sources.push(json!({ "slug": slug, "name": name, "github": g }));
        }
    }
    let by_event: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT event, platform, count(*) FROM game_events WHERE at > now() - make_interval(days => $1) GROUP BY 1, 2",
    )
    .bind(n)
    .fetch_all(&state.db)
    .await?;
    let per_game: Vec<(String, i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT game, count(*) FILTER (WHERE event = 'install'), count(*) FILTER (WHERE event = 'update'), \
                count(*) FILTER (WHERE event = 'uninstall'), count(*) FILTER (WHERE event = 'download') \
         FROM game_events WHERE at > now() - make_interval(days => $1) GROUP BY 1 ORDER BY 2 DESC",
    )
    .bind(n)
    .fetch_all(&state.db)
    .await?;
    let recent: Vec<(DateTime<Utc>, String, String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT e.at, e.event, e.game, e.version, e.platform, u.username FROM game_events e \
         LEFT JOIN users u ON u.id = e.user_id WHERE e.event <> 'launch' ORDER BY e.at DESC LIMIT 40",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!({
        "days": days(&state, n, None).await?,
        "sources": sources,
        "by_event": by_event.into_iter().map(|(event, platform, n)| json!({ "event": event, "platform": platform, "count": n })).collect::<Vec<_>>(),
        "per_game": per_game.into_iter().map(|(game, i, u, x, d)| json!({ "game": game, "installs": i, "updates": u, "uninstalls": x, "downloads": d })).collect::<Vec<_>>(),
        "recent": recent.into_iter().map(|(at, event, game, version, platform, user)| json!({ "at": at, "event": event, "game": game, "version": version, "platform": platform, "user": user })).collect::<Vec<_>>(),
        "hub_releases": hub_releases(&state).await?,
    })))
}

async fn hub_releases(state: &AppState) -> AppResult<Vec<Value>> {
    let rows: Vec<(String, String, i64, DateTime<Utc>)> = sqlx::query_as(
        "SELECT version, platform, size_bytes, created_at FROM hub_releases ORDER BY created_at DESC LIMIT 60",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(rows.into_iter().map(|(version, platform, size, at)| json!({ "version": version, "platform": platform, "size": size, "at": at })).collect())
}

// ---------- En direct ----------

pub async fn live(State(state): State<AppState>, _: Admin) -> AppResult<Json<Value>> {
    let people = state.presence.snapshot();
    let ids: Vec<Uuid> = people.iter().map(|p| p.0).collect();
    let names: Vec<(Uuid, String)> = sqlx::query_as("SELECT id, username FROM users WHERE id = ANY($1)")
        .bind(&ids)
        .fetch_all(&state.db)
        .await?;
    let names: HashMap<Uuid, String> = names.into_iter().collect();
    let online: Vec<Value> = people
        .into_iter()
        .map(|(id, place, label, secs)| {
            json!({ "id": id, "username": names.get(&id), "place": place, "label": label, "seen_s": secs })
        })
        .collect();
    let servers = state.servers.snapshot(None);
    Ok(Json(json!({
        "online": online,
        "servers": servers,
        "relay": { "public": state.relay.public, "rooms": state.relay.rooms() },
    })))
}

/// Retire une partie de l'annuaire (elle disparaît de la liste des joueurs).
pub async fn remove_server(State(state): State<AppState>, admin: Admin, Path(id): Path<String>) -> AppResult<Json<Value>> {
    let name = state.servers.remove_any(&id).ok_or_else(|| AppError::not_found("Partie introuvable."))?;
    log(&state, &admin, "partie retirée de l'annuaire", &name, "").await;
    Ok(Json(json!({ "ok": true })))
}

// ---------- Modération ----------

#[derive(Deserialize)]
pub struct Page {
    #[serde(default)]
    page: i64,
    #[serde(default)]
    q: String,
}

pub async fn skins(State(state): State<AppState>, _: Admin, Query(p): Query<Page>) -> AppResult<Json<Value>> {
    let like = format!("%{}%", p.q.trim().to_lowercase().replace(['%', '_'], ""));
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM skins s JOIN users u ON u.id = s.owner WHERE lower(s.name) LIKE $1 OR lower(u.username) LIKE $1")
        .bind(&like)
        .fetch_one(&state.db)
        .await?;
    let rows: Vec<(Uuid, String, String, Uuid, DateTime<Utc>)> = sqlx::query_as(
        "SELECT s.id, s.name, u.username, u.id, s.created_at FROM skins s JOIN users u ON u.id = s.owner \
         WHERE lower(s.name) LIKE $1 OR lower(u.username) LIKE $1 ORDER BY s.created_at DESC LIMIT 48 OFFSET $2",
    )
    .bind(&like)
    .bind(p.page.clamp(0, 10_000) * 48)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!({
        "total": total, "per_page": 48,
        "items": rows.into_iter().map(|(id, name, owner, owner_id, at)| json!({ "id": id, "name": name, "owner": owner, "owner_id": owner_id, "at": at })).collect::<Vec<_>>(),
    })))
}

pub async fn delete_skin(State(state): State<AppState>, admin: Admin, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    let row: Option<(String, String)> = sqlx::query_as(
        "DELETE FROM skins s USING users u WHERE u.id = s.owner AND s.id = $1 RETURNING s.name, u.username",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let (name, owner) = row.ok_or_else(|| AppError::not_found("Skin introuvable."))?;
    log(&state, &admin, "skin retiré", &owner, &name).await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn all_mods(State(state): State<AppState>, _: Admin) -> AppResult<Json<Value>> {
    let rows: Vec<(String, String, String, String, String, i64, DateTime<Utc>, i64)> = sqlx::query_as(
        "SELECT g.slug, g.name, m.slug, m.name, m.version, m.size_bytes, m.updated_at, \
                (SELECT count(*) FROM game_events e WHERE e.event = 'mod' AND e.game = g.slug AND e.version = m.slug) \
         FROM mods m JOIN games g ON g.id = m.game_id ORDER BY m.updated_at DESC",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!({
        "items": rows.into_iter().map(|(game, game_name, slug, name, version, size, at, n)| json!({
            "game": game, "game_name": game_name, "slug": slug, "name": name, "version": version, "size": size, "at": at, "downloads": n,
        })).collect::<Vec<_>>(),
    })))
}

// ---------- Journal et administrateurs ----------

pub async fn journal(State(state): State<AppState>, _: Admin, Query(p): Query<Page>) -> AppResult<Json<Value>> {
    let like = format!("%{}%", p.q.trim().to_lowercase().replace(['%', '_'], ""));
    let rows: Vec<(i64, DateTime<Utc>, String, String, String, String)> = sqlx::query_as(
        "SELECT id, at, actor, action, target, detail FROM admin_log \
         WHERE lower(actor || ' ' || action || ' ' || target || ' ' || detail) LIKE $1 ORDER BY at DESC LIMIT 100 OFFSET $2",
    )
    .bind(&like)
    .bind(p.page.clamp(0, 10_000) * 100)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!({
        "items": rows.into_iter().map(|(id, at, actor, action, target, detail)| json!({ "id": id, "at": at, "actor": actor, "action": action, "target": target, "detail": detail })).collect::<Vec<_>>(),
    })))
}

pub async fn admins(State(state): State<AppState>, _: Admin) -> AppResult<Json<Value>> {
    let rows: Vec<(Uuid, String, String, bool, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT id, username, email, is_admin, last_seen_at FROM users WHERE is_admin OR lower(email) = ANY($1) ORDER BY lower(username)",
    )
    .bind(&state.panel.admin_emails)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!({
        "items": rows.into_iter().map(|(id, username, email, is_admin, seen)| json!({
            "id": id, "username": username, "email": email, "by_email": !is_admin, "last_seen_at": seen,
        })).collect::<Vec<_>>(),
        "emails": state.panel.admin_emails,
    })))
}

/// Donne l'accès au panneau à un compte, par son pseudo ou son e-mail.
#[derive(Deserialize)]
pub struct Grant {
    login: String,
}

pub async fn grant(State(state): State<AppState>, admin: Admin, Json(g): Json<Grant>) -> AppResult<Json<Value>> {
    let login = g.login.trim().to_lowercase();
    let name: Option<String> = sqlx::query_scalar(
        "UPDATE users SET is_admin = true WHERE lower(username) = $1 OR lower(email) = $1 RETURNING username",
    )
    .bind(&login)
    .fetch_optional(&state.db)
    .await?;
    let name = name.ok_or_else(|| AppError::not_found(format!("Aucun compte « {} ».", g.login.trim())))?;
    log(&state, &admin, "accès admin donné", &name, "").await;
    Ok(Json(json!({ "ok": true, "username": name })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assets_are_sorted_by_platform() {
        assert_eq!(platform_of("epicube-hub-windows-x86_64-setup.exe"), "windows");
        assert_eq!(platform_of("epicube-hub-macos-universal.dmg"), "macos");
        assert_eq!(platform_of("epicube-hub-linux-amd64.deb"), "linux");
        assert_eq!(platform_of("epicube-craft-android.apk"), "android");
        assert_eq!(platform_of("SHA256SUMS"), "autre");
    }

    #[test]
    fn token_comparison() {
        assert!(same(b"abcdef", b"abcdef"));
        assert!(!same(b"abcdef", b"abcdeg"));
        assert!(!same(b"abc", b"abcd"));
    }
}
