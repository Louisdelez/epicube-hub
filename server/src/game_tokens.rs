//! Compte unique dans les jeux : Epicube Hub signe des jetons que les jeux et leurs serveurs
//! vérifient avec sa seule clé publique, sans jamais le contacter ni voir de mot de passe.
//!
//! Format (celui qu'attend Epicube Craft, voir sa documentation `docs/comptes.md`) : un JWT
//! signé en EdDSA (Ed25519) contenant l'identifiant du compte, le pseudo, la date de fin et
//! la clé publique de session fournie par l'application. Le joueur prouve ensuite au serveur
//! de jeu qu'il détient la clé privée de session : un jeton intercepté ne suffit donc pas.

use std::path::Path;

use anyhow::{Context, Result};
use axum::{extract::State, Json};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use chrono::Utc;
use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use epicube_hub_shared::{GameTokenRequest, GameTokenResponse, ServiceKeyResponse};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    auth::AuthUser,
    error::{AppError, AppResult},
    AppState,
};

/// Durée de validité d'un jeton de jeu.
const TOKEN_HOURS: i64 = 24;
/// Longueur maximale d'un pseudo acceptée par les jeux.
pub const NAME_MAX: usize = 16;
/// Fichier de la clé de signature, dans le dossier de stockage du serveur.
const KEY_FILE: &str = "cle-comptes";

/// Charge la clé de signature des comptes, ou la crée au premier démarrage.
///
/// Cette clé ne doit jamais changer ni se perdre : sa partie publique est inscrite dans les
/// jeux. `ACCOUNT_SIGNING_KEY` (graine de 32 octets en base64url) a priorité sur le fichier.
pub fn load_or_create_key(storage_dir: &Path) -> Result<SigningKey> {
    let parse = |text: &str| -> Result<SigningKey> {
        let bytes: [u8; 32] = B64
            .decode(text.trim())
            .ok()
            .and_then(|b| b.try_into().ok())
            .context("clé de signature des comptes illisible (32 octets en base64url attendus)")?;
        Ok(SigningKey::from_bytes(&bytes))
    };
    if let Ok(value) = std::env::var("ACCOUNT_SIGNING_KEY") {
        if !value.trim().is_empty() {
            return parse(&value);
        }
    }
    let file = storage_dir.join(KEY_FILE);
    if file.exists() {
        return parse(&std::fs::read_to_string(&file)?);
    }
    let seed: [u8; 32] = rand::random();
    std::fs::write(&file, B64.encode(seed))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600))?;
    }
    tracing::warn!(
        "clé de signature des comptes créée dans {} : sauvegardez ce fichier, les jeux en dépendent",
        file.display()
    );
    Ok(SigningKey::from_bytes(&seed))
}

pub fn public_key_text(key: &SigningKey) -> String {
    B64.encode(key.verifying_key().to_bytes())
}

#[derive(Serialize)]
struct Header {
    alg: &'static str,
    typ: &'static str,
}

#[derive(Serialize)]
struct Payload<'a> {
    sub: String,
    name: &'a str,
    exp: i64,
    key: &'a str,
}

/// Signe un jeton de jeu pour ce compte et cette clé de session.
fn issue(key: &SigningKey, user_id: Uuid, name: &str, session_key: &str, expires: i64) -> String {
    let header = B64.encode(serde_json::to_vec(&Header { alg: "EdDSA", typ: "JWT" }).unwrap_or_default());
    let payload = Payload {
        sub: user_id.to_string(),
        name,
        exp: expires,
        key: session_key,
    };
    let body = B64.encode(serde_json::to_vec(&payload).unwrap_or_default());
    let signed = format!("{header}.{body}");
    let signature = key.sign(signed.as_bytes());
    format!("{signed}.{}", B64.encode(signature.to_bytes()))
}

/// Compte auquel appartient ce jeton de jeu, s'il est bien signé par nous et encore valide.
pub fn verify(key: &SigningKey, token: &str) -> Option<Uuid> {
    use ed25519_dalek::Verifier;
    let (signed, signature) = token.trim().rsplit_once('.')?;
    let (_, body) = signed.split_once('.')?;
    let signature: [u8; 64] = B64.decode(signature).ok()?.try_into().ok()?;
    key.verifying_key().verify(signed.as_bytes(), &ed25519_dalek::Signature::from_bytes(&signature)).ok()?;
    let payload: serde_json::Value = serde_json::from_slice(&B64.decode(body).ok()?).ok()?;
    if payload["exp"].as_i64()? < Utc::now().timestamp() {
        return None;
    }
    payload["sub"].as_str()?.parse().ok()
}

/// Clé publique du service de comptes, à inscrire dans les jeux et leurs serveurs.
pub async fn service_key(State(state): State<AppState>) -> Json<ServiceKeyResponse> {
    Json(ServiceKeyResponse {
        key: public_key_text(&state.account_key),
    })
}

/// Remet à l'application un jeton de jeu pour le compte connecté.
pub async fn game_token(
    State(state): State<AppState>,
    AuthUser(user_id): AuthUser,
    Json(req): Json<GameTokenRequest>,
) -> AppResult<Json<GameTokenResponse>> {
    // La clé de session doit être une clé publique Ed25519 valide.
    let session: [u8; 32] = B64
        .decode(req.session_key.trim())
        .ok()
        .and_then(|b| b.try_into().ok())
        .ok_or_else(|| AppError::bad("Clé de session invalide."))?;
    VerifyingKey::from_bytes(&session).map_err(|_| AppError::bad("Clé de session invalide."))?;

    let row: Option<(String,)> = sqlx::query_as("SELECT username FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(&state.db)
        .await?;
    let (username,) = row.ok_or_else(|| AppError::Unauthorized("Compte introuvable.".into()))?;
    if username.chars().count() > NAME_MAX {
        return Err(AppError::bad(format!(
            "Votre nom d'utilisateur dépasse {NAME_MAX} caractères : les jeux ne peuvent pas l'afficher."
        )));
    }

    let expires = (Utc::now() + chrono::Duration::hours(TOKEN_HOURS)).timestamp();
    let token = issue(
        &state.account_key,
        user_id,
        &username,
        &B64.encode(session),
        expires,
    );
    Ok(Json(GameTokenResponse {
        token,
        expires_at: expires,
    }))
}
