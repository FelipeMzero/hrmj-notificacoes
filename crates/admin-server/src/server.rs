use crate::config::AppConfig;
use crate::db::Database;
use crate::scheduler;
use crate::state::AppState;
use crate::ws::ws_handler;
use anyhow::Result;
use axum::{routing::get, Json, Router};
use chrono::Utc;
use shared::models::{CreateNotificationRequest, NotificationPayload};
use tracing::info;
use uuid::Uuid;

pub async fn start_server(config: AppConfig) -> Result<AppState> {
    let db = Database::open(&config.server.database_path)?;
    let state = AppState::new(config.clone(), db);

    scheduler::spawn_background_tasks(state.clone());

    let app = Router::new()
        .route("/health", get(|| async { Json(serde_json::json!({"status": "ok"})) }))
        .route("/ws", get(ws_handler))
        .with_state(state.clone());

    let listener = tokio::net::TcpListener::bind(&config.server.listen_addr).await?;
    info!("Servidor Admin ouvindo em {}", config.server.listen_addr);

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
    let next_run_at = req.recurrence.next_run(now);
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
