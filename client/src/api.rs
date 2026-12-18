//! Client HTTP du serveur.

use epicube_hub_shared::{
    current_arch, current_platform, ApiError, AuthResponse, ChangePasswordRequest, GameInfo, GameTokenRequest, GameTokenResponse, HubRelease,
    LoginRequest, RegisterRequest, ServiceKeyResponse, User,
};
use reqwest::{Response, StatusCode};
use serde::de::DeserializeOwned;
use std::sync::{Arc, Mutex};
use crate::config::{Paths, Session};

#[derive(Debug, Clone)]
pub struct ApiFail {
    /// Vrai quand la session n'est plus valide (il faut se reconnecter).
    pub unauthorized: bool,
    /// Vrai quand le serveur est injoignable (pas de réseau, serveur arrêté) : on peut
    /// continuer hors ligne.
    pub offline: bool,
    pub message: String,
}

impl ApiFail {
    pub fn msg(message: impl Into<String>) -> Self {
        Self {
            unauthorized: false,
            offline: false,
            message: message.into(),
        }
    }
}

impl From<reqwest::Error> for ApiFail {
    fn from(e: reqwest::Error) -> Self {
        if e.is_connect() || e.is_timeout() || e.is_request() {
            Self { offline: true, ..Self::msg("Impossible de joindre le serveur.") }
        } else {
            Self::msg(format!("Erreur réseau : {e}"))
        }
    }
}

pub type ApiResult<T> = Result<T, ApiFail>;

#[derive(Clone)]
pub struct Api {
    http: reqwest::Client,
    base: String,
    session: Arc<Mutex<Session>>,
    refresh_lock: Arc<tokio::sync::Mutex<()>>,
    paths: Option<Paths>,
}

impl Api {
    pub fn new(base: &str, token: Option<String>) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .user_agent(concat!("epicube-hub/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("client HTTP");
        Self {
            http,
            base: crate::server_defaults::normalize_server_url(base),
            session: Arc::new(Mutex::new(Session { token, ..Default::default() })),
            refresh_lock: Arc::new(tokio::sync::Mutex::new(())),
            paths: None,
        }
    }

    pub fn restore(base: &str, session: Session, paths: &Paths) -> Self {
        let mut api=Self::new(base,None);
        api.session=Arc::new(Mutex::new(session));
        api.paths=Some(paths.clone());
        api
    }
    pub fn server_url(&self) -> &str {
        &self.base
    }

    /// Clé publique du service choisi, jamais une clé privée ni un jeton de compte.
    pub async fn service_key(&self) -> ApiResult<ServiceKeyResponse> {
        Self::json(self.http.get(format!("{}/api/auth/service-key", self.base))
            .timeout(std::time::Duration::from_secs(10)).send().await?).await
    }
    /// Session obtenue à la connexion. Avec `paths`, elle est gardée sur cet ordinateur
    /// (« Se souvenir de moi ») ; sans, elle ne vit que le temps de l'ouverture du Hub.
    pub fn with_auth(mut self, auth: &AuthResponse, paths: Option<&Paths>) -> Self {
        self.paths=paths.cloned();
        self.save_session(auth);
        self
    }
    /// Vrai si une session (jeton de compte) est ouverte.
    pub fn has_session(&self) -> bool {
        self.session.lock().expect("session").token.is_some()
    }
    fn save_session(&self, auth: &AuthResponse) {
        let value=Session { token:Some(auth.token.clone()),refresh_token:auth.refresh_token.clone(),expires_at:auth.expires_at };
        if let Some(paths)=&self.paths { value.save(paths); }
        *self.session.lock().expect("session")=value;
    }
    async fn ensure_fresh(&self)->ApiResult<()> {
        self.refresh(false).await
    }
    /// Renouvelle le jeton s'il expire bientôt, ou tout de suite avec `force`.
    async fn refresh(&self, force: bool)->ApiResult<()> {
        let _lock=self.refresh_lock.lock().await;
        let session=self.session.lock().expect("session").clone();
        if !force && session.expires_at.is_none_or(|exp| exp>chrono::Utc::now().timestamp()+60) {return Ok(());}
        let Some(refresh)=session.refresh_token else {return Ok(());};
        let response=self.http.post(format!("{}/api/auth/refresh",self.base))
            .json(&serde_json::json!({"refresh_token":refresh})).send().await?;
        let result:ApiResult<AuthResponse>=Self::json(response).await;
        let mut current=self.session.lock().expect("session");
        if current.token != session.token { return Ok(()); }
        let auth=result?;
        let value=Session { token:Some(auth.token),refresh_token:auth.refresh_token,expires_at:auth.expires_at };
        if let Some(paths)=&self.paths { value.save(paths); }
        *current=value;
        Ok(())
    }
    pub fn disconnect(&self) -> Self {
        let snapshot=std::mem::take(&mut *self.session.lock().expect("session"));
        let mut detached=Self::new(&self.base,None);
        detached.session=Arc::new(Mutex::new(snapshot));
        detached
    }
    pub async fn logout(&self)->ApiResult<()> {
        self.ensure_fresh().await?;
        Self::ok(self.authed(self.http.post(format!("{}/api/auth/logout",self.base))).send().await?).await?;
        Ok(())
    }

    fn get(&self, path: &str) -> reqwest::RequestBuilder {
        let req = self.http.get(format!("{}{path}", self.base));
        match &self.session.lock().expect("session").token {
            Some(t) => req.bearer_auth(t),
            None => req,
        }
    }

    /// Transforme une réponse en erreur lisible si le statut n'est pas un succès.
    async fn ok(res: Response) -> ApiResult<Response> {
        let status = res.status();
        if status.is_success() {
            return Ok(res);
        }
        let body = res.text().await.unwrap_or_default();
        let message = serde_json::from_str::<ApiError>(&body)
            .map(|e| e.error)
            .unwrap_or_else(|_| format!("Le serveur a répondu {status}."));
        Err(ApiFail {
            unauthorized: status == StatusCode::UNAUTHORIZED,
            // Le frontal répond 502/503/504 quand le serveur du Hub est arrêté.
            offline: matches!(status.as_u16(), 502..=504),
            message,
        })
    }

    async fn json<T: DeserializeOwned>(res: Response) -> ApiResult<T> {
        Ok(Self::ok(res).await?.json().await?)
    }

    pub async fn register(&self, req: &RegisterRequest) -> ApiResult<AuthResponse> {
        let url = format!("{}/api/auth/register", self.base);
        Self::json(self.http.post(url).json(req).send().await?).await
    }

    pub async fn login(&self, req: &LoginRequest) -> ApiResult<AuthResponse> {
        let url = format!("{}/api/auth/login", self.base);
        Self::json(self.http.post(url).json(req).send().await?).await
    }

    pub async fn me(&self) -> ApiResult<User> {
        self.ensure_fresh().await?;
        match Self::json(self.get("/api/auth/me").send().await?).await {
            // Jeton refusé (session gardée depuis longtemps) : on le renouvelle une fois
            // avant de demander au joueur de se reconnecter.
            Err(e) if e.unauthorized && self.has_refresh_token() => {
                self.refresh(true).await?;
                Self::json(self.get("/api/auth/me").send().await?).await
            }
            result => result,
        }
    }
    fn has_refresh_token(&self) -> bool {
        self.session.lock().expect("session").refresh_token.is_some()
    }

    fn authed(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.session.lock().expect("session").token {
            Some(t) => req.bearer_auth(t),
            None => req,
        }
    }

    pub async fn change_password(&self, current: String, new: String) -> ApiResult<()> {
        self.ensure_fresh().await?;
        let _mutation=self.refresh_lock.lock().await;
        let expected=self.session.lock().expect("session").token.clone();
        let url = format!("{}/api/auth/password", self.base);
        let body = ChangePasswordRequest {
            current_password: current,
            new_password: new,
        };
        let auth: AuthResponse = Self::json(self.authed(self.http.post(url)).json(&body).send().await?).await?;
        let mut current=self.session.lock().expect("session");
        if current.token==expected {
            let value=Session { token:Some(auth.token),refresh_token:auth.refresh_token,expires_at:auth.expires_at };
            if let Some(paths)=&self.paths { value.save(paths); }
            *current=value;
        }
        Ok(())
    }

    /// Demande un jeton de jeu pour le compte connecté.
    pub async fn game_token(&self, session_key: &str) -> ApiResult<GameTokenResponse> {
        self.ensure_fresh().await?;
        let url = format!("{}/api/auth/game-token", self.base);
        let body = GameTokenRequest {
            session_key: session_key.to_string(),
        };
        Self::json(self.authed(self.http.post(url)).json(&body).send().await?).await
    }

    /// Envoie un rapport de plantage ou de problème pour le compte connecté.
    pub async fn send_report(&self, report: &epicube_hub_shared::ReportRequest) -> ApiResult<()> {
        self.ensure_fresh().await?;
        let url = format!("{}/api/reports", self.base);
        let res = self.authed(self.http.post(url)).json(report)
            .timeout(std::time::Duration::from_secs(30)).send().await?;
        // Un serveur plus ancien ne connaît pas encore cette adresse.
        if res.status() == StatusCode::NOT_FOUND || res.status() == StatusCode::METHOD_NOT_ALLOWED {
            return Err(ApiFail::msg("Ce serveur n'accepte pas encore les rapports."));
        }
        Self::ok(res).await?;
        Ok(())
    }

    /// Signale ce qui vient d'arriver à un jeu : « install », « update », « uninstall » ou « launch ».
    pub async fn track(&self, event: &str, game: &str, version: &str) -> ApiResult<()> {
        if !self.has_session() {
            return Ok(());
        }
        self.ensure_fresh().await?;
        let body = serde_json::json!({
            "event": event, "game": game, "version": version,
            "platform": current_platform(), "arch": current_arch(),
        });
        let res = self.authed(self.http.post(format!("{}/api/telemetry", self.base))).json(&body)
            .timeout(std::time::Duration::from_secs(15)).send().await?;
        // Un serveur plus ancien ne connaît pas cette adresse : sans importance.
        if res.status() != StatusCode::NOT_FOUND {
            Self::ok(res).await?;
        }
        Ok(())
    }

    /// Amis du compte, avec leur présence, et demandes en attente.
    pub async fn friends(&self) -> ApiResult<FriendList> {
        self.ensure_fresh().await?;
        Self::json(self.get("/api/friends").send().await?).await
    }

    /// Demande quelqu'un en ami par son pseudo ; renvoie son pseudo exact.
    pub async fn ask_friend(&self, username: &str) -> ApiResult<String> {
        self.ensure_fresh().await?;
        let req = self.authed(self.http.post(format!("{}/api/friends", self.base))).json(&serde_json::json!({ "username": username }));
        let v: serde_json::Value = Self::json(req.send().await?).await?;
        Ok(v["username"].as_str().unwrap_or(username).to_string())
    }

    pub async fn accept_friend(&self, id: &str) -> ApiResult<()> {
        self.ensure_fresh().await?;
        Self::ok(self.authed(self.http.post(format!("{}/api/friends/{id}/accept", self.base))).send().await?).await?;
        Ok(())
    }

    /// Retire un ami, refuse une demande ou en annule une.
    pub async fn remove_friend(&self, id: &str) -> ApiResult<()> {
        self.ensure_fresh().await?;
        Self::ok(self.authed(self.http.delete(format!("{}/api/friends/{id}", self.base))).send().await?).await?;
        Ok(())
    }

    /// Signe de vie : c'est ce qui nous fait apparaître « en ligne » chez nos amis.
    pub async fn presence(&self, gone: bool) -> ApiResult<()> {
        self.ensure_fresh().await?;
        let req = self.authed(self.http.post(format!("{}/api/friends/presence", self.base))).json(&serde_json::json!({ "place": "hub", "gone": gone }));
        Self::ok(req.send().await?).await?;
        Ok(())
    }

    /// La conversation avec un ami, ou seulement ce qui est arrivé depuis le message `after`.
    pub async fn messages(&self, id: &str, after: i64) -> ApiResult<Vec<ChatMessage>> {
        self.ensure_fresh().await?;
        Self::json(self.get(&format!("/api/friends/{id}/messages")).query(&[("after", after)]).send().await?).await
    }

    pub async fn send_message(&self, id: &str, body: &str) -> ApiResult<()> {
        self.ensure_fresh().await?;
        let req = self.authed(self.http.post(format!("{}/api/friends/{id}/messages", self.base))).json(&serde_json::json!({ "body": body }));
        Self::ok(req.send().await?).await?;
        Ok(())
    }

    pub async fn add_to_library(&self, slug: &str) -> ApiResult<()> {
        self.ensure_fresh().await?;
        let url = format!("{}/api/library/{slug}", self.base);
        Self::ok(self.authed(self.http.post(url)).send().await?).await?;
        Ok(())
    }

    pub async fn remove_from_library(&self, slug: &str) -> ApiResult<()> {
        self.ensure_fresh().await?;
        let url = format!("{}/api/library/{slug}", self.base);
        Self::ok(self.authed(self.http.delete(url)).send().await?).await?;
        Ok(())
    }

    pub async fn games(&self) -> ApiResult<Vec<GameInfo>> {
        self.ensure_fresh().await?;
        let req = self
            .get("/api/games")
            .query(&[("platform", current_platform()), ("arch", current_arch())]);
        Self::json(req.send().await?).await
    }

    pub async fn download_game(&self, slug: &str, version: &str) -> ApiResult<Response> {
        self.ensure_fresh().await?;
        let req = self
            .get(&format!("/api/games/{slug}/download"))
            .query(&[
                ("platform", current_platform()),
                ("arch", current_arch()),
                ("version", version),
            ]);
        Self::ok(req.send().await?).await
    }

    /// Télécharge une archive hébergée ailleurs (GitHub). Le jeton de session
    /// n'est volontairement pas envoyé à ce serveur tiers.
    pub async fn download_external(&self, url: &str) -> ApiResult<Response> {
        Self::ok(self.http.get(url).send().await?).await
    }

    /// Dernière version d'Epicube Hub publiée sur GitHub pour ce système.
    /// `Ok(None)` : la dernière release n'a pas d'exécutable pour ce système.
    pub async fn hub_latest_github(&self) -> ApiResult<Option<HubRelease>> {
        #[derive(serde::Deserialize)]
        struct Asset {
            name: String,
            size: i64,
            browser_download_url: String,
            #[serde(default)]
            digest: Option<String>,
        }
        #[derive(serde::Deserialize)]
        struct Release {
            tag_name: String,
            #[serde(default)]
            body: Option<String>,
            #[serde(default)]
            published_at: Option<chrono::DateTime<chrono::Utc>>,
            #[serde(default)]
            assets: Vec<Asset>,
        }
        // Exécutable seul de la release pour ce système.
        let wanted = match current_platform() {
            "windows" => "epicube-hub-windows-x86_64.exe",
            "macos" => "epicube-hub-macos-universal",
            _ => "epicube-hub-linux-x86_64",
        };
        let url = format!(
            "https://api.github.com/repos/{}/releases/latest",
            crate::GITHUB_REPO
        );
        let res = self
            .http
            .get(url)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await?;
        let release: Release = Self::json(res).await?;
        let Some(asset) = release.assets.into_iter().find(|a| a.name == wanted) else {
            return Ok(None);
        };
        // Sans empreinte fournie par GitHub, on ne peut pas vérifier le téléchargement.
        let Some(sha256) = asset
            .digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"))
            .map(str::to_lowercase)
        else {
            return Err(ApiFail::msg("Empreinte de la mise à jour indisponible."));
        };
        let notes = release
            .body
            .as_deref()
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#'))
            .unwrap_or_default()
            .chars()
            .take(160)
            .collect();
        Ok(Some(HubRelease {
            version: release.tag_name.trim().trim_start_matches(['v', 'V']).to_string(),
            size_bytes: asset.size,
            sha256,
            notes,
            published_at: release.published_at.unwrap_or_else(chrono::Utc::now),
            download_url: Some(asset.browser_download_url),
        }))
    }

    pub async fn hub_latest(&self) -> ApiResult<Option<HubRelease>> {
        let req = self
            .get("/api/hub/latest")
            .query(&[("platform", current_platform())]);
        Self::json(req.send().await?).await
    }

    pub async fn download_hub(&self) -> ApiResult<Response> {
        let req = self
            .get("/api/hub/download")
            .query(&[("platform", current_platform())]);
        Self::ok(req.send().await?).await
    }
}

/// Un ami, tel que le serveur le décrit.
#[derive(Clone, serde::Deserialize)]
pub struct Friend {
    pub id: String,
    pub username: String,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub status: String,
    /// Messages de lui que l'on n'a pas encore lus.
    #[serde(default)]
    pub unread: i64,
}

#[derive(Clone, Default, serde::Deserialize)]
pub struct FriendList {
    #[serde(default)]
    pub friends: Vec<Friend>,
    #[serde(default)]
    pub received: Vec<Friend>,
    #[serde(default)]
    pub sent: Vec<Friend>,
}

#[derive(Clone, serde::Deserialize)]
pub struct ChatMessage {
    pub id: i64,
    pub mine: bool,
    pub body: String,
}
