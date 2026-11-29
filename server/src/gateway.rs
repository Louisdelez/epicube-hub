//! Passerelle WebSocket : un navigateur ne sait pas ouvrir de connexion TCP, la version web des jeux
//! rejoint donc les parties à travers le Hub. Le navigateur ouvre un WebSocket ici ; le Hub ouvre la
//! connexion vers la partie et fait passer les octets tels quels, dans les deux sens.
//!
//! Ce n'est pas un proxy ouvert : on ne joint que les salles du relais et les parties de l'annuaire.

use axum::{
    extract::{
        ws::{Message, WebSocket},
        Query, State, WebSocketUpgrade,
    },
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

use crate::AppState;

#[derive(Deserialize)]
pub struct To {
    /// L'adresse que le jeu aurait composée : « hôte:port » ou « relais#salle ».
    to: String,
}

/// Où se connecter pour cette adresse, et la ligne à dire d'abord (pour une salle du relais).
fn target(state: &AppState, to: &str) -> Option<(String, Option<String>)> {
    match to.split_once('#') {
        Some((_, room)) => {
            let ok = (8..=64).contains(&room.len()) && room.chars().all(|c| c.is_ascii_alphanumeric());
            (ok && state.relay.public.is_some()).then(|| (format!("127.0.0.1:{}", state.relay_port), Some(format!("JOIN {room}\n"))))
        }
        None => state.servers.announced(to).then(|| (to.to_string(), None)),
    }
}

pub async fn open(State(state): State<AppState>, Query(q): Query<To>, ws: WebSocketUpgrade) -> Response {
    let Some((addr, hello)) = target(&state, q.to.trim()) else {
        return (StatusCode::NOT_FOUND, "cette partie n'est pas dans l'annuaire").into_response();
    };
    ws.max_message_size(1 << 20).on_upgrade(move |socket| async move {
        let Ok(Ok(mut tcp)) = tokio::time::timeout(Duration::from_secs(8), TcpStream::connect(&addr)).await else { return };
        let _ = tcp.set_nodelay(true);
        if let Some(hello) = hello {
            let mut reply = [0u8; 3];
            let said = async {
                tcp.write_all(hello.as_bytes()).await?;
                tcp.read_exact(&mut reply).await
            };
            if !matches!(tokio::time::timeout(Duration::from_secs(15), said).await, Ok(Ok(_))) || &reply != b"OK\n" {
                return;
            }
        }
        pipe(socket, tcp).await;
    })
}

async fn pipe(mut socket: WebSocket, tcp: TcpStream) {
    let (mut rd, mut wr) = tcp.into_split();
    let mut buf = vec![0u8; 32 * 1024];
    loop {
        tokio::select! {
            msg = socket.recv() => match msg {
                Some(Ok(Message::Binary(bytes))) => {
                    if wr.write_all(&bytes).await.is_err() {
                        break;
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            n = rd.read(&mut buf) => match n {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if socket.send(Message::Binary(buf[..n].to_vec().into())).await.is_err() {
                        break;
                    }
                }
            },
        }
    }
}
