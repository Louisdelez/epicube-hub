//! Serveur d'Epicube Hub : comptes, catalogue de jeux, distribution des mises à jour.

mod admin;
mod auth;
mod error;
mod game_tokens;
mod games;
mod github;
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

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub jwt_secret: Arc<str>,
    pub admin_token: Arc<str>,
    pub storage_dir: Arc<PathBuf>,
    /// Clé qui signe les jetons de jeu (compte unique dans les jeux).
    pub account_key: Arc<ed25519_dalek::SigningKey>,
    pub http: reqwest::Client,
    /// Jeton GitHub facultatif (dépôts privés, limite de requêtes plus haute).
    pub github_token: Option<Arc<str>>,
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

    let jwt_secret = env("JWT_SECRET")?;
    let admin_token = env("ADMIN_TOKEN")?;
    anyhow::ensure!(
        jwt_secret.len() >= 16,
        "JWT_SECRET doit faire au moins 16 caractères"
    );
    anyhow::ensure!(
        admin_token.len() >= 8,
        "ADMIN_TOKEN doit faire au moins 8 caractères"
    );
    let storage_dir = PathBuf::from(std::env::var("STORAGE_DIR").unwrap_or("./storage".into()));
    std::fs::create_dir_all(&storage_dir)?;
    let bind_addr = std::env::var("BIND_ADDR").unwrap_or("0.0.0.0:8080".into());

    let db = PgPoolOptions::new()
        .max_connections(10)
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

    let state = AppState {
        db,
        jwt_secret: jwt_secret.into(),
        admin_token: admin_token.into(),
        account_key: Arc::new(account_key),
        storage_dir: Arc::new(storage_dir),
        http: reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .build()?,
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
    // Dépôt dont les releases fournissent les mises à jour de l'application (vide : désactivé).
    let hub_repo = std::env::var("HUB_GITHUB_REPO")
        .unwrap_or_else(|_| "Louisdelez/epicube-hub".into())
        .trim()
        .to_string();
    github::spawn_sync_loop(
        state.clone(),
        std::time::Duration::from_secs(sync_seconds),
        (!hub_repo.is_empty()).then_some(hub_repo),
    );

    let admin_routes = Router::new()
        .route("/games", post(admin::upsert_game))
        .route("/games/{slug}", delete(admin::delete_game))
        .route("/games/{slug}/versions", post(admin::upload_game_version))
        .route("/games/{slug}/github", post(admin::link_github))
        .route("/hub", post(admin::upload_hub))
        // Les archives de jeux peuvent être volumineuses : pas de limite de taille ici.
        .layer(DefaultBodyLimit::disable());

    let app = Router::new()
        .route("/api/health", get(|| async { "ok" }))
        .route("/api/auth/register", post(auth::register))
        .route("/api/auth/login", post(auth::login))
        .route("/api/auth/me", get(auth::me))
        .route("/api/auth/password", post(auth::change_password))
        .route("/api/auth/email", post(auth::change_email))
        .route("/api/auth/game-token", post(game_tokens::game_token))
        .route("/api/auth/service-key", get(game_tokens::service_key))
        .route("/api/games", get(games::list_games))
        .route(
            "/api/library/{slug}",
            post(games::add_to_library).delete(games::remove_from_library),
        )
        .route("/api/games/{slug}/download", get(games::download_game))
        .route("/api/hub/latest", get(games::hub_latest))
        .route("/api/hub/download", get(games::hub_download))
        .nest("/api/admin", admin_routes)
        .merge(web::routes())
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    tracing::info!("serveur à l'écoute sur http://{bind_addr}");
    axum::serve(listener, app).await?;
    Ok(())
}
