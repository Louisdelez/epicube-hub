//! Compte unique dans les jeux : l'application obtient du serveur un jeton de jeu signé et le
//! remet à chaque jeu qu'elle lance, qui est ainsi connecté au compte sans rien demander.
//!
//! L'application crée une paire de clés de session (Ed25519) : la partie publique est inscrite
//! dans le jeton, la partie privée est remise au jeu, qui s'en sert pour prouver aux serveurs
//! qu'il est bien le détenteur du jeton.

use std::time::{SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{api::Api, config::Paths};

/// Variables d'environnement lues par les jeux Epicube.
pub const TOKEN_ENV: &str = "EPICUBE_JETON";
pub const SESSION_ENV: &str = "EPICUBE_CLE_SESSION";

/// Un jeton est renouvelé quand il lui reste moins que cette durée, pour qu'une longue
/// partie ne se retrouve pas avec une session expirée.
const RENEW_BEFORE_SECS: i64 = 6 * 3600;

#[derive(Serialize, Deserialize, Clone)]
pub struct GameSession {
    pub user_id: Uuid,
    /// Jeton signé par le serveur.
    pub token: String,
    /// Clé privée de session (graine de 32 octets, en base64url).
    pub secret: String,
    /// Fin de validité, en secondes depuis 1970.
    pub expires_at: i64,
}

impl GameSession {
    /// Variables à fournir au jeu lancé.
    pub fn env(&self) -> [(&'static str, &str); 2] {
        [(TOKEN_ENV, &self.token), (SESSION_ENV, &self.secret)]
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn load(paths: &Paths) -> Option<GameSession> {
    let bytes = std::fs::read(paths.game_session_file()).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn save(paths: &Paths, session: &GameSession) {
    let file = paths.game_session_file();
    if let Ok(bytes) = serde_json::to_vec(session) {
        if std::fs::write(&file, bytes).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600));
            }
        }
    }
}

/// Oublie la session de jeu (déconnexion).
pub fn forget(paths: &Paths) {
    let _ = std::fs::remove_file(paths.game_session_file());
}

/// Renvoie une session de jeu pour ce compte : celle déjà obtenue si elle est encore valable
/// assez longtemps, sinon une nouvelle. Sans réseau, la dernière session connue est rendue
/// même périmée : les jeux l'acceptent pour jouer en solo.
pub async fn obtain(api: &Api, paths: &Paths, user_id: Uuid) -> Option<GameSession> {
    let cached = load(paths).filter(|s| s.user_id == user_id);
    if let Some(session) = &cached {
        if session.expires_at - now() > RENEW_BEFORE_SECS {
            return cached;
        }
    }

    // Nouvelle paire de clés de session ; seule la partie publique part au serveur.
    let seed: [u8; 32] = rand::random();
    let public = SigningKey::from_bytes(&seed).verifying_key().to_bytes();
    match api.game_token(&B64.encode(public)).await {
        Ok(response) => {
            let session = GameSession {
                user_id,
                token: response.token,
                secret: B64.encode(seed),
                expires_at: response.expires_at,
            };
            save(paths, &session);
            Some(session)
        }
        Err(_) => cached,
    }
}
