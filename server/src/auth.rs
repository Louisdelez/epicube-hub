//! Inscription, connexion et vérification des jetons de session.

use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use axum::{
    extract::{FromRequestParts, State},
    http::{header::AUTHORIZATION, request::Parts},
    Json,
};
use chrono::{Duration, Utc};
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use epicube_hub_shared::{
    AuthResponse, ChangeEmailRequest, ChangePasswordRequest, LoginRequest, RegisterRequest, User,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    error::{AppError, AppResult},
    AppState,
};

const SESSION_DAYS: i64 = 30;

#[derive(Serialize, Deserialize)]
struct Claims {
    sub: Uuid,
    exp: i64,
}

#[derive(sqlx::FromRow)]
struct UserRow {
    id: Uuid,
    username: String,
    email: String,
    password_hash: String,
}

impl From<UserRow> for User {
    fn from(r: UserRow) -> Self {
        User {
            id: r.id,
            username: r.username,
            email: r.email,
        }
    }
}

fn make_token(state: &AppState, user_id: Uuid) -> AppResult<String> {
    let claims = Claims {
        sub: user_id,
        exp: (Utc::now() + Duration::days(SESSION_DAYS)).timestamp(),
    };
    Ok(encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(state.jwt_secret.as_bytes())?,
    )?)
}

fn email_is_valid(email: &str) -> bool {
    email.len() <= 254
        && !email.contains(char::is_whitespace)
        && email
            .split_once('@')
            .is_some_and(|(l, d)| !l.is_empty() && d.contains('.') && !d.contains('@'))
}

async fn hash_password(password: String) -> AppResult<String> {
    let hash = tokio::task::spawn_blocking(move || {
        Argon2::default()
            .hash_password(password.as_bytes())
            .map(|h| h.to_string())
    })
    .await?
    .map_err(|e| anyhow::anyhow!("hachage du mot de passe : {e}"))?;
    Ok(hash)
}

async fn verify_password(password: String, hash: String) -> AppResult<bool> {
    Ok(tokio::task::spawn_blocking(move || {
        Argon2::default()
            .verify_password(password.as_bytes(), hash.as_str())
            .is_ok()
    })
    .await?)
}

pub async fn register(
    State(state): State<AppState>,
    Json(req): Json<RegisterRequest>,
) -> AppResult<Json<AuthResponse>> {
    let username = req.username.trim().to_string();
    let email = req.email.trim().to_lowercase();

    // 16 caractères au plus : c'est la limite des pseudos dans les jeux.
    if !(3..=crate::game_tokens::NAME_MAX).contains(&username.chars().count())
        || !username
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(AppError::bad(
            "Le nom d'utilisateur doit faire 3 à 16 caractères (lettres, chiffres, _ et -).",
        ));
    }
    if !email_is_valid(&email) {
        return Err(AppError::bad("Adresse e-mail invalide."));
    }
    if req.password.len() < 8 || req.password.len() > 256 {
        return Err(AppError::bad(
            "Le mot de passe doit faire au moins 8 caractères.",
        ));
    }

    let password_hash = hash_password(req.password).await?;
    let id = Uuid::new_v4();
    let result = sqlx::query(
        "INSERT INTO users (id, username, email, password_hash) VALUES ($1, $2, $3, $4)",
    )
    .bind(id)
    .bind(&username)
    .bind(&email)
    .bind(&password_hash)
    .execute(&state.db)
    .await;

    if let Err(e) = result {
        if e.as_database_error()
            .is_some_and(|d| d.is_unique_violation())
        {
            return Err(AppError::Conflict(
                "Ce nom d'utilisateur ou cet e-mail est déjà utilisé.".into(),
            ));
        }
        return Err(e.into());
    }

    tracing::info!("nouveau compte : {username}");
    Ok(Json(AuthResponse {
        token: make_token(&state, id)?,
        user: User {
            id,
            username,
            email,
        },
    }))
}

pub async fn login(
    State(state): State<AppState>,
    Json(req): Json<LoginRequest>,
) -> AppResult<Json<AuthResponse>> {
    let login = req.login.trim().to_lowercase();
    let row: Option<UserRow> = sqlx::query_as(
        "SELECT id, username, email, password_hash FROM users \
         WHERE lower(username) = $1 OR lower(email) = $1",
    )
    .bind(&login)
    .fetch_optional(&state.db)
    .await?;

    let invalid = || AppError::Unauthorized("Identifiants incorrects.".into());
    let row = row.ok_or_else(invalid)?;
    if !verify_password(req.password, row.password_hash.clone()).await? {
        return Err(invalid());
    }

    Ok(Json(AuthResponse {
        token: make_token(&state, row.id)?,
        user: row.into(),
    }))
}

pub async fn me(State(state): State<AppState>, AuthUser(id): AuthUser) -> AppResult<Json<User>> {
    let row: Option<UserRow> =
        sqlx::query_as("SELECT id, username, email, password_hash FROM users WHERE id = $1")
            .bind(id)
            .fetch_optional(&state.db)
            .await?;
    row.map(|r| Json(r.into()))
        .ok_or_else(|| AppError::Unauthorized("Compte introuvable.".into()))
}

pub async fn change_password(
    State(state): State<AppState>,
    AuthUser(id): AuthUser,
    Json(req): Json<ChangePasswordRequest>,
) -> AppResult<Json<serde_json::Value>> {
    if req.new_password.len() < 8 || req.new_password.len() > 256 {
        return Err(AppError::bad(
            "Le nouveau mot de passe doit faire au moins 8 caractères.",
        ));
    }
    let row: Option<(String,)> = sqlx::query_as("SELECT password_hash FROM users WHERE id = $1")
        .bind(id)
        .fetch_optional(&state.db)
        .await?;
    let (hash,) = row.ok_or_else(|| AppError::Unauthorized("Compte introuvable.".into()))?;
    if !verify_password(req.current_password, hash).await? {
        return Err(AppError::bad("Le mot de passe actuel est incorrect."));
    }
    let new_hash = hash_password(req.new_password).await?;
    sqlx::query("UPDATE users SET password_hash = $1 WHERE id = $2")
        .bind(&new_hash)
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn change_email(
    State(state): State<AppState>,
    AuthUser(id): AuthUser,
    Json(req): Json<ChangeEmailRequest>,
) -> AppResult<Json<User>> {
    let email = req.email.trim().to_lowercase();
    if !email_is_valid(&email) {
        return Err(AppError::bad("Adresse e-mail invalide."));
    }
    let row: Option<UserRow> =
        sqlx::query_as("SELECT id, username, email, password_hash FROM users WHERE id = $1")
            .bind(id)
            .fetch_optional(&state.db)
            .await?;
    let row = row.ok_or_else(|| AppError::Unauthorized("Compte introuvable.".into()))?;
    if !verify_password(req.current_password, row.password_hash.clone()).await? {
        return Err(AppError::bad("Le mot de passe est incorrect."));
    }
    let result = sqlx::query("UPDATE users SET email = $1 WHERE id = $2")
        .bind(&email)
        .bind(id)
        .execute(&state.db)
        .await;
    if let Err(e) = result {
        if e.as_database_error()
            .is_some_and(|d| d.is_unique_violation())
        {
            return Err(AppError::Conflict("Cette adresse e-mail est déjà utilisée.".into()));
        }
        return Err(e.into());
    }
    Ok(Json(User {
        id: row.id,
        username: row.username,
        email,
    }))
}

/// Extracteur : exige un en-tête `Authorization: Bearer <jeton>` valide.
pub struct AuthUser(pub Uuid);

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        let unauthorized = || AppError::Unauthorized("Session invalide ou expirée.".into());
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or_else(unauthorized)?;
        let data = decode::<Claims>(
            token,
            &DecodingKey::from_secret(state.jwt_secret.as_bytes()).map_err(|_| unauthorized())?,
            &Validation::default(),
        )
        .map_err(|_| unauthorized())?;
        Ok(AuthUser(data.claims.sub))
    }
}
