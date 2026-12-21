//! Serveur d'Epicube Hub : comptes, catalogue de jeux, distribution des mises à jour.

mod admin;
mod auth;
mod error;
mod friends;
mod game_tokens;
mod games;
mod github;
mod mods;
mod gateway;
mod metrics;
mod panel;
mod relay;
mod telemetry;
mod skins;
mod reports;
mod servers;
mod store;
mod web;

use std::{path::PathBuf, sync::Arc};

use anyhow::Context;
use axum::{
    extract::DefaultBodyLimit,
    routing::{delete, get, post},
    Router,
};
use sqlx::postgres::{PgPool, PgPoolOptions};
use tower_http::trace::TraceLayer;

/// Le jeu web n'est pas servi par le Hub : il est sur https://craft.epicube.ch.
async fn to_craft() -> axum::response::Redirect {
    axum::response::Redirect::permanent("https://craft.epicube.ch/")
}

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub auth: auth::SupabaseAuth,
    pub admin_token: Arc<str>,
    pub storage_dir: Arc<PathBuf>,
    /// Clé qui signe les jetons de jeu (compte unique dans les jeux).
    pub account_key: Arc<ed25519_dalek::SigningKey>,
    pub http: reqwest::Client,
    /// Jeton GitHub facultatif (dépôts privés, limite de requêtes plus haute).
    pub github_token: Option<Arc<str>>,
    /// Annuaire des parties en ligne.
    pub servers: Arc<servers::Directory>,
    /// Qui est en ligne, et où.
    pub presence: Arc<friends::Presence>,
    /// Relais des parties hébergées chez les joueurs.
    pub relay: Arc<relay::Relay>,
    /// Port d'écoute du relais, sur cette machine : la passerelle WebSocket s'y connecte.
    pub relay_port: u16,
    /// Mesures pour le panneau d'administration.
    pub metrics: Arc<metrics::Metrics>,
    /// Panneau d'administration : sessions, administrateurs, chiffres de GitHub.
    pub panel: Arc<panel::PanelState>,
    /// Dépôt GitHub dont les releases fournissent l'application.
    pub hub_repo: Option<Arc<str>>,
}

fn env(name: &str) -> anyhow::Result<String> {
    std::env::var(name).with_context(|| format!("variable d'environnement {name} manquante"))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,tower_http=info".into()),
        )
        .init();

    let auth = auth::SupabaseAuth::new(&env("SUPABASE_AUTH_URL")?, env("SUPABASE_ANON_KEY")?, &env("PUBLIC_SITE_URL")?)?;
    let admin_token = env("ADMIN_TOKEN")?;
    anyhow::ensure!(
        admin_token.len() >= 8,
        "ADMIN_TOKEN doit faire au moins 8 caractères"
    );
    let storage_dir = PathBuf::from(std::env::var("STORAGE_DIR").unwrap_or("./storage".into()));
    std::fs::create_dir_all(&storage_dir)?;
    let bind_addr = std::env::var("BIND_ADDR").unwrap_or("0.0.0.0:8080".into());

    let db = PgPoolOptions::new()
        .max_connections(10)
        .after_connect(|conn, _| Box::pin(async move {
            sqlx::query("SET search_path TO epicube_hub, public").execute(conn).await?;
            Ok(())
        }))
        .connect(&env("DATABASE_URL")?)
        .await
        .context("connexion à PostgreSQL impossible")?;
    sqlx::migrate!("./migrations")
        .run(&db)
        .await
        .context("échec des migrations")?;

    let account_key = game_tokens::load_or_create_key(&storage_dir)?;
    tracing::info!(
        "clé publique des comptes (à inscrire dans les jeux) : {}",
        game_tokens::public_key_text(&account_key)
    );

    // Relais des parties : RELAY_ADDR est l'adresse d'écoute (vide : pas de relais), RELAY_PUBLIC
    // celle que les joueurs composent (« epicube.ch:25601 »).
    let relay_addr = std::env::var("RELAY_ADDR").unwrap_or("0.0.0.0:25601".into()).trim().to_string();
    let relay_public = std::env::var("RELAY_PUBLIC").ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty() && !relay_addr.is_empty());
    let relay_port = relay_addr.rsplit(':').next().and_then(|p| p.parse().ok()).unwrap_or(25601);
    let relay = Arc::new(relay::Relay::new(relay_public));
    if relay.public.is_some() {
        let (relay, addr) = (relay.clone(), relay_addr);
        tokio::spawn(async move {
            if let Err(e) = relay::serve(relay, addr).await {
                tracing::error!("relais des parties arrêté : {e:#}");
            }
        });
    } else {
        tracing::warn!("RELAY_PUBLIC absent : pas de relais, les parties hébergées derrière une box ne seront pas joignables");
    }

    // Dépôt dont les releases fournissent les mises à jour de l'application (vide : désactivé).
    let hub_repo = std::env::var("HUB_GITHUB_REPO")
        .unwrap_or_else(|_| "Louisdelez/epicube-hub".into())
        .trim()
        .to_string();
    let metrics = Arc::new(metrics::Metrics::new(metrics::configured_services(&auth.health_url(), relay.public.is_some())));
    let state = AppState {
        db,
        metrics,
        panel: Arc::new(panel::PanelState::from_env()),
        hub_repo: (!hub_repo.is_empty()).then(|| hub_repo.as_str().into()),
        auth,
        admin_token: admin_token.into(),
        account_key: Arc::new(account_key),
        storage_dir: Arc::new(storage_dir),
        http: reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .build()?,
        servers: Arc::new(servers::Directory::default()),
        presence: Arc::new(friends::Presence::default()),
        relay,
        relay_port,
        github_token: std::env::var("GITHUB_TOKEN")
            .ok()
            .filter(|t| !t.trim().is_empty())
            .map(|t| t.trim().into()),
    };

    // Relit régulièrement les releases GitHub des jeux liés à un dépôt.
    let sync_seconds = std::env::var("GITHUB_SYNC_SECONDS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(120)
        .max(30);
    metrics::spawn_sampler(state.clone());
    github::spawn_sync_loop(
        state.clone(),
        std::time::Duration::from_secs(sync_seconds),
        (!hub_repo.is_empty()).then_some(hub_repo),
    );

    let admin_routes = Router::new()
        .route("/games/{slug}/versions", post(admin::upload_game_version))
        .route("/games/{slug}/mods", post(mods::publish))
        .route("/games/{slug}/mods/{id}", delete(mods::delete))
        .route("/hub", post(admin::upload_hub))
        .route("/reports", get(reports::list))
        .route("/reports/{id}", get(reports::show).delete(reports::delete))
        .route("/reports/{id}/status", post(reports::set_status))
        // Panneau d'administration (admin.epicube.ch).
        .route("/session", post(panel::session))
        .route("/me", get(panel::me))
        .route("/overview", get(panel::overview))
        .route("/metrics", get(panel::metrics))
        .route("/system", get(panel::system))
        .route("/users", get(panel::users))
        .route("/users/{id}", get(panel::user).post(panel::update_user))
        .route("/games", get(panel::games).post(admin::upsert_game))
        .route("/games/{slug}", get(panel::game).delete(admin::delete_game))
        .route("/games/{slug}/sync", post(panel::sync_game))
        .route("/games/{slug}/github", post(admin::link_github).delete(panel::unlink_github))
        .route("/games/{slug}/versions/{id}", delete(panel::delete_version))
        .route("/downloads", get(panel::downloads))
        .route("/live", get(panel::live))
        .route("/live/servers/{id}", delete(panel::remove_server))
        .route("/skins", get(panel::skins))
        .route("/skins/{id}", delete(panel::delete_skin))
        .route("/mods", get(panel::all_mods))
        .route("/log", get(panel::journal))
        .route("/admins", get(panel::admins).post(panel::grant))
        // Les archives de jeux peuvent être volumineuses : pas de limite de taille ici.
        .layer(DefaultBodyLimit::disable());

    let app = Router::new()
        .route("/api/health", get(|| async { "ok" }))
        .route("/auth/v1/verify", get(auth::verify_link))
        .route("/api/auth/register", post(auth::register))
        .route("/api/auth/login", post(auth::login))
        .route("/api/auth/refresh", post(auth::refresh))
        .route("/api/auth/logout", post(auth::logout))
        .route("/api/auth/recover", post(auth::recover))
        .route("/api/auth/resend", post(auth::resend))
        .route("/api/auth/reset-password", post(auth::reset_password))
        .route("/api/auth/me", get(auth::me))
        .route("/api/auth/password", post(auth::change_password))
        .route("/api/auth/email", post(auth::change_email))
        .route("/api/auth/game-token", post(game_tokens::game_token))
        .route("/api/auth/service-key", get(game_tokens::service_key))
        .route("/api/games", get(games::list_games))
        // Hub mobile (mobile.epicube.ch) : catalogue public, sans compte.
        .route("/api/store", get(store::catalog))
        .route(
            "/api/library/{slug}",
            post(games::add_to_library).delete(games::remove_from_library),
        )
        .route("/api/games/{slug}/download", get(games::download_game))
        .route("/api/friends", get(friends::list).post(friends::ask))
        .route("/api/friends/{id}", delete(friends::remove))
        .route("/api/friends/{id}/accept", post(friends::accept))
        .route("/api/friends/presence", post(friends::presence))
        .route("/api/friends/{id}/messages", get(friends::conversation).post(friends::send))
        .route("/api/skins", get(skins::list).post(skins::publish))
        .route("/api/skins/me", get(skins::me))
        .route("/api/skins/{id}", delete(skins::remove))
        .route("/api/skins/{id}/png", get(skins::image))
        .route("/api/relay/ws", get(gateway::open))
        .route("/api/games/{slug}/servers", get(servers::list).post(servers::announce))
        .route("/api/games/{slug}/servers/{id}", axum::routing::put(servers::heartbeat).delete(servers::remove))
        .route("/api/games/{slug}/mods", get(mods::list))
        .route("/api/games/{slug}/mods/{id}/download", get(mods::download))
        .route("/api/reports", post(reports::create))
        .route("/api/telemetry", post(telemetry::report))
        .route("/api/hub/latest", get(games::hub_latest))
        .route("/api/hub/download", get(games::hub_download))
        .nest("/api/admin", admin_routes)
        .merge(web::routes())
        // Le jeu web d'Epicube Craft vit chez lui, sur craft.epicube.ch : l'ancienne adresse /jouer y renvoie.
        .route("/jouer", get(to_craft))
        .route("/jouer/", get(to_craft))
        .route("/jouer/{*rest}", get(to_craft))
        .layer(axum::middleware::from_fn_with_state(state.clone(), metrics::count_requests))
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    tracing::info!("serveur à l'écoute sur http://{bind_addr}");
    // L'adresse de celui qui parle sert à l'annuaire des parties.
    axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>()).await?;
    Ok(())
}
