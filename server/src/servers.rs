//! Annuaire des parties en ligne : tout serveur de jeu (serveur dédié, NAS, ou partie hébergée
//! depuis le jeu) s'y annonce, puis donne de ses nouvelles toutes les demi-minutes. Les joueurs y
//! cherchent une partie par nom, mode de jeu ou étiquette. Une partie privée y figure avec un
//! cadenas : seuls les amis de celui qui l'héberge peuvent la rejoindre.
//!
//! Rien n'est écrit en base : l'annuaire vit en mémoire, et se reconstitue tout seul après un
//! redémarrage, puisque les serveurs s'annoncent de nouveau.

use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{
    extract::{ConnectInfo, Path, Query, State},
    http::HeaderMap,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{
    error::{AppError, AppResult},
    AppState,
};

/// Sans nouvelles pendant ce délai, une partie quitte l'annuaire.
const EXPIRY: Duration = Duration::from_secs(80);
/// Parties qu'une même adresse peut annoncer, et taille de l'annuaire.
const PER_HOST: usize = 8;
const CAPACITY: usize = 5000;

/// Ce qu'un serveur dit de lui en s'annonçant, puis à chaque nouvelle.
#[derive(Deserialize, Clone)]
pub struct Announce {
    pub name: String,
    /// Mode de jeu : son identifiant (« survie », « uhc »...) et son nom affiché.
    pub mode: String,
    #[serde(default)]
    pub mode_name: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub players: u16,
    #[serde(default)]
    pub max_players: u16,
    /// Version du protocole du jeu : un joueur ne peut rejoindre qu'une partie de la sienne.
    pub protocol: u32,
    #[serde(default)]
    pub version: String,
    pub port: u16,
    /// Partie privée : réservée aux amis de celui qui l'héberge.
    #[serde(default)]
    pub private: bool,
    /// Nombre de mods de la partie.
    #[serde(default)]
    pub mods: u16,
    /// Pseudo de celui qui héberge.
    #[serde(default)]
    pub host_name: String,
    /// La partie passe par le relais du Hub : on la joint à cette adresse plutôt qu'à la sienne.
    #[serde(default)]
    pub relay: Option<String>,
    /// Secret reçu à l'annonce ; à présenter pour donner des nouvelles ou se retirer.
    #[serde(default)]
    pub secret: String,
}

struct Entry {
    game: String,
    info: Announce,
    secret: String,
    /// Compte de celui qui l'héberge, s'il s'est présenté.
    owner: Option<uuid::Uuid>,
    host: IpAddr,
    /// Le Hub a pu s'y connecter depuis Internet.
    reachable: bool,
    seen: Instant,
}

/// Une partie, telle que les joueurs la voient.
#[derive(Serialize)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub mode: String,
    pub mode_name: String,
    pub tags: Vec<String>,
    pub players: u16,
    pub max_players: u16,
    pub protocol: u32,
    pub version: String,
    pub address: String,
    pub mods: u16,
    pub host_name: String,
    /// Partie privée ; `friend` : celui qui regarde est ami de l'hôte (ou l'hôte), il peut entrer.
    pub private: bool,
    pub friend: bool,
}

#[derive(Default)]
pub struct Directory {
    entries: Mutex<HashMap<String, Entry>>,
}

impl Directory {
    /// (parties en cours, joueurs dans ces parties), tous jeux confondus.
    pub fn counts(&self) -> (usize, usize) {
        let all = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let live = all.values().filter(|e| e.seen.elapsed() < EXPIRY);
        live.fold((0, 0), |(n, p), e| (n + 1, p + e.info.players as usize))
    }

    /// (parties, joueurs) d'un jeu.
    pub fn counts_for(&self, game: &str) -> (usize, usize) {
        let all = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let live = all.values().filter(|e| e.seen.elapsed() < EXPIRY && e.game == game);
        live.fold((0, 0), |(n, p), e| (n + 1, p + e.info.players as usize))
    }

    /// Toutes les parties, telles que l'administration les voit (adresses comprises).
    pub fn snapshot(&self, game: Option<&str>) -> Vec<Value> {
        let all = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let mut out: Vec<(u16, Value)> = all
            .iter()
            .filter(|(_, e)| e.seen.elapsed() < EXPIRY && game.is_none_or(|g| e.game == g))
            .map(|(id, e)| {
                let i = &e.info;
                (i.players, json!({
                    "id": id, "game": e.game, "name": i.name, "mode": i.mode_name, "tags": i.tags,
                    "players": i.players, "max_players": i.max_players, "version": i.version, "protocol": i.protocol,
                    "private": i.private, "mods": i.mods, "host_name": i.host_name, "owner": e.owner,
                    "relayed": i.relay.is_some(), "reachable": e.reachable,
                    "address": i.relay.clone().unwrap_or_else(|| address(e.host, i.port)),
                    "seen_s": e.seen.elapsed().as_secs(),
                }))
            })
            .collect();
        out.sort_by(|a, b| b.0.cmp(&a.0));
        out.into_iter().map(|(_, v)| v).collect()
    }

    /// Retire une partie de l'annuaire ; renvoie son nom.
    pub fn remove_any(&self, id: &str) -> Option<String> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner()).remove(id).map(|e| e.info.name)
    }

    /// Une partie de l'annuaire, joignable directement, répond-elle à cette adresse ?
    pub fn announced(&self, addr: &str) -> bool {
        let all = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        all.values().any(|e| e.reachable && e.info.relay.is_none() && e.seen.elapsed() < EXPIRY && address(e.host, e.info.port) == addr)
    }
}

fn clean(text: &str, max: usize) -> String {
    text.trim().chars().filter(|c| !c.is_control()).take(max).collect()
}

/// Identifiant ou étiquette : minuscules, chiffres et tirets.
fn slug(text: &str, max: usize) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .take(max)
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

fn tidy(mut a: Announce) -> AppResult<Announce> {
    a.name = clean(&a.name, 40);
    a.mode = slug(&a.mode, 24);
    a.mode_name = clean(&a.mode_name, 32);
    a.version = clean(&a.version, 16);
    a.host_name = clean(&a.host_name, 16);
    a.tags = a.tags.iter().map(|t| slug(t, 20)).filter(|t| !t.is_empty()).take(8).collect();
    a.tags.dedup();
    a.max_players = a.max_players.clamp(1, 1000);
    a.players = a.players.min(a.max_players);
    a.relay = a.relay.map(|r| clean(&r, 80)).filter(|r| !r.is_empty());
    if a.name.is_empty() || a.mode.is_empty() || a.port == 0 {
        return Err(AppError::bad("Une partie s'annonce avec un nom, un mode de jeu et un port."));
    }
    if a.mode_name.is_empty() {
        a.mode_name = a.mode.clone();
    }
    Ok(a)
}

fn address(host: IpAddr, port: u16) -> String {
    SocketAddr::new(host, port).to_string()
}

impl Entry {
    fn listed(&self, id: &str, friend: bool) -> Listed {
        let i = &self.info;
        Listed {
            id: id.to_string(),
            name: i.name.clone(),
            mode: i.mode.clone(),
            mode_name: i.mode_name.clone(),
            tags: i.tags.clone(),
            players: i.players,
            max_players: i.max_players,
            protocol: i.protocol,
            version: i.version.clone(),
            // L'adresse d'une partie privée n'est donnée qu'à ceux qui peuvent y entrer.
            address: if i.private && !friend { String::new() } else { i.relay.clone().unwrap_or_else(|| address(self.host, i.port)) },
            mods: i.mods,
            host_name: i.host_name.clone(),
            private: i.private,
            friend,
        }
    }

    /// Peut-on la rejoindre ? Directement, ou par le relais.
    fn joinable(&self) -> bool {
        self.reachable || self.info.relay.is_some()
    }
}

/// Adresse de celui qui parle : celle que la passerelle a notée, quand la demande en vient.
fn caller(headers: &HeaderMap, peer: SocketAddr) -> IpAddr {
    let local = match peer.ip() {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private(),
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00,
    };
    // La passerelle (Caddy) ajoute la vraie adresse en dernier ; on ne la croit que si c'est bien elle qui parle.
    local
        .then(|| headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()))
        .flatten()
        .and_then(|list| list.rsplit(',').next())
        .and_then(|ip| ip.trim().parse().ok())
        .unwrap_or(peer.ip())
}

/// Le Hub arrive-t-il à joindre la partie ? C'est ce que devront faire les joueurs.
async fn can_reach(host: IpAddr, port: u16) -> bool {
    let attempt = tokio::net::TcpStream::connect(SocketAddr::new(host, port));
    matches!(tokio::time::timeout(Duration::from_secs(4), attempt).await, Ok(Ok(_)))
}

fn reply(id: &str, e: &Entry, relay: Option<&String>) -> Value {
    json!({
        // Adresse du relais du Hub, pour une partie que l'on ne peut pas joindre directement.
        "relay": relay,
        "id": id, "secret": e.secret,
        "address": e.info.relay.clone().unwrap_or_else(|| address(e.host, e.info.port)),
        "reachable": e.reachable, "expires_in": EXPIRY.as_secs(),
    })
}

/// Une partie s'annonce. Le Hub vérifie qu'on peut la joindre.
pub async fn announce(
    State(state): State<AppState>,
    Path(game): Path<String>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    crate::friends::MaybePlayer(owner): crate::friends::MaybePlayer,
    headers: HeaderMap,
    Json(body): Json<Announce>,
) -> AppResult<Json<Value>> {
    let mut info = tidy(body)?;
    // Une partie ne peut se dire relayée que par le relais de ce Hub.
    info.relay = info.relay.filter(|r| state.relay.owns(r));
    let game = slug(&game, 64);
    let host = caller(&headers, peer);
    {
        let mut all = state.servers.entries.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|_, e| e.seen.elapsed() < EXPIRY);
        if all.len() >= CAPACITY || all.values().filter(|e| e.host == host).count() >= PER_HOST {
            return Err(AppError::RateLimited("Trop de parties annoncées depuis cette adresse.".into()));
        }
    }
    let reachable = info.relay.is_some() || can_reach(host, info.port).await;
    let mut all = state.servers.entries.lock().unwrap_or_else(|e| e.into_inner());
    // Le même serveur qui s'annonce à nouveau (après un redémarrage) remplace son ancienne fiche.
    all.retain(|_, e| !(e.host == host && e.info.port == info.port && e.game == game));
    let id = uuid::Uuid::new_v4().to_string();
    let entry = Entry { game, secret: uuid::Uuid::new_v4().to_string(), owner, info, host, reachable, seen: Instant::now() };
    tracing::info!("partie annoncée : {} ({})", entry.info.name, entry.info.mode);
    let out = reply(&id, &entry, state.relay.public.as_ref());
    all.insert(id, entry);
    Ok(Json(out))
}

/// Des nouvelles d'une partie : nombre de joueurs, réglages. 404 : elle doit s'annoncer de nouveau.
pub async fn heartbeat(
    State(state): State<AppState>,
    Path((_game, id)): Path<(String, String)>,
    Json(body): Json<Announce>,
) -> AppResult<Json<Value>> {
    let secret = body.secret.clone();
    let info = tidy(body)?;
    let mut all = state.servers.entries.lock().unwrap_or_else(|e| e.into_inner());
    let e = all.get_mut(&id).filter(|e| e.secret == secret && e.seen.elapsed() < EXPIRY).ok_or_else(|| AppError::not_found("Partie inconnue de l'annuaire."))?;
    // Le port et le relais ne changent pas en cours de route : il faudrait vérifier de nouveau.
    e.info = Announce { port: e.info.port, relay: e.info.relay.clone(), ..info };
    e.seen = Instant::now();
    Ok(Json(reply(&id, e, state.relay.public.as_ref())))
}

#[derive(Deserialize)]
pub struct Secret {
    #[serde(default)]
    secret: String,
}

pub async fn remove(
    State(state): State<AppState>,
    Path((_game, id)): Path<(String, String)>,
    Query(q): Query<Secret>,
) -> AppResult<Json<Value>> {
    let mut all = state.servers.entries.lock().unwrap_or_else(|e| e.into_inner());
    if all.get(&id).is_some_and(|e| e.secret == q.secret) {
        all.remove(&id);
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct Search {
    /// Texte cherché dans le nom, le mode, les étiquettes et le pseudo de l'hôte.
    #[serde(default)]
    q: String,
    #[serde(default)]
    mode: String,
    #[serde(default)]
    tag: String,
    #[serde(default)]
    protocol: Option<u32>,
}

/// Minuscules sans accents, pour que « Créatif » et « creatif » se trouvent.
fn plain(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// Les parties que l'on peut rejoindre, les plus peuplées d'abord.
pub async fn list(
    State(state): State<AppState>,
    Path(game): Path<String>,
    crate::friends::MaybePlayer(me): crate::friends::MaybePlayer,
    Query(s): Query<Search>,
) -> Json<Vec<Listed>> {
    let game = slug(&game, 64);
    // Les amis de celui qui regarde : leurs parties privées lui sont ouvertes.
    let mut mine: Vec<uuid::Uuid> = match me {
        Some(me) => crate::friends::friends_of(&state, me).await.map(|f| f.into_iter().map(|f| f.id).collect()).unwrap_or_default(),
        None => Vec::new(),
    };
    mine.extend(me);
    let (q, mode, tag) = (plain(s.q.trim()), slug(&s.mode, 24), slug(&s.tag, 20));
    let all = state.servers.entries.lock().unwrap_or_else(|e| e.into_inner());
    let mut out: Vec<Listed> = all
        .iter()
        .filter(|(_, e)| e.game == game && e.joinable() && e.seen.elapsed() < EXPIRY)
        .filter(|(_, e)| s.protocol.is_none_or(|p| p == e.info.protocol))
        .filter(|(_, e)| mode.is_empty() || e.info.mode == mode)
        .filter(|(_, e)| tag.is_empty() || e.info.tags.contains(&tag))
        .filter(|(_, e)| {
            let i = &e.info;
            q.is_empty() || [&i.name, &i.mode, &i.mode_name, &i.host_name].into_iter().chain(&i.tags).any(|field| plain(field).contains(&q))
        })
        .map(|(id, e)| e.listed(id, e.owner.is_some_and(|o| mine.contains(&o))))
        .collect();
    out.sort_by(|a, b| b.players.cmp(&a.players).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out.truncate(500);
    Json(out)
}
