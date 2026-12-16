use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
pub struct AppConfig {
    pub server: ServerConfig,
    pub active_directory: AdConfig,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ServerConfig {
    pub listen_addr: String,
    pub database_path: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AdConfig {
    pub ldap_url: String,
    pub base_dn: String,
    pub username: String,
    pub password: String,
    pub sync_interval_secs: u64,
}

impl AppConfig {
    pub fn load_from_file<P: AsRef<Path>>(path: P) -> Result<Self> {
        let content = std::fs::read_to_string(path.as_ref())
            .with_context(|| format!("Falha ao ler arquivo de configuração {:?}", path.as_ref()))?;
        let cfg: AppConfig = toml::from_str(&content)
            .context("Falha ao fazer parse do config.toml")?;
        Ok(cfg)
    }
}
