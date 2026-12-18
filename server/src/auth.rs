//! Comptes et sessions gérés par Supabase Auth ; seuls les profils Hub sont stockés ici.
use axum::{
    extract::{FromRequestParts, State},
    http::{header::AUTHORIZATION, request::Parts, HeaderMap},
    Json,
};
use epicube_hub_shared::{AuthResponse, ChangeEmailRequest, ChangePasswordRequest, LoginRequest, RegisterRequest, User};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;
use crate::{error::{AppError, AppResult}, AppState};

#[derive(Clone)]
pub struct SupabaseAuth {
    url: reqwest::Url,
    key: String,
    callback: String,
    http: reqwest::Client,
}

#[derive(Deserialize)]
struct Identity {
    id: Uuid,
    email: Option<String>,
    #[serde(default)]
    user_metadata: Value,
}

impl SupabaseAuth {
    pub fn new(url: &str, key: String, site: &str) -> anyhow::Result<Self> {
        let url = reqwest::Url::parse(&format!("{}/", url.trim_end_matches('/')))?;
        anyhow::ensure!(matches!(url.scheme(), "http" | "https") && url.host_str().is_some(), "URL Supabase invalide");
        anyhow::ensure!(!key.is_empty(), "clé publique Supabase manquante");
        let callback = reqwest::Url::parse(site)?.join("/connexion")?.to_string();
        Ok(Self { url, key, callback, http: reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none()).build()? })
    }

    async fn call(&self, method: reqwest::Method, path: &str, token: Option<&str>, body: Option<Value>, redirect: bool) -> AppResult<Value> {
        let mut url = self.url.join(path).map_err(anyhow::Error::from)?;
        if redirect { url.query_pairs_mut().append_pair("redirect_to", &self.callback); }
        let mut request = self.http.request(method, url).header("apikey", &self.key);
        if let Some(token) = token { request = request.bearer_auth(token); }
        if let Some(body) = body { request = request.json(&body); }
        let response = request.send().await.map_err(|_| AppError::Unavailable("Le service de comptes est temporairement indisponible.".into()))?;
        let status = response.status();
        let bytes = response.bytes().await.map_err(|_| AppError::Unavailable("Le service de comptes ne répond pas.".into()))?;
        let value: Value = if bytes.is_empty() { json!({}) } else { serde_json::from_slice(&bytes).map_err(anyhow::Error::from)? };
        if status.is_success() { return Ok(value); }
        let code = value.get("error_code").and_then(Value::as_str).unwrap_or("");
        if status.as_u16() == 429 || code.contains("rate_limit") {
            return Err(AppError::RateLimited("Trop de tentatives. Réessayez dans quelques instants.".into()));
        }
        if code == "email_not_confirmed" {
            return Err(AppError::Unauthorized("Confirmez votre adresse e-mail avant de vous connecter.".into()));
        }
        if status.is_server_error() {
            return Err(AppError::Unavailable("Le service de comptes ou l’envoi des e-mails est temporairement indisponible.".into()));
        }
        if code == "user_already_exists" || code == "email_exists" {
            return Err(AppError::Conflict("Cette adresse e-mail est déjà utilisée.".into()));
        }
        if code == "weak_password" || code == "same_password" {
            return Err(AppError::bad("Choisissez un autre mot de passe, d’au moins 8 caractères."));
        }
        Err(AppError::Unauthorized("Identifiants incorrects, lien expiré ou session invalide.".into()))
    }

    async fn identity(&self, token: &str) -> AppResult<Identity> {
        let value = self.call(reqwest::Method::GET, "user", Some(token), None, false).await?;
        Ok(serde_json::from_value(value).map_err(anyhow::Error::from)?)
    }
    async fn password(&self, email: &str, password: &str) -> AppResult<Value> {
        self.call(reqwest::Method::POST, "token?grant_type=password", None, Some(json!({"email":email,"password":password})), false).await
    }
}

fn valid_username(name: &str) -> bool {
    (3..=crate::game_tokens::NAME_MAX).contains(&name.len()) && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}
fn valid_email(email: &str) -> bool {
    email.len() <= 254 && !email.contains(char::is_whitespace) && email.split_once('@').is_some_and(|(l,d)| !l.is_empty() && d.contains('.') && !d.contains('@'))
}
fn valid_password(password: &str) -> AppResult<()> {
    if !(8..=256).contains(&password.len()) { return Err(AppError::bad("Le mot de passe doit faire de 8 à 256 caractères.")); }
    Ok(())
}
fn bearer(headers: &HeaderMap) -> AppResult<&str> {
    headers.get(AUTHORIZATION).and_then(|h| h.to_str().ok()).and_then(|s| s.strip_prefix("Bearer "))
        .filter(|s| !s.is_empty() && s.len() <= 16384)
        .ok_or_else(|| AppError::Unauthorized("Session invalide ou expirée.".into()))
}

async fn profile(state: &AppState, identity: Identity, preferred: Option<&str>) -> AppResult<User> {
    let email = identity.email.ok_or_else(|| AppError::Unauthorized("Une adresse e-mail est nécessaire.".into()))?;
    let existing: Option<(String,)> = sqlx::query_as("SELECT username FROM users WHERE id=$1").bind(identity.id).fetch_optional(&state.db).await?;
    let username = existing.map(|r| r.0).or_else(|| preferred.filter(|n| valid_username(n)).map(str::to_owned))
        .or_else(|| identity.user_metadata.get("username").and_then(Value::as_str).filter(|n| valid_username(n)).map(str::to_owned))
        .unwrap_or_else(|| format!("player_{}", &identity.id.simple().to_string()[..8]));
    let (suspended, reason): (bool, String) = sqlx::query_as("INSERT INTO users(id,username,email) VALUES($1,$2,$3) ON CONFLICT(id) DO UPDATE SET email=EXCLUDED.email RETURNING suspended_at IS NOT NULL, suspended_reason")
        .bind(identity.id).bind(&username).bind(&email).fetch_one(&state.db).await.map_err(conflict)?;
    // Un compte suspendu depuis le panneau d'administration ne peut plus rien faire.
    if suspended {
        let why = if reason.is_empty() { String::new() } else { format!(" ({reason})") };
        return Err(AppError::Forbidden(format!("Ce compte est suspendu{why}.")));
    }
    Ok(User { id: identity.id, username, email })
}
fn conflict(e: sqlx::Error) -> AppError {
    if e.as_database_error().is_some_and(|e| e.is_unique_violation()) { AppError::Conflict("Ce pseudo ou cet e-mail est déjà utilisé.".into()) } else { e.into() }
}
async fn session(state: &AppState, value: Value) -> AppResult<AuthResponse> {
    let token = value.get("access_token").and_then(Value::as_str).ok_or_else(|| AppError::Unauthorized("Session Supabase manquante.".into()))?.to_owned();
    let identity: Identity = serde_json::from_value(value.get("user").cloned().unwrap_or(Value::Null)).map_err(anyhow::Error::from)?;
    let user = profile(state, identity, None).await?;
    touch(state, user.id).await;
    Ok(AuthResponse { token, user, refresh_token: value.get("refresh_token").and_then(Value::as_str).map(str::to_owned),
        expires_at: value.get("expires_at").and_then(Value::as_i64).or_else(|| value.get("expires_in").and_then(Value::as_i64).map(|s| chrono::Utc::now().timestamp()+s)), verification_required: false })
}

pub async fn register(State(state): State<AppState>, Json(req): Json<RegisterRequest>) -> AppResult<Json<AuthResponse>> {
    let username = req.username.trim(); let email = req.email.trim().to_lowercase();
    if !valid_username(username) { return Err(AppError::bad("Le pseudo doit faire 3 à 16 caractères : lettres, chiffres, _ et -.")); }
    if !valid_email(&email) { return Err(AppError::bad("Adresse e-mail invalide.")); }
    valid_password(&req.password)?;
    let taken: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE lower(username)=lower($1) OR lower(email)=$2)").bind(username).bind(&email).fetch_one(&state.db).await?;
    if taken { return Err(AppError::Conflict("Ce pseudo ou cet e-mail est déjà utilisé.".into())); }
    let value = state.auth.call(reqwest::Method::POST, "signup", None, Some(json!({"email":email,"password":req.password,"data":{"username":username}})), true).await?;
    if value.get("access_token").and_then(Value::as_str).is_some() { return Ok(Json(session(&state,value).await?)); }
    let identity: Identity = serde_json::from_value(value).map_err(anyhow::Error::from)?;
    let user = profile(&state,identity,Some(username)).await?;
    Ok(Json(AuthResponse { token: String::new(), user, refresh_token: None, expires_at: None, verification_required: true }))
}

pub async fn login(State(state): State<AppState>, Json(req): Json<LoginRequest>) -> AppResult<Json<AuthResponse>> {
    let login = req.login.trim().to_lowercase();
    let email = if valid_email(&login) { login } else {
        sqlx::query_scalar::<_,String>("SELECT email FROM users WHERE lower(username)=$1").bind(&login).fetch_optional(&state.db).await?
            .ok_or_else(|| AppError::Unauthorized("Identifiants incorrects.".into()))?
    };
    if req.password.len()>256 { return Err(AppError::Unauthorized("Identifiants incorrects.".into())); }
    Ok(Json(session(&state,state.auth.password(&email,&req.password).await?).await?))
}

#[derive(Deserialize)]
pub struct RefreshRequest { refresh_token: String }
pub async fn refresh(State(state): State<AppState>, Json(req): Json<RefreshRequest>) -> AppResult<Json<AuthResponse>> {
    if req.refresh_token.is_empty() || req.refresh_token.len()>8192 { return Err(AppError::Unauthorized("Session expirée.".into())); }
    let value = state.auth.call(reqwest::Method::POST,"token?grant_type=refresh_token",None,Some(json!({"refresh_token":req.refresh_token})),false).await?;
    Ok(Json(session(&state,value).await?))
}
pub async fn me(State(state): State<AppState>, AuthUser(id): AuthUser) -> AppResult<Json<User>> {
    let row: (String,String) = sqlx::query_as("SELECT username,email FROM users WHERE id=$1").bind(id).fetch_one(&state.db).await?;
    Ok(Json(User { id,username:row.0,email:row.1 }))
}
pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Json<Value>> {
    state.auth.call(reqwest::Method::POST,"logout?scope=local",Some(bearer(&headers)?),None,false).await?;
    Ok(Json(json!({"ok":true})))
}
async fn reauthenticate(state: &AppState, id: Uuid, password: &str) -> AppResult<Value> {
    let email: String = sqlx::query_scalar("SELECT email FROM users WHERE id=$1").bind(id).fetch_one(&state.db).await?;
    let value = state.auth.password(&email,password).await?;
    let auth_id = value.pointer("/user/id").and_then(Value::as_str).and_then(|s| Uuid::parse_str(s).ok());
    if auth_id!=Some(id) { return Err(AppError::Unauthorized("Le mot de passe actuel est incorrect.".into())); }
    Ok(value)
}
pub async fn change_password(State(state): State<AppState>, AuthUser(id): AuthUser, Json(req): Json<ChangePasswordRequest>) -> AppResult<Json<AuthResponse>> {
    valid_password(&req.new_password)?;
    let value = reauthenticate(&state,id,&req.current_password).await?;
    let token=value.get("access_token").and_then(Value::as_str).ok_or_else(|| AppError::Unauthorized("Session invalide.".into()))?;
    state.auth.call(reqwest::Method::PUT,"user",Some(token),Some(json!({"password":req.new_password})),false).await?;
    Ok(Json(session(&state,value).await?))
}
pub async fn change_email(State(state): State<AppState>, AuthUser(id): AuthUser, Json(req): Json<ChangeEmailRequest>) -> AppResult<Json<Value>> {
    let email=req.email.trim().to_lowercase(); if !valid_email(&email) { return Err(AppError::bad("Adresse e-mail invalide.")); }
    let verified=reauthenticate(&state,id,&req.current_password).await?;
    let token=verified.get("access_token").and_then(Value::as_str).ok_or_else(|| AppError::Unauthorized("Session invalide.".into()))?;
    let value=state.auth.call(reqwest::Method::PUT,"user",Some(token),Some(json!({"email":email})),true).await?;
    let identity: Identity=serde_json::from_value(value).map_err(anyhow::Error::from)?;
    let user=profile(&state,identity,None).await?;
    let _=state.auth.call(reqwest::Method::POST,"logout?scope=local",Some(token),None,false).await;
    let mut value=serde_json::to_value(&user).map_err(anyhow::Error::from)?;value["email_change_pending"]=json!(user.email!=email);
    Ok(Json(value))
}
#[derive(Deserialize)]
pub struct EmailRequest { email: String }
pub async fn recover(State(state): State<AppState>, Json(req): Json<EmailRequest>) -> AppResult<Json<Value>> {
    let email=req.email.trim().to_lowercase(); if !valid_email(&email) { return Err(AppError::bad("Adresse e-mail invalide.")); }
    state.auth.call(reqwest::Method::POST,"recover",None,Some(json!({"email":email})),true).await?;
    Ok(Json(json!({"ok":true})))
}
pub async fn resend(State(state): State<AppState>, Json(req): Json<EmailRequest>) -> AppResult<Json<Value>> {
    let email=req.email.trim().to_lowercase(); if !valid_email(&email) { return Err(AppError::bad("Adresse e-mail invalide.")); }
    state.auth.call(reqwest::Method::POST,"resend",None,Some(json!({"type":"signup","email":email})),true).await?;
    Ok(Json(json!({"ok":true})))
}
#[derive(Deserialize)]
pub struct ResetRequest { password: String }
pub async fn reset_password(State(state): State<AppState>, AuthUser(_): AuthUser, headers: HeaderMap, Json(req): Json<ResetRequest>) -> AppResult<Json<Value>> {
    valid_password(&req.password)?;
    state.auth.call(reqwest::Method::PUT,"user",Some(bearer(&headers)?),Some(json!({"password":req.password})),false).await?;
    Ok(Json(json!({"ok":true})))
}

/// Le compte est actif aujourd'hui : il compte parmi les joueurs actifs du jour.
pub async fn touch(state: &AppState, id: Uuid) {
    let r = sqlx::query("WITH seen AS (UPDATE users SET last_seen_at = now() WHERE id = $1) \
                         INSERT INTO user_activity (user_id, day) VALUES ($1, (now() AT TIME ZONE $2)::date) ON CONFLICT DO NOTHING")
        .bind(id).bind(crate::panel::TZ).execute(&state.db).await;
    if let Err(e) = r { tracing::warn!("activité non notée : {e}"); }
}

/// Le compte d'une session Supabase, vérifiée auprès de Supabase.
pub async fn verified_user(state: &AppState, token: &str) -> AppResult<Uuid> {
    let identity = state.auth.identity(token).await?;
    Ok(profile(state, identity, None).await?.id)
}

/// Adresse de contrôle de santé du service de comptes.
impl SupabaseAuth {
    pub fn health_url(&self) -> String {
        self.url.join("health").map(|u| u.to_string()).unwrap_or_default()
    }
}

/// L'identité est vérifiée auprès de Supabase, jamais par décodage d'un JWT non vérifié.
pub struct AuthUser(pub Uuid);
impl FromRequestParts<AppState> for AuthUser {
    type Rejection=AppError;
    async fn from_request_parts(parts: &mut Parts,state: &AppState)->Result<Self,AppError> {
        let identity=state.auth.identity(bearer(&parts.headers)?).await?;
        let user=profile(state,identity,None).await?;
        Ok(Self(user.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn nickname_boundaries() { assert!(valid_username("Player_123")); assert!(!valid_username("ab")); assert!(!valid_username("a b")); assert!(!valid_username("administrateur_trop_long")); }
    #[test] fn email_boundaries() { assert!(valid_email("player@example.org")); assert!(!valid_email("player@x")); assert!(!valid_email("x@y@z.org")); }
}

/// Les e-mails Supabase pointent vers le même domaine public, sans exposer le service interne.
pub async fn verify_link(State(state): State<AppState>, axum::extract::RawQuery(query): axum::extract::RawQuery) -> AppResult<axum::response::Redirect> {
    let query=query.unwrap_or_default();
    if query.len()>8192 {return Err(AppError::bad("Lien de confirmation invalide."));}
    let mut url=state.auth.url.join("verify").map_err(anyhow::Error::from)?;
    url.set_query(Some(&query));
    let response=state.auth.http.get(url).send().await.map_err(|_| AppError::Unavailable("Le service de confirmation est indisponible.".into()))?;
    if response.status().is_redirection() {
        if let Some(location)=response.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()) {
            let target=reqwest::Url::parse(location).map_err(anyhow::Error::from)?;
            let callback=reqwest::Url::parse(&state.auth.callback).map_err(anyhow::Error::from)?;
            if target.origin()==callback.origin() {return Ok(axum::response::Redirect::to(location));}
        }
    }
    let mut callback=reqwest::Url::parse(&state.auth.callback).map_err(anyhow::Error::from)?;
    callback.set_fragment(Some("error_description=Ce+lien+est+invalide+ou+expir%C3%A9.+Demandez+un+nouvel+e-mail."));
    Ok(axum::response::Redirect::to(callback.as_str()))
}
