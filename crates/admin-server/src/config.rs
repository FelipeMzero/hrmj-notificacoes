use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub server: ServerConfig,
    pub active_directory: AdConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    pub listen_addr: String,
    pub database_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdConfig {
    pub ldap_url: String,
    pub base_dn: String,
    pub username: String,
    pub password: String,
    pub sync_interval_secs: u64,
}

/// Retorna a pasta de dados gravável do usuário (%LOCALAPPDATA%\HRMJ\NotificacoesAdmin).
pub fn app_data_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let dir = PathBuf::from(local).join("HRMJ").join("NotificacoesAdmin");
        let _ = std::fs::create_dir_all(&dir);
        return dir;
    }
    PathBuf::from(".")
}

impl Default for AppConfig {
    fn default() -> Self {
        let db_path = app_data_dir().join("notificacoes.db");
        Self {
            server: ServerConfig {
                listen_addr: "0.0.0.0:8080".to_string(),
                database_path: db_path.to_string_lossy().to_string(),
            },
            active_directory: AdConfig {
                ldap_url: "ldap://HRMJSER004.hrmj.pa.org:389".to_string(),
                base_dn: "DC=hrmj,DC=pa,DC=org".to_string(),
                username: String::new(),
                password: String::new(),
                sync_interval_secs: 300,
            },
        }
    }
}

impl AppConfig {
    pub fn load_from_file<P: AsRef<Path>>(path: P) -> Result<Self> {
        let content = std::fs::read_to_string(path.as_ref())
            .with_context(|| format!("Falha ao ler arquivo de configuração {:?}", path.as_ref()))?;
        let mut cfg: AppConfig = toml::from_str(&content)
            .context("Falha ao fazer parse do config.toml")?;
        cfg.normalize_paths();
        Ok(cfg)
    }

    /// Carrega o config.toml se existir; caso contrário, usa padrão seguro em AppData.
    pub fn load_or_default<P: AsRef<Path>>(path: P) -> Self {
        if path.as_ref().exists() {
            if let Ok(cfg) = Self::load_from_file(path.as_ref()) {
                return cfg;
            }
        }
        let user_cfg = app_data_dir().join("config.toml");
        if user_cfg.exists() {
            if let Ok(cfg) = Self::load_from_file(&user_cfg) {
                return cfg;
            }
        }
        let def = Self::default();
        let _ = def.save_to_file(&user_cfg);
        def
    }

    pub fn save_to_file<P: AsRef<Path>>(&self, path: P) -> Result<()> {
        if let Some(parent) = path.as_ref().parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let toml_str = toml::to_string_pretty(self)?;
        std::fs::write(path.as_ref(), toml_str)?;
        Ok(())
    }

    /// Garante que caminhos relativos de banco SQLite fiquem em pasta gravável (AppData).
    pub fn normalize_paths(&mut self) {
        let p = Path::new(&self.server.database_path);
        if p.is_relative() {
            let full = app_data_dir().join(p);
            self.server.database_path = full.to_string_lossy().to_string();
        }
    }
}
