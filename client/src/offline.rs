//! Compte gardé sur cet ordinateur (« Se souvenir de moi ») : le profil, les jeux connus et de
//! quoi vérifier le mot de passe sans réseau. C'est ce qui permet le mode hors ligne : après
//! une première connexion en ligne, on peut se reconnecter et jouer sans Internet.
//!
//! Le mot de passe n'est jamais enregistré : seule une empreinte Argon2 salée l'est.

use std::fs;

use epicube_hub_shared::{GameInfo, User};
use serde::{Deserialize, Serialize};

use crate::config::Paths;

#[derive(Serialize, Deserialize, Clone)]
pub struct SavedAccount {
    pub user: User,
    /// Serveur auprès duquel le compte s'est connecté.
    pub server_url: String,
    /// Sel et empreinte du mot de passe (hexadécimal), pour la connexion hors ligne.
    #[serde(default)]
    salt: String,
    #[serde(default)]
    verifier: String,
    /// Derniers jeux connus, affichés tant que le serveur ne répond pas.
    #[serde(default)]
    pub games: Vec<GameInfo>,
}

fn file(paths: &Paths) -> std::path::PathBuf {
    paths.saved_account_file()
}

fn digest(password: &str, salt: &[u8]) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    argon2::Argon2::default()
        .hash_password_into(password.as_bytes(), salt, &mut out)
        .ok()?;
    Some(out)
}

impl SavedAccount {
    pub fn new(user: User, server_url: &str) -> Self {
        Self { user, server_url: server_url.into(), salt: String::new(), verifier: String::new(), games: Vec::new() }
    }

    pub fn load(paths: &Paths) -> Option<Self> {
        serde_json::from_slice(&fs::read(file(paths)).ok()?).ok()
    }

    pub fn save(&self, paths: &Paths) {
        let path = file(paths);
        let Ok(bytes) = serde_json::to_vec(self) else { return };
        let tmp = path.with_extension("tmp");
        if fs::write(&tmp, bytes).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
            }
            let _ = fs::rename(&tmp, &path);
        }
    }

    pub fn forget(paths: &Paths) {
        let _ = fs::remove_file(file(paths));
    }

    /// Retient le mot de passe sous forme d'empreinte, pour une connexion hors ligne.
    pub fn set_password(&mut self, password: &str) {
        let salt: [u8; 16] = rand::random();
        if let Some(hash) = digest(password, &salt) {
            self.salt = hex::encode(salt);
            self.verifier = hex::encode(hash);
        }
    }

    pub fn can_login_offline(&self) -> bool {
        !self.verifier.is_empty()
    }

    /// Le nom saisi désigne-t-il ce compte (pseudo ou e-mail, sans tenir compte de la casse) ?
    pub fn matches(&self, login: &str, server_url: &str) -> bool {
        let login = login.trim();
        self.server_url == server_url
            && (self.user.username.eq_ignore_ascii_case(login) || self.user.email.eq_ignore_ascii_case(login))
    }

    pub fn check_password(&self, password: &str) -> bool {
        let (Ok(salt), Ok(expected)) = (hex::decode(&self.salt), hex::decode(&self.verifier)) else {
            return false;
        };
        let Some(hash) = digest(password, &salt) else { return false };
        // Comparaison sans arrêt anticipé.
        expected.len() == hash.len() && expected.iter().zip(hash).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> SavedAccount {
        let user = User { id: uuid::Uuid::nil(), username: "Hanako".into(), email: "hanako@exemple.ch".into() };
        SavedAccount::new(user, "https://epicube.ch")
    }

    #[test]
    fn offline_password_is_checked_without_being_stored() {
        let mut a = account();
        assert!(!a.can_login_offline());
        assert!(!a.check_password("secret-123"));
        a.set_password("secret-123");
        assert!(a.can_login_offline());
        assert!(a.check_password("secret-123"));
        assert!(!a.check_password("secret-124"));
        let saved = serde_json::to_string(&a).unwrap();
        assert!(!saved.contains("secret-123"));
    }

    #[test]
    fn account_matches_username_or_email_on_the_same_server() {
        let a = account();
        assert!(a.matches("hanako", "https://epicube.ch"));
        assert!(a.matches(" HANAKO@exemple.ch ", "https://epicube.ch"));
        assert!(!a.matches("hanako", "https://autre.exemple"));
        assert!(!a.matches("taro", "https://epicube.ch"));
    }

    #[test]
    fn saved_account_round_trips_on_disk() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../target/essai-compte-{}", uuid::Uuid::new_v4()));
        let paths = Paths::at(dir.clone());
        let mut a = account();
        a.set_password("secret-123");
        a.save(&paths);
        let back = SavedAccount::load(&paths).unwrap();
        assert!(back.check_password("secret-123"));
        SavedAccount::forget(&paths);
        assert!(SavedAccount::load(&paths).is_none());
        let _ = fs::remove_dir_all(dir);
    }
}
