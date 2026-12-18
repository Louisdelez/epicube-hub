//! Amis : on demande quelqu'un en ami par son pseudo, il accepte ou refuse. Deux amis se voient en
//! ligne, s'écrivent, et peuvent rejoindre les parties privées l'un de l'autre.
//!
//! La liste est celle du compte : la même dans Epicube Hub et dans les jeux. Ces routes s'ouvrent
//! donc de deux façons : avec la session du lanceur, ou avec le jeton de jeu qu'il remet au jeu
//! (qui gère ainsi les amis sans jamais voir de mot de passe).

use axum::{
    extract::{FromRequestParts, Path, State},
    http::request::Parts,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    error::{AppError, AppResult},
    game_tokens, AppState,
};

/// Nombre d'amis et de demandes en attente par compte.
const LIMIT: i64 = 500;
/// Longueur d'un message, et nombre de messages qu'un compte peut envoyer par minute.
const MESSAGE_MAX: usize = 500;
const PER_MINUTE: i64 = 40;
/// Sans nouvelles pendant ce délai, on n'est plus « en ligne ».
const PRESENCE: std::time::Duration = std::time::Duration::from_secs(75);

/// Où se trouve chaque compte en ce moment : dans le lanceur, dans un jeu.
#[derive(Default)]
pub struct Presence {
    /// compte -> endroit (« hub », « game ») -> (ce qu'on en dit, dernier signe de vie)
    seen: std::sync::Mutex<std::collections::HashMap<Uuid, std::collections::HashMap<String, (String, std::time::Instant)>>>,
}

impl Presence {
    /// (en ligne, ce qu'il fait). En jeu l'emporte sur « dans le lanceur ».
    fn of(&self, user: Uuid) -> (bool, String) {
        let all = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let Some(places) = all.get(&user) else { return (false, "Hors ligne".into()) };
        let fresh = |place: &str| places.get(place).filter(|(_, at)| at.elapsed() < PRESENCE).map(|(label, _)| label.clone());
        match (fresh("game"), fresh("hub")) {
            (Some(game), _) => (true, if game.is_empty() { "En jeu".into() } else { format!("En jeu : {game}") }),
            (None, Some(_)) => (true, "En ligne".into()),
            (None, None) => (false, "Hors ligne".into()),
        }
    }

    /// (en ligne, dont en jeu), pour le panneau d'administration.
    pub fn counts(&self) -> (usize, usize) {
        let all = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let fresh = |places: &std::collections::HashMap<String, (String, std::time::Instant)>, place: &str| {
            places.get(place).is_some_and(|(_, at)| at.elapsed() < PRESENCE)
        };
        let online = all.values().filter(|p| fresh(p, "hub") || fresh(p, "game")).count();
        let in_game = all.values().filter(|p| fresh(p, "game")).count();
        (online, in_game)
    }

    pub fn online_ids(&self) -> Vec<Uuid> {
        let all = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        all.iter().filter(|(_, p)| p.values().any(|(_, at)| at.elapsed() < PRESENCE)).map(|(id, _)| *id).collect()
    }

    /// Ce que l'on sait d'un compte en ce moment.
    pub fn of_user(&self, user: Uuid) -> Value {
        let (online, status) = self.of(user);
        json!({ "online": online, "status": status })
    }

    /// Chacun de ceux qui sont en ligne : (compte, endroit, ce qu'on en dit, secondes depuis le signe de vie).
    /// Un compte en jeu n'apparaît qu'une fois, en jeu.
    pub fn snapshot(&self) -> Vec<(Uuid, String, String, u64)> {
        let all = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let mut out: Vec<(Uuid, String, String, u64)> = all
            .iter()
            .filter_map(|(id, places)| {
                let pick = |place: &str| places.get(place).filter(|(_, at)| at.elapsed() < PRESENCE).map(|(label, at)| (place.to_string(), label.clone(), at.elapsed().as_secs()));
                pick("game").or_else(|| pick("hub")).map(|(place, label, secs)| (*id, place, label, secs))
            })
            .collect();
        out.sort_by(|a, b| a.1.cmp(&b.1).then(a.2.cmp(&b.2)));
        out
    }

    /// Nombre de comptes en jeu dans ce jeu (d'après le nom que le jeu donne).
    pub fn playing(&self, game_name: &str) -> usize {
        let all = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let name = game_name.to_lowercase();
        all.values()
            .filter(|p| p.get("game").is_some_and(|(label, at)| at.elapsed() < PRESENCE && !label.is_empty() && (label.to_lowercase() == name || name.contains(&label.to_lowercase()) || label.to_lowercase().contains(&name))))
            .count()
    }

    /// Le compte n'est plus en ligne (suspendu).
    pub fn forget(&self, user: Uuid) {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).remove(&user);
    }
}

/// Le compte qui parle, reconnu à son jeton de jeu.
pub struct Player(pub Uuid);

fn token(parts: &Parts) -> Option<&str> {
    parts.headers.get("authorization")?.to_str().ok()?.strip_prefix("Bearer ")
}

impl FromRequestParts<AppState> for Player {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        // Le jeton de jeu se vérifie sur place ; sinon c'est la session du lanceur ou du site.
        if let Some(id) = token(parts).and_then(|t| game_tokens::verify(&state.account_key, t)) {
            return Ok(Player(id));
        }
        crate::auth::AuthUser::from_request_parts(parts, state)
            .await
            .map(|a| Player(a.0))
            .map_err(|_| AppError::Unauthorized("Connectez-vous à votre compte Epicube.".into()))
    }
}

/// Le compte qui parle, s'il s'est présenté.
pub struct MaybePlayer(pub Option<Uuid>);

impl FromRequestParts<AppState> for MaybePlayer {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        Ok(MaybePlayer(token(parts).and_then(|t| game_tokens::verify(&state.account_key, t))))
    }
}

#[derive(Serialize, sqlx::FromRow)]
pub struct Friend {
    pub id: Uuid,
    pub username: String,
}

/// Les amis d'un compte.
pub async fn friends_of(state: &AppState, user: Uuid) -> AppResult<Vec<Friend>> {
    Ok(sqlx::query_as(
        "SELECT u.id, u.username FROM friendships f \
         JOIN users u ON u.id = CASE WHEN f.requester = $1 THEN f.addressee ELSE f.requester END \
         WHERE f.accepted AND (f.requester = $1 OR f.addressee = $1) ORDER BY lower(u.username)",
    )
    .bind(user)
    .fetch_all(&state.db)
    .await?)
}

/// Amis (avec leur présence et le nombre de messages non lus), demandes reçues et envoyées.
pub async fn list(State(state): State<AppState>, Player(me): Player) -> AppResult<Json<Value>> {
    let unread: Vec<(Uuid, i64)> = sqlx::query_as("SELECT sender, count(*) FROM messages WHERE recipient = $1 AND read_at IS NULL GROUP BY sender")
        .bind(me)
        .fetch_all(&state.db)
        .await?;
    let mut friends: Vec<Value> = friends_of(&state, me)
        .await?
        .into_iter()
        .map(|f| {
            let (online, status) = state.presence.of(f.id);
            let n = unread.iter().find(|u| u.0 == f.id).map_or(0, |u| u.1);
            json!({ "id": f.id, "username": f.username, "online": online, "status": status, "unread": n })
        })
        .collect();
    // Ceux qui sont en ligne d'abord.
    friends.sort_by_key(|f| !f["online"].as_bool().unwrap_or(false));
    let received: Vec<Friend> = sqlx::query_as(
        "SELECT u.id, u.username FROM friendships f JOIN users u ON u.id = f.requester \
         WHERE f.addressee = $1 AND NOT f.accepted ORDER BY f.created_at",
    )
    .bind(me)
    .fetch_all(&state.db)
    .await?;
    let sent: Vec<Friend> = sqlx::query_as(
        "SELECT u.id, u.username FROM friendships f JOIN users u ON u.id = f.addressee \
         WHERE f.requester = $1 AND NOT f.accepted ORDER BY f.created_at",
    )
    .bind(me)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!({ "friends": friends, "received": received, "sent": sent })))
}

#[derive(Deserialize)]
pub struct Ask {
    username: String,
}

/// Demande quelqu'un en ami par son pseudo. S'il nous l'avait déjà demandé, c'est accepté.
pub async fn ask(State(state): State<AppState>, Player(me): Player, Json(body): Json<Ask>) -> AppResult<Json<Value>> {
    let name = body.username.trim();
    let other: Option<(Uuid, String)> = sqlx::query_as("SELECT id, username FROM users WHERE lower(username) = lower($1)")
        .bind(name)
        .fetch_optional(&state.db)
        .await?;
    let (other, username) = other.ok_or_else(|| AppError::not_found(format!("Aucun compte ne s'appelle « {name} ».")))?;
    if other == me {
        return Err(AppError::bad("C'est vous."));
    }
    let (count,): (i64,) = sqlx::query_as("SELECT count(*) FROM friendships WHERE requester = $1 OR addressee = $1")
        .bind(me)
        .fetch_one(&state.db)
        .await?;
    if count >= LIMIT {
        return Err(AppError::bad("Votre liste d'amis est pleine."));
    }
    // Sa demande nous attendait : on l'accepte.
    let accepted = sqlx::query("UPDATE friendships SET accepted = true WHERE requester = $1 AND addressee = $2")
        .bind(other)
        .bind(me)
        .execute(&state.db)
        .await?
        .rows_affected()
        > 0;
    if !accepted {
        sqlx::query("INSERT INTO friendships (requester, addressee) VALUES ($1, $2) ON CONFLICT DO NOTHING")
            .bind(me)
            .bind(other)
            .execute(&state.db)
            .await?;
    }
    Ok(Json(json!({ "ok": true, "username": username, "friends": accepted })))
}

/// Accepte la demande de ce compte.
pub async fn accept(State(state): State<AppState>, Player(me): Player, Path(other): Path<Uuid>) -> AppResult<Json<Value>> {
    let done = sqlx::query("UPDATE friendships SET accepted = true WHERE requester = $1 AND addressee = $2")
        .bind(other)
        .bind(me)
        .execute(&state.db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(AppError::not_found("Cette demande n'existe plus."));
    }
    Ok(Json(json!({ "ok": true })))
}

/// Retire un ami, refuse une demande reçue ou annule une demande envoyée.
pub async fn remove(State(state): State<AppState>, Player(me): Player, Path(other): Path<Uuid>) -> AppResult<Json<Value>> {
    sqlx::query("DELETE FROM friendships WHERE (requester = $1 AND addressee = $2) OR (requester = $2 AND addressee = $1)")
        .bind(me)
        .bind(other)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct Here {
    /// « hub » pour le lanceur, « game » pour un jeu.
    place: String,
    /// Ce qu'on en dit : le nom du jeu.
    #[serde(default)]
    label: String,
    /// On s'en va : le signe de vie est retiré tout de suite.
    #[serde(default)]
    gone: bool,
}

/// Signe de vie, à donner toutes les demi-minutes : c'est ce qui fait apparaître un ami « en ligne ».
pub async fn presence(State(state): State<AppState>, Player(me): Player, Json(body): Json<Here>) -> AppResult<Json<Value>> {
    let place = if body.place == "game" { "game" } else { "hub" };
    let label: String = body.label.trim().chars().filter(|c| !c.is_control()).take(40).collect();
    {
        let mut all = state.presence.seen.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|_, places| {
            places.retain(|_, (_, at)| at.elapsed() < PRESENCE);
            !places.is_empty()
        });
        if body.gone {
            if let Some(places) = all.get_mut(&me) {
                places.remove(place);
            }
        } else {
            all.entry(me).or_default().insert(place.to_string(), (label, std::time::Instant::now()));
        }
    }
    if !body.gone {
        crate::auth::touch(&state, me).await;
    }
    Ok(Json(json!({ "ok": true })))
}

async fn are_friends(state: &AppState, a: Uuid, b: Uuid) -> AppResult<bool> {
    let row: Option<(i32,)> = sqlx::query_as(
        "SELECT 1 FROM friendships WHERE accepted AND ((requester = $1 AND addressee = $2) OR (requester = $2 AND addressee = $1))",
    )
    .bind(a)
    .bind(b)
    .fetch_optional(&state.db)
    .await?;
    Ok(row.is_some())
}

#[derive(Deserialize)]
pub struct After {
    /// Ne renvoyer que les messages plus récents que celui-ci.
    #[serde(default)]
    after: i64,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct Message {
    pub id: i64,
    /// Écrit par celui qui demande (sinon par son ami).
    pub mine: bool,
    pub body: String,
    pub at: chrono::DateTime<chrono::Utc>,
}

/// La conversation avec un ami : les cent derniers messages, ou ceux arrivés depuis `after`.
/// Les lire les marque comme lus.
pub async fn conversation(
    State(state): State<AppState>,
    Player(me): Player,
    Path(other): Path<Uuid>,
    axum::extract::Query(q): axum::extract::Query<After>,
) -> AppResult<Json<Vec<Message>>> {
    let mut messages: Vec<Message> = sqlx::query_as(
        "SELECT id, sender = $1 AS mine, body, created_at AS at FROM messages \
         WHERE ((sender = $1 AND recipient = $2) OR (sender = $2 AND recipient = $1)) AND id > $3 \
         ORDER BY id DESC LIMIT 100",
    )
    .bind(me)
    .bind(other)
    .bind(q.after)
    .fetch_all(&state.db)
    .await?;
    messages.reverse();
    sqlx::query("UPDATE messages SET read_at = now() WHERE recipient = $1 AND sender = $2 AND read_at IS NULL")
        .bind(me)
        .bind(other)
        .execute(&state.db)
        .await?;
    Ok(Json(messages))
}

#[derive(Deserialize)]
pub struct Say {
    body: String,
}

/// Écrit à un ami.
pub async fn send(State(state): State<AppState>, Player(me): Player, Path(other): Path<Uuid>, Json(say): Json<Say>) -> AppResult<Json<Value>> {
    let body: String = say.body.trim().chars().filter(|c| !c.is_control() || *c == '\n').take(MESSAGE_MAX).collect();
    if body.is_empty() {
        return Err(AppError::bad("Message vide."));
    }
    if !are_friends(&state, me, other).await? {
        return Err(AppError::Forbidden("On n'écrit qu'à ses amis.".into()));
    }
    let (recent,): (i64,) = sqlx::query_as("SELECT count(*) FROM messages WHERE sender = $1 AND created_at > now() - interval '1 minute'")
        .bind(me)
        .fetch_one(&state.db)
        .await?;
    if recent >= PER_MINUTE {
        return Err(AppError::RateLimited("Trop de messages d'un coup : patientez un instant.".into()));
    }
    let (id,): (i64,) = sqlx::query_as("INSERT INTO messages (sender, recipient, body) VALUES ($1, $2, $3) RETURNING id")
        .bind(me)
        .bind(other)
        .bind(&body)
        .fetch_one(&state.db)
        .await?;
    // Les vieux messages de cette conversation s'en vont.
    sqlx::query("DELETE FROM messages WHERE created_at < now() - interval '90 days' AND ((sender = $1 AND recipient = $2) OR (sender = $2 AND recipient = $1))")
        .bind(me)
        .bind(other)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "ok": true, "id": id })))
}
