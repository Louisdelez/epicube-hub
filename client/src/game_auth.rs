//! Compte unique dans les jeux : l'application obtient du serveur un jeton de jeu signé et le
//! remet à chaque jeu qu'elle lance, qui est ainsi connecté au compte sans rien demander.
//!
//! L'application crée une paire de clés de session (Ed25519) : la partie publique est inscrite
//! dans le jeton, la partie privée est remise au jeu, qui s'en sert pour prouver aux serveurs
//! qu'il est bien le détenteur du jeton.

use std::time::{SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ed25519_dalek::{Signature, SigningKey, VerifyingKey};
use epicube_hub_shared::GameTokenResponse;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{api::Api, config::Paths};

/// Variables d'environnement lues par les jeux Epicube.
pub const TOKEN_ENV: &str = "EPICUBE_JETON";
pub const SESSION_ENV: &str = "EPICUBE_CLE_SESSION";
pub const SERVICE_ENV: &str = "EPICUBE_CLE_COMPTES";
/// Adresse d'Epicube Hub, où le jeu lit sa bibliothèque de mods.
pub const HUB_ENV: &str = "EPICUBE_HUB";

/// Un jeton est renouvelé quand il lui reste moins que cette durée, pour qu'une longue
/// partie ne se retrouve pas avec une session expirée.
const RENEW_BEFORE_SECS: i64 = 6 * 3600;

#[derive(Serialize, Deserialize, Clone)]
pub struct GameSession {
    pub user_id: Uuid,
    /// Origine du service qui a signé ce jeton : ne pas réutiliser un autre serveur.
    #[serde(default)]
    pub server_url: String,
    /// Clé publique transmise au jeu et à son serveur solo pour vérifier le compte.
    #[serde(default)]
    pub service_key: String,
    /// Jeton signé par le serveur.
    pub token: String,
    /// Clé privée de session (graine de 32 octets, en base64url).
    pub secret: String,
    /// Fin de validité, en secondes depuis 1970.
    pub expires_at: i64,
}

impl GameSession {
    /// Variables à fournir au jeu lancé.
    pub fn env(&self) -> [(&'static str, &str); 3] {
        [(TOKEN_ENV, &self.token), (SESSION_ENV, &self.secret), (SERVICE_ENV, &self.service_key)]
    }

    fn belongs_to(&self, user_id: Uuid, server_url: &str) -> bool {
        self.user_id == user_id && self.server_url == server_url && public_key(&self.service_key).is_some()
    }
}

fn public_key(text: &str) -> Option<VerifyingKey> {
    let bytes: [u8; 32] = B64.decode(text).ok()?.try_into().ok()?;
    VerifyingKey::from_bytes(&bytes).ok()
}

/// Vérifie la signature et le lien compte/session avant de remettre le jeton au jeu.
fn verified(response: &GameTokenResponse, service: &str, user_id: Uuid, session_key: &[u8; 32]) -> bool {
    let check = || -> Option<()> {
        let mut parts = response.token.split('.');
        let (header, body, sig) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() { return None; }
        let signature = Signature::from_slice(&B64.decode(sig).ok()?).ok()?;
        public_key(service)?.verify_strict(format!("{header}.{body}").as_bytes(), &signature).ok()?;
        let header: serde_json::Value = serde_json::from_slice(&B64.decode(header).ok()?).ok()?;
        let body: serde_json::Value = serde_json::from_slice(&B64.decode(body).ok()?).ok()?;
        if header.get("alg")?.as_str()? != "EdDSA"
            || body.get("sub")?.as_str()?.parse::<Uuid>().ok()? != user_id
            || body.get("key")?.as_str()? != B64.encode(session_key)
            || body.get("exp")?.as_i64()? != response.expires_at { return None; }
        Some(())
    };
    check().is_some()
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
    let cached = load(paths).filter(|s| s.belongs_to(user_id, api.server_url()));
    if let Some(session) = &cached {
        if session.expires_at - now() > RENEW_BEFORE_SECS {
            return cached;
        }
    }

    // Nouvelle paire de clés de session ; seule la partie publique part au serveur.
    let seed: [u8; 32] = rand::random();
    let public = SigningKey::from_bytes(&seed).verifying_key().to_bytes();
    let service = match api.service_key().await {
        Ok(response) if public_key(&response.key).is_some() => response.key,
        _ => return cached,
    };
    match api.game_token(&B64.encode(public)).await {
        Ok(response) if verified(&response, &service, user_id, &public) => {
            let session = GameSession {
                user_id,
                server_url: api.server_url().to_string(),
                service_key: service,
                token: response.token,
                secret: B64.encode(seed),
                expires_at: response.expires_at,
            };
            save(paths, &session);
            Some(session)
        }
        _ => cached,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::Signer;

    fn signed() -> (GameTokenResponse, String, Uuid, [u8; 32]) {
        let service = SigningKey::from_bytes(&[7; 32]);
        let session = SigningKey::from_bytes(&[8; 32]).verifying_key().to_bytes();
        let id = Uuid::from_u128(0x123456781234423481231234567890ab);
        let header = B64.encode(br#"{"alg":"EdDSA","typ":"JWT"}"#);
        let body = B64.encode(serde_json::to_vec(&serde_json::json!({"sub":id,"name":"Hanako","key":B64.encode(session),"exp":2000000000})).unwrap());
        let payload = format!("{header}.{body}");
        let token = format!("{payload}.{}", B64.encode(service.sign(payload.as_bytes()).to_bytes()));
        (GameTokenResponse { token, expires_at: 2000000000 }, B64.encode(service.verifying_key().to_bytes()), id, session)
    }

    #[test]
    fn game_token_requires_the_right_service_account_and_session() {
        let (response, key, id, session) = signed();
        assert!(verified(&response, &key, id, &session));
        let other = B64.encode(SigningKey::from_bytes(&[9; 32]).verifying_key().to_bytes());
        assert!(!verified(&response, &other, id, &session));
        assert!(!verified(&response, &key, Uuid::nil(), &session));
        assert!(!verified(&response, &key, id, &[0; 32]));
    }

    #[test]
    fn altered_or_malformed_game_tokens_are_rejected() {
        let (mut response, key, id, session) = signed();
        response.expires_at += 1;
        assert!(!verified(&response, &key, id, &session));
        response.token.push_str(".extra");
        assert!(!verified(&response, &key, id, &session));
        assert!(public_key("not-a-public-key").is_none());
    }

    #[test]
    fn game_environment_includes_public_service_key_and_cache_is_scoped() {
        let (response, key, id, _) = signed();
        let session = GameSession { user_id:id, server_url:"https://epicube.ch".into(), service_key:key.clone(), token:response.token, secret:"session-secret".into(), expires_at:response.expires_at };
        assert!(session.belongs_to(id, "https://epicube.ch"));
        assert!(!session.belongs_to(id, "https://other.example"));
        assert!(!session.belongs_to(Uuid::nil(), "https://epicube.ch"));
        assert_eq!(session.env()[2], (SERVICE_ENV, key.as_str()));
        let mut old = serde_json::to_value(&session).unwrap();
        old.as_object_mut().unwrap().remove("service_key");
        let old: GameSession = serde_json::from_value(old).unwrap();
        assert!(!old.belongs_to(id, "https://epicube.ch"));
    }
}
