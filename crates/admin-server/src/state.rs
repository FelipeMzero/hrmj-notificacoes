use crate::config::AppConfig;
use crate::db::Database;
use shared::models::WsServerMessage;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, RwLock};

pub type ClientSender = mpsc::UnboundedSender<WsServerMessage>;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<RwLock<AppConfig>>,
    pub db: Arc<Mutex<Database>>,
    pub clients: Arc<RwLock<HashMap<String, ClientSender>>>,
    pub last_ad_sync: Arc<RwLock<Option<String>>>,
    pub last_ad_error: Arc<RwLock<Option<String>>>,
}

impl AppState {
    pub fn new(config: AppConfig, db: Database) -> Self {
        Self {
            config: Arc::new(RwLock::new(config)),
            db: Arc::new(Mutex::new(db)),
            clients: Arc::new(RwLock::new(HashMap::new())),
            last_ad_sync: Arc::new(RwLock::new(None)),
            last_ad_error: Arc::new(RwLock::new(None)),
        }
    }

    pub async fn online_hostnames(&self) -> HashSet<String> {
        let guard = self.clients.read().await;
        guard.keys().cloned().collect()
    }
}
