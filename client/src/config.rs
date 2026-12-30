//! Emplacements sur disque, réglages, session et liste des jeux installés.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use serde::{de::DeserializeOwned, Deserialize, Serialize};

pub const DEFAULT_SERVER: &str = crate::server_defaults::PRODUCTION_SERVER;

#[derive(Clone)]
pub struct Paths {
    root: PathBuf,
    /// Dossier de jeux choisi sur un autre disque. `None` : celui de l'application.
    library: Option<PathBuf>,
}

impl Paths {
    pub fn new() -> Self {
        // EPICUBE_HUB_DATA_DIR permet d'isoler plusieurs installations (tests, développement).
        let root = std::env::var_os("EPICUBE_HUB_DATA_DIR")
            .map(PathBuf::from)
            .or_else(|| {
                directories::ProjectDirs::from("", "", "EpicubeHub")
                    .map(|d| d.data_dir().to_path_buf())
            })
            .unwrap_or_else(|| PathBuf::from("epicube-hub-data"));
        Self::at(root)
    }

    /// Dossier de données choisi explicitement.
    pub fn at(root: PathBuf) -> Self {
        let paths = Self { root, library: None };
        let _ = fs::create_dir_all(paths.games_dir());
        let _ = fs::create_dir_all(paths.logs_dir());
        let _ = fs::create_dir_all(paths.downloads_dir());
        paths
    }

    /// Les mêmes emplacements, mais avec les jeux et leur téléchargement dans `library`.
    pub fn in_library(&self, library: Option<PathBuf>) -> Self {
        Self { root: self.root.clone(), library }
    }
    pub fn library(&self) -> Option<&PathBuf> {
        self.library.as_ref()
    }

    /// Dossier de jeux de l'application, sur le disque où elle garde ses données.
    pub fn app_games_dir(&self) -> PathBuf {
        self.root.join("games")
    }
    pub fn games_dir(&self) -> PathBuf {
        self.library.clone().unwrap_or_else(|| self.app_games_dir())
    }
    pub fn game_dir(&self, slug: &str) -> PathBuf {
        self.games_dir().join(slug)
    }
    /// L'archive d'un jeu se télécharge sur le disque où il sera installé.
    pub fn downloads_dir(&self) -> PathBuf {
        self.library.clone().unwrap_or_else(|| self.root.join("downloads"))
    }
    fn logs_dir(&self) -> PathBuf {
        self.root.join("logs")
    }
    /// Sortie du jeu pendant sa dernière partie (remplacée à chaque lancement).
    pub fn game_log_file(&self, slug: &str) -> PathBuf {
        self.logs_dir().join(format!("{slug}.log"))
    }
    fn settings_file(&self) -> PathBuf {
        self.root.join("settings.json")
    }
    /// Dernière session de jeu obtenue (jeton et clé de session).
    pub fn game_session_file(&self) -> PathBuf {
        self.root.join("game-session.json")
    }
    /// Compte gardé pour le mode hors ligne (profil, jeux connus, empreinte du mot de passe).
    pub fn saved_account_file(&self) -> PathBuf {
        self.root.join("compte.json")
    }
    fn session_file(&self) -> PathBuf {
        self.root.join("session.json")
    }
    fn installed_file(&self) -> PathBuf {
        self.root.join("installed.json")
    }
}

fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save<T: Serialize>(path: &Path, value: &T) {
    if let Ok(bytes) = serde_json::to_vec_pretty(value) {
        // Écriture atomique : fichier temporaire puis renommage.
        let tmp = path.with_extension("tmp");
        if fs::write(&tmp, bytes).is_ok() {
            let _ = fs::rename(&tmp, path);
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub server_url: String,
    #[serde(default)]
    pub server_configuration_version: u8,
    /// Installe les nouvelles versions des jeux dès qu'elles sont détectées.
    pub auto_update_games: bool,
    /// Réduit la fenêtre d'Epicube Hub quand un jeu démarre.
    pub minimize_on_launch: bool,
    /// Dernière version vers laquelle une mise à jour automatique a été tentée : évite de
    /// recommencer en boucle si elle n'a pas abouti.
    pub last_auto_update: Option<String>,
    /// « Se souvenir de moi » : la session et le compte restent sur cet ordinateur.
    pub remember_me: bool,
    /// Nom saisi à la dernière connexion, prérempli sur l'écran de connexion.
    pub last_login: String,
    /// Jeux en alpha dont l'avertissement au lancement ne doit plus s'afficher.
    pub alpha_notice_hidden: Vec<String>,
    /// Dossier de jeux du disque proposé d'office à l'installation. `None` : celui de l'application.
    pub default_library: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            server_url: std::env::var("EPICUBE_HUB_SERVER").unwrap_or(DEFAULT_SERVER.into()),
            server_configuration_version: 1,
            auto_update_games: false,
            minimize_on_launch: false,
            last_auto_update: None,
            remember_me: true,
            last_login: String::new(),
            alpha_notice_hidden: Vec::new(),
            default_library: None,
        }
    }
}

impl Settings {
    pub fn load(paths: &Paths) -> Self {
        let mut settings: Self = load(&paths.settings_file());
        if settings.server_configuration_version == 0 {
            let development = std::env::var_os("EPICUBE_HUB_SERVER").is_some()
                || std::env::var_os("EPICUBE_HUB_DATA_DIR").is_some();
            if let Some(server) = crate::server_defaults::legacy_server_upgrade(&settings.server_url, development) {
                settings.server_url = server.into();
            }
            settings.server_configuration_version = 1;
            settings.save(paths);
        }
        let normalized=crate::server_defaults::normalize_server_url(&settings.server_url);
        if normalized != settings.server_url { settings.server_url=normalized; settings.save(paths); }
        settings
    }
    pub fn save(&self, paths: &Paths) {
        save(&paths.settings_file(), self);
    }
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Session {
    pub token: Option<String>,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_at: Option<i64>,
}

impl Session {
    pub fn load(paths: &Paths) -> Self {
        load(&paths.session_file())
    }
    pub fn save(&self, paths: &Paths) {
        let file = paths.session_file();
        use std::io::Write;
        let tmp=file.with_extension(format!("{}.tmp",uuid::Uuid::new_v4()));
        let mut options=fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)] { use std::os::unix::fs::OpenOptionsExt; options.mode(0o600); }
        if let (Ok(mut output),Ok(bytes))=(options.open(&tmp),serde_json::to_vec(self)) {
            if output.write_all(&bytes).and_then(|_| output.sync_all()).is_ok() {
                let _=fs::rename(&tmp,&file);
            }
        }
        let _=fs::remove_file(&tmp);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&file, fs::Permissions::from_mode(0o600));
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct InstalledGame {
    pub version: String,
    pub executable: String,
    /// Fichiers et dossiers conservés lors des mises à jour (sauvegardes, réglages).
    #[serde(default)]
    pub preserve: Vec<String>,
    /// Dossier de jeux où il est installé. `None` : celui de l'application.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library: Option<PathBuf>,
}

impl InstalledGame {
    /// Vrai si le jeu est sur un disque qui n'est pas branché.
    pub fn unplugged(&self) -> bool {
        self.library.as_ref().is_some_and(|l| !l.is_dir())
    }
}

#[derive(Serialize, Deserialize, Default)]
pub struct Installed {
    pub games: BTreeMap<String, InstalledGame>,
    /// Dossier de jeux choisi pour une première installation commencée : elle y reprendra.
    #[serde(default)]
    pub started: BTreeMap<String, PathBuf>,
}

impl Installed {
    pub fn load(paths: &Paths) -> Self {
        let mut installed: Self = load(&paths.installed_file());
        // Oublie les jeux dont le dossier a été supprimé à la main, pas ceux d'un disque débranché.
        installed.games.retain(|slug, game| {
            game.unplugged() || paths.in_library(game.library.clone()).game_dir(slug).is_dir()
        });
        installed
    }
    /// Dossier de jeux où ce jeu est installé, ou en train de l'être.
    pub fn library(&self, slug: &str) -> Option<PathBuf> {
        match self.games.get(slug) {
            Some(game) => game.library.clone(),
            None => self.started.get(slug).cloned(),
        }
    }
    pub fn save(&self, paths: &Paths) {
        save(&paths.installed_file(), self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_on_an_unplugged_disk_is_not_forgotten() {
        let root = std::env::temp_dir().join(format!("epicube-hub-test-{}", uuid::Uuid::new_v4()));
        let paths = Paths::at(root.join("app"));
        let disk = root.join("disque/JeuxEpicube");
        let game = |library: Option<PathBuf>| InstalledGame { version: "1".into(), executable: "jeu".into(), preserve: vec![], library };
        let mut installed = Installed::default();
        installed.games.insert("dehors".into(), game(Some(disk.clone())));
        installed.games.insert("efface".into(), game(None));
        installed.save(&paths);

        // Disque débranché : son jeu reste connu ; celui qu'on a effacé à la main est oublié.
        let loaded = Installed::load(&paths);
        assert_eq!(loaded.games.keys().collect::<Vec<_>>(), ["dehors"]);
        assert!(loaded.games["dehors"].unplugged());
        assert_eq!(loaded.library("dehors"), Some(disk.clone()));

        // Rebranché : il est là, et il disparaît si son dossier a été supprimé.
        fs::create_dir_all(disk.join("dehors")).unwrap();
        assert!(!Installed::load(&paths).games["dehors"].unplugged());
        fs::remove_dir(disk.join("dehors")).unwrap();
        assert!(Installed::load(&paths).games.is_empty());
        let _ = fs::remove_dir_all(root);
    }

    /// La liste écrite par une version plus ancienne de l'application se lit toujours.
    #[test]
    fn an_older_list_of_games_still_loads() {
        let old = r#"{"games":{"jeu":{"version":"1.0.0","executable":"jeu"}}}"#;
        let installed: Installed = serde_json::from_str(old).unwrap();
        assert_eq!(installed.library("jeu"), None);
    }
}
