//! Relais des parties hébergées chez les joueurs. Derrière une box, une partie ne peut pas recevoir
//! de connexions : elle en ouvre donc une elle-même vers ce relais (une connexion sortante, comme
//! vers n'importe quel site), et les joueurs la rejoignent à travers lui. Personne n'a de port à
//! ouvrir ni de box à régler.
//!
//! Tout se dit en une ligne de texte, puis les octets du jeu passent tels quels :
//!   HOST <salle> <secret>   l'hôte ouvre (ou reprend) sa salle ; il garde cette connexion ouverte
//!   PING                    l'hôte donne signe de vie
//!   CONN <numéro>           le relais prévient l'hôte qu'un joueur arrive
//!   DATA <salle> <numéro>   l'hôte ouvre une connexion pour ce joueur
//!   JOIN <salle>            un joueur demande à entrer dans la salle

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot},
};

/// Sans signe de vie de l'hôte pendant ce délai, sa salle ferme.
const IDLE: Duration = Duration::from_secs(70);
/// Temps laissé à l'hôte pour venir chercher un joueur qui arrive.
const PICKUP: Duration = Duration::from_secs(12);
const ROOMS: usize = 5000;
const ROOMS_PER_HOST: usize = 8;
const WAITING_PER_ROOM: usize = 64;

struct Room {
    secret: String,
    host: IpAddr,
    /// Vers la connexion de l'hôte : les numéros des joueurs qui arrivent.
    notify: mpsc::Sender<u64>,
    /// Joueurs qui attendent que l'hôte vienne les chercher.
    waiting: HashMap<u64, oneshot::Sender<TcpStream>>,
    /// Change à chaque reprise de la salle : l'ancienne connexion de l'hôte ne la ferme pas.
    epoch: u64,
}

#[derive(Default)]
pub struct Relay {
    rooms: Mutex<HashMap<String, Room>>,
    /// Adresse publique du relais, telle que les joueurs la composent (« epicube.ch:25601 »).
    pub public: Option<String>,
}

fn valid(word: &str) -> bool {
    (8..=64).contains(&word.len()) && word.chars().all(|c| c.is_ascii_alphanumeric())
}

impl Relay {
    pub fn new(public: Option<String>) -> Relay {
        Relay { rooms: Mutex::default(), public }
    }

    /// Cette adresse de partie passe-t-elle bien par ce relais ? (« adresse#salle »)
    /// Salles ouvertes en ce moment.
    pub fn rooms(&self) -> usize {
        self.rooms.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn owns(&self, address: &str) -> bool {
        match (&self.public, address.split_once('#')) {
            (Some(public), Some((host, room))) => host == public && valid(room),
            _ => false,
        }
    }
}

async fn line(reader: &mut BufReader<TcpStream>) -> Option<String> {
    let mut text = String::new();
    // Une ligne courte, vite arrivée : sinon ce n'est pas un des nôtres.
    let read = tokio::time::timeout(Duration::from_secs(10), reader.take_line(&mut text)).await;
    matches!(read, Ok(Ok(n)) if n > 0).then(|| text.trim().to_string())
}

trait TakeLine {
    async fn take_line(&mut self, out: &mut String) -> std::io::Result<usize>;
}

impl TakeLine for BufReader<TcpStream> {
    async fn take_line(&mut self, out: &mut String) -> std::io::Result<usize> {
        use tokio::io::AsyncReadExt;
        // Octet par octet jusqu'au retour à la ligne : rien de ce qui suit (le jeu) n'est avalé.
        let mut n = 0;
        loop {
            let byte = self.read_u8().await?;
            n += 1;
            if byte == b'\n' {
                return Ok(n);
            }
            if n > 200 {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            out.push(byte as char);
        }
    }
}

/// Écoute sur `addr` jusqu'à la fin du programme.
pub async fn serve(relay: Arc<Relay>, addr: String) -> anyhow::Result<()> {
    let listener = TcpListener::bind(&addr).await?;
    tracing::info!("relais des parties à l'écoute sur {addr}");
    let mut next = 1u64;
    loop {
        let Ok((stream, peer)) = listener.accept().await else { continue };
        let _ = stream.set_nodelay(true);
        let (relay, id) = (relay.clone(), next);
        next += 1;
        tokio::spawn(async move {
            let mut reader = BufReader::new(stream);
            let Some(first) = line(&mut reader).await else { return };
            let words: Vec<&str> = first.split(' ').collect();
            match words[..] {
                ["HOST", room, secret] if valid(room) && valid(secret) => host(relay, reader, room.to_string(), secret.to_string(), peer.ip(), id).await,
                ["JOIN", room] if valid(room) => join(relay, reader, room.to_string(), id).await,
                ["DATA", room, number] if valid(room) => {
                    let Ok(number) = number.parse::<u64>() else { return };
                    let waiting = relay.rooms.lock().unwrap_or_else(|e| e.into_inner()).get_mut(room).and_then(|r| r.waiting.remove(&number));
                    if let Some(player) = waiting {
                        // Le joueur prend la connexion et fait passer les octets dans les deux sens.
                        let _ = player.send(reader.into_inner());
                    }
                }
                _ => {}
            }
        });
    }
}

/// La connexion d'un hôte : elle tient sa salle ouverte et l'avertit des joueurs qui arrivent.
async fn host(relay: Arc<Relay>, mut reader: BufReader<TcpStream>, name: String, secret: String, ip: IpAddr, epoch: u64) {
    let (notify, mut arrivals) = mpsc::channel::<u64>(WAITING_PER_ROOM);
    {
        let mut rooms = relay.rooms.lock().unwrap_or_else(|e| e.into_inner());
        match rooms.get_mut(&name) {
            // Reprise après une coupure : il faut le secret de la salle.
            Some(room) if room.secret == secret => {
                (room.notify, room.epoch, room.host) = (notify, epoch, ip);
                room.waiting.clear();
            }
            Some(_) => return,
            None => {
                if rooms.len() >= ROOMS || rooms.values().filter(|r| r.host == ip).count() >= ROOMS_PER_HOST {
                    return;
                }
                rooms.insert(name.clone(), Room { secret, host: ip, notify, waiting: HashMap::new(), epoch });
            }
        }
    }
    if reader.get_mut().write_all(b"OK\n").await.is_ok() {
        loop {
            let mut text = String::new();
            tokio::select! {
                arrived = arrivals.recv() => {
                    let Some(number) = arrived else { break };
                    if reader.get_mut().write_all(format!("CONN {number}\n").as_bytes()).await.is_err() {
                        break;
                    }
                }
                heard = tokio::time::timeout(IDLE, reader.read_line(&mut text)) => {
                    // Silence trop long ou connexion fermée : la salle ferme.
                    if !matches!(heard, Ok(Ok(n)) if n > 0) {
                        break;
                    }
                }
            }
        }
    }
    let mut rooms = relay.rooms.lock().unwrap_or_else(|e| e.into_inner());
    if rooms.get(&name).is_some_and(|r| r.epoch == epoch) {
        rooms.remove(&name);
    }
}

/// Un joueur arrive : on prévient l'hôte, on attend sa connexion, puis on relie les deux.
async fn join(relay: Arc<Relay>, reader: BufReader<TcpStream>, name: String, number: u64) {
    let (bring, brought) = oneshot::channel::<TcpStream>();
    let notify = {
        let mut rooms = relay.rooms.lock().unwrap_or_else(|e| e.into_inner());
        let Some(room) = rooms.get_mut(&name).filter(|r| r.waiting.len() < WAITING_PER_ROOM) else { return };
        room.waiting.insert(number, bring);
        room.notify.clone()
    };
    let arrived = notify.send(number).await.is_ok();
    let host_side = if arrived { tokio::time::timeout(PICKUP, brought).await.ok().and_then(|r| r.ok()) } else { None };
    let Some(mut host_side) = host_side else {
        if let Some(room) = relay.rooms.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&name) {
            room.waiting.remove(&number);
        }
        return;
    };
    let mut player = reader.into_inner();
    if player.write_all(b"OK\n").await.is_ok() {
        let _ = tokio::io::copy_bidirectional(&mut player, &mut host_side).await;
    }
}
