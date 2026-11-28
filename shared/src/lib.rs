//! Types échangés entre le serveur, Epicube Hub et l'outil de publication.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// En-tête HTTP portant le jeton d'administration (publication).
pub const ADMIN_HEADER: &str = "x-admin-token";

/// Plateforme courante : "windows", "macos" ou "linux".
pub fn current_platform() -> &'static str {
    std::env::consts::OS
}

/// Architecture courante : "x86_64" ou "aarch64".
pub fn current_arch() -> &'static str {
    std::env::consts::ARCH
}

pub const PLATFORMS: [&str; 3] = ["windows", "macos", "linux"];

// ---------- Authentification ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisterRequest {
    pub username: String,
    pub email: String,
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginRequest {
    /// Nom d'utilisateur ou e-mail.
    pub login: String,
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: Uuid,
    pub username: String,
    pub email: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthResponse {
    pub token: String,
    pub user: User,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_at: Option<i64>,
    #[serde(default)]
    pub verification_required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangeEmailRequest {
    pub current_password: String,
    pub email: String,
}

/// Demande d'un jeton de jeu : l'application fournit la clé publique de sa session
/// (Ed25519, 32 octets en base64url), dont elle garde la partie privée.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameTokenRequest {
    pub session_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameTokenResponse {
    /// Jeton signé (JWT EdDSA) à remettre au jeu.
    pub token: String,
    /// Fin de validité, en secondes depuis 1970.
    pub expires_at: i64,
}

/// Clé publique du service de comptes (base64url), que les jeux utilisent pour vérifier les jetons.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceKeyResponse {
    pub key: String,
}

// ---------- Jeux ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameVersionInfo {
    pub version: String,
    pub size_bytes: i64,
    pub sha256: String,
    /// Chemin de l'exécutable, relatif à la racine de l'archive.
    pub executable: String,
    pub changelog: String,
    pub published_at: DateTime<Utc>,
    /// Adresse de téléchargement directe (archive hébergée sur GitHub).
    /// Absente : l'archive est servie par le serveur Epicube Hub.
    #[serde(default)]
    pub download_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameInfo {
    pub slug: String,
    pub name: String,
    pub description: String,
    /// Fichiers et dossiers du jeu à conserver lors d'une mise à jour (sauvegardes, réglages).
    #[serde(default)]
    pub preserve: Vec<String>,
    /// Vrai si le jeu est dans la bibliothèque du compte connecté.
    #[serde(default)]
    pub owned: bool,
    /// Dernière version disponible pour la plateforme demandée (None = pas encore publiée).
    pub latest: Option<GameVersionInfo>,
}

/// Lie un jeu aux releases d'un dépôt GitHub.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GithubLinkRequest {
    /// « propriétaire/dépôt »
    pub repo: String,
    /// Nom de l'exécutable dans l'archive, sans « .exe » (ajouté sous Windows).
    pub executable: String,
    /// Fichiers et dossiers à conserver lors des mises à jour.
    #[serde(default)]
    pub preserve: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpsertGameRequest {
    pub slug: String,
    pub name: String,
    pub description: String,
}

// ---------- Hub ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubRelease {
    pub version: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub notes: String,
    pub published_at: DateTime<Utc>,
    /// Adresse de téléchargement directe (exécutable hébergé sur GitHub).
    #[serde(default)]
    pub download_url: Option<String>,
}

// ---------- Erreurs ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiError {
    pub error: String,
}
