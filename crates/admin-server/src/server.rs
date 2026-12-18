use crate::config::AppConfig;
use crate::db::Database;
use crate::scheduler;
use crate::state::AppState;
use crate::ws::ws_handler;
use anyhow::Result;
use axum::{routing::get, Json, Router};
use chrono::Utc;
use shared::models::{CreateNotificationRequest, NotificationPayload};
use tracing::{info, warn};
use uuid::Uuid;

pub const DISCOVERY_PORT: u16 = 8081;
pub const DISCOVERY_MAGIC: &[u8] = b"HRMJ_NOTIFY_DISCOVER";

async fn spawn_udp_discovery(ws_port: u16) {
    let bind_addr = format!("0.0.0.0:{}", DISCOVERY_PORT);
    match tokio::net::UdpSocket::bind(&bind_addr).await {
        Ok(sock) => {
            info!("Descoberta automática UDP ativa na porta {}", DISCOVERY_PORT);
            let hostname = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "ADMIN".to_string());
            let reply = serde_json::json!({
                "service": "hrmj-notificacoes",
                "port": ws_port,
                "hostname": hostname,
            })
            .to_string();

            tokio::spawn(async move {
                let mut buf = [0u8; 256];
                loop {
                    if let Ok((len, peer)) = sock.recv_from(&mut buf).await {
                        if &buf[..len] == DISCOVERY_MAGIC {
                            let _ = sock.send_to(reply.as_bytes(), peer).await;
                        }
                    }
                }
            });
        }
        Err(e) => {
            warn!("Não foi possível abrir porta UDP {}: {}", DISCOVERY_PORT, e);
        }
    }
}

pub async fn start_server(config: AppConfig) -> Result<AppState> {
    let db = Database::open(&config.server.database_path)?;
    let state = AppState::new(config.clone(), db);

    scheduler::spawn_background_tasks(state.clone());

    let app = Router::new()
        .route("/health", get(|| async { Json(serde_json::json!({"status": "ok"})) }))
        .route("/ws", get(ws_handler))
        .with_state(state.clone());

    let listener = tokio::net::TcpListener::bind(&config.server.listen_addr).await?;
    let ws_port = listener.local_addr().map(|a| a.port()).unwrap_or(8080);
    info!("Servidor Admin ouvindo em {}", config.server.listen_addr);

    spawn_udp_discovery(ws_port).await;

    tokio::spawn(async move {
        if let Err(e) = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        {
            tracing::error!("Erro no servidor HTTP/WS: {}", e);
        }
    });

    Ok(state)
}

/// Cria uma nova notificação, salva no banco e já dispara imediatamente se for o caso.
pub async fn create_and_dispatch_notification(
    state: &AppState,
    req: CreateNotificationRequest,
) -> Result<NotificationPayload> {
    let now = Utc::now();
    let id = Uuid::new_v4().to_string();
    let expires_at = req
        .duration_minutes
        .map(|m| now + chrono::Duration::minutes(m.max(1) as i64));
    let mut next_run_at = req.recurrence.next_run(now);
    if let (Some(nr), Some(exp)) = (next_run_at, expires_at) {
        if nr >= exp {
            next_run_at = None;
        }
    }
    let active = next_run_at.is_some();

    let notif = NotificationPayload {
        id,
        title: req.title,
        message: req.message,
        image_base64: req.image_base64,
        recurrence: req.recurrence,
        target_scope: req.target_scope,
        created_at: now,
        next_run_at,
        last_sent_at: Some(now),
        expires_at,
        active,
        sender: req.sender,
    };

    {
        let db = state
            .db
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex do banco envenenado"))?;
        db.insert_notification(&notif)?;
    }

    // Dispara imediatamente a primeira vez
    scheduler::send_notification_to_targets(state, &notif).await;

    Ok(notif)
}
