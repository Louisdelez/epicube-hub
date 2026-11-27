//! Client HTTP du serveur.

use epicube_hub_shared::{
    current_arch, current_platform, ApiError, AuthResponse, ChangePasswordRequest, GameInfo, GameTokenRequest, GameTokenResponse, HubRelease,
    LoginRequest, RegisterRequest, User,
};
use reqwest::{Response, StatusCode};
use serde::de::DeserializeOwned;

#[derive(Debug, Clone)]
pub struct ApiFail {
    /// Vrai quand la session n'est plus valide (il faut se reconnecter).
    pub unauthorized: bool,
    pub message: String,
}

impl ApiFail {
    pub fn msg(message: impl Into<String>) -> Self {
        Self {
            unauthorized: false,
            message: message.into(),
        }
    }
}

impl From<reqwest::Error> for ApiFail {
    fn from(e: reqwest::Error) -> Self {
        if e.is_connect() || e.is_timeout() {
            Self::msg("Impossible de joindre le serveur.")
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
    token: Option<String>,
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
            base: base.trim().trim_end_matches('/').to_string(),
            token,
        }
    }

    pub fn with_token(mut self, token: String) -> Self {
        self.token = Some(token);
        self
    }

    fn get(&self, path: &str) -> reqwest::RequestBuilder {
        let req = self.http.get(format!("{}{path}", self.base));
        match &self.token {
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
        Self::json(self.get("/api/auth/me").send().await?).await
    }

    fn authed(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.token {
            Some(t) => req.bearer_auth(t),
            None => req,
        }
    }

    pub async fn change_password(&self, current: String, new: String) -> ApiResult<()> {
        let url = format!("{}/api/auth/password", self.base);
        let body = ChangePasswordRequest {
            current_password: current,
            new_password: new,
        };
        Self::ok(self.authed(self.http.post(url)).json(&body).send().await?).await?;
        Ok(())
    }

    /// Demande un jeton de jeu pour le compte connecté.
    pub async fn game_token(&self, session_key: &str) -> ApiResult<GameTokenResponse> {
        let url = format!("{}/api/auth/game-token", self.base);
        let body = GameTokenRequest {
            session_key: session_key.to_string(),
        };
        Self::json(self.authed(self.http.post(url)).json(&body).send().await?).await
    }

    pub async fn add_to_library(&self, slug: &str) -> ApiResult<()> {
        let url = format!("{}/api/library/{slug}", self.base);
        Self::ok(self.authed(self.http.post(url)).send().await?).await?;
        Ok(())
    }

    pub async fn remove_from_library(&self, slug: &str) -> ApiResult<()> {
        let url = format!("{}/api/library/{slug}", self.base);
        Self::ok(self.authed(self.http.delete(url)).send().await?).await?;
        Ok(())
    }

    pub async fn games(&self) -> ApiResult<Vec<GameInfo>> {
        let req = self
            .get("/api/games")
            .query(&[("platform", current_platform()), ("arch", current_arch())]);
        Self::json(req.send().await?).await
    }

    pub async fn download_game(&self, slug: &str, version: &str) -> ApiResult<Response> {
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
