use crate::state::AppState;
use axum::{
    extract::{
        connect_info::ConnectInfo,
        ws::{Message, WebSocket, WebSocketUpgrade},
        State,
    },
    response::IntoResponse,
};
use futures_util::{SinkExt, StreamExt};
use shared::models::{WsClientMessage, WsServerMessage};
use std::net::SocketAddr;
use tokio::sync::mpsc;
use tracing::{info, warn};

pub async fn ws_handler(
    ws: WebSocketUpgrade,
    ConnectInfo(peer_addr): ConnectInfo<SocketAddr>,
    State(state): State<AppState>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, peer_addr, state))
}

async fn handle_socket(socket: WebSocket, peer_addr: SocketAddr, state: AppState) {
    let (mut sender, mut receiver) = socket.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<WsServerMessage>();

    let mut registered_host: Option<String> = None;

    // Task para enviar mensagens do servidor ao cliente
    let send_task = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if let Ok(json) = serde_json::to_string(&msg) {
                if sender.send(Message::Text(json)).await.is_err() {
                    break;
                }
            }
        }
    });

    while let Some(Ok(msg)) = receiver.next().await {
        match msg {
            Message::Text(text) => {
                if let Ok(client_msg) = serde_json::from_str::<WsClientMessage>(&text) {
                    match client_msg {
                        WsClientMessage::Heartbeat(mut hb) => {
                            let peer_ip = peer_addr.ip().to_string();
                            if (hb.ip_address.is_empty() || hb.ip_address == "127.0.0.1")
                                && !peer_addr.ip().is_loopback()
                            {
                                hb.ip_address = peer_ip;
                            }
                            let host = hb.hostname.to_uppercase();
                            let is_new = registered_host.as_deref() != Some(host.as_str());
                            if is_new {
                                registered_host = Some(host.clone());
                                state.clients.write().await.insert(host.clone(), tx.clone());
                                info!("Estação conectada: {} ({}) - Usuário: {}", host, hb.ip_address, hb.logged_user);
                            }

                            // Atualiza DB e entrega notificações pendentes
                            let pending = {
                                if let Ok(db) = state.db.lock() {
                                    if let Err(e) = db.record_heartbeat(&hb) {
                                        warn!("Erro ao registrar heartbeat: {}", e);
                                    }
                                    db.take_pending_deliveries(&host).unwrap_or_default()
                                } else {
                                    Vec::new()
                                }
                            };

                            for notif in pending {
                                let _ = tx.send(WsServerMessage::Notify(notif));
                            }
                        }
                        WsClientMessage::Ack(ack) => {
                            info!(
                                "Confirmação de leitura: {} por {} ({})",
                                ack.notification_id, ack.hostname, ack.logged_user
                            );
                            if let Ok(db) = state.db.lock() {
                                if let Err(e) = db.record_ack(&ack) {
                                    warn!("Erro ao salvar ack: {}", e);
                                }
                            }
                        }
                        WsClientMessage::Pong => {}
                    }
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    if let Some(host) = registered_host {
        state.clients.write().await.remove(&host);
        info!("Estação desconectada: {}", host);
    }
    send_task.abort();
}
