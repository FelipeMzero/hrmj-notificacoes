use crate::config::AdConfig;
use anyhow::{Context, Result};
use ldap3::{LdapConnAsync, Scope, SearchEntry};
use shared::models::{AdUserInfo, OuInfo, StationInfo};
use tracing::{info, warn};

pub struct AdSyncResult {
    pub ous: Vec<OuInfo>,
    pub stations: Vec<StationInfo>,
    pub users: Vec<AdUserInfo>,
}

/// Extrai o DN pai de um Distinguished Name (remove o primeiro componente RDN).
fn extract_parent_dn(dn: &str) -> Option<String> {
    let mut escaped = false;
    for (idx, ch) in dn.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == ',' {
            let rest = dn[idx + 1..].trim();
            if !rest.is_empty() {
                return Some(rest.to_string());
            }
            return None;
        }
    }
    None
}

/// Extrai o nome amigável da OU a partir do parent DN (ex: "OU=TI,OU=ADM,..." -> "TI").
fn extract_ou_name(ou_dn: &str) -> String {
    let first = ou_dn.split(',').next().unwrap_or(ou_dn).trim();
    if let Some(stripped) = first.strip_prefix("OU=").or_else(|| first.strip_prefix("CN=")) {
        stripped.to_string()
    } else {
        first.to_string()
    }
}

/// Normaliza o usuário AD: se vier sem '@' ou '\', anexa o domínio extraído do base_dn.
fn normalize_ad_username(username: &str, base_dn: &str) -> String {
    let trimmed = username.trim();
    if trimmed.contains('@') || trimmed.contains('\\') || trimmed.contains('=') {
        return trimmed.to_string();
    }
    let domain_parts: Vec<&str> = base_dn
        .split(',')
        .filter_map(|part| {
            let p = part.trim();
            p.strip_prefix("DC=").or_else(|| p.strip_prefix("dc="))
        })
        .collect();
    if domain_parts.is_empty() {
        trimmed.to_string()
    } else {
        format!("{}@{}", trimmed, domain_parts.join("."))
    }
}

/// Conecta no Active Directory via LDAP e busca OUs e Computadores.
pub async fn fetch_ad_directory(cfg: &AdConfig) -> Result<AdSyncResult> {
    if cfg.username.trim().is_empty() || cfg.password.trim().is_empty() {
        anyhow::bail!("Credenciais do Active Directory não configuradas.");
    }
    let bind_user = normalize_ad_username(&cfg.username, &cfg.base_dn);
    let (conn, mut ldap) = LdapConnAsync::new(&cfg.ldap_url)
        .await
        .with_context(|| format!("Falha ao conectar no LDAP {}", cfg.ldap_url))?;
    ldap3::drive!(conn);

    ldap.simple_bind(&bind_user, &cfg.password)
        .await
        .context("Falha na autenticação LDAP (verifique usuário/senha)")?
        .success()
        .context("Bind LDAP rejeitado pelo Active Directory")?;

    // 1. Buscar Unidades Organizacionais (OUs)
    let (ou_entries, _res) = ldap
        .search(
            &cfg.base_dn,
            Scope::Subtree,
            "(objectClass=organizationalUnit)",
            vec!["name", "distinguishedName"],
        )
        .await
        .context("Erro ao consultar OUs no AD")?
        .success()
        .context("Busca de OUs no AD falhou")?;

    let mut ous = Vec::with_capacity(ou_entries.len());
    for entry in ou_entries {
        let se = SearchEntry::construct(entry);
        let name = se
            .attrs
            .get("name")
            .and_then(|v| v.first())
            .cloned()
            .unwrap_or_default();
        let dn = se
            .attrs
            .get("distinguishedName")
            .and_then(|v| v.first())
            .cloned()
            .unwrap_or(se.dn);

        if !dn.is_empty() {
            let parent_dn = extract_parent_dn(&dn);
            ous.push(OuInfo {
                name,
                distinguished_name: dn,
                parent_dn,
            });
        }
    }
    ous.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

    // 2. Buscar Computadores
    let (comp_entries, _res) = ldap
        .search(
            &cfg.base_dn,
            Scope::Subtree,
            "(objectClass=computer)",
            vec!["name", "dNSHostName", "distinguishedName", "operatingSystem"],
        )
        .await
        .context("Erro ao consultar computadores no AD")?
        .success()
        .context("Busca de computadores no AD falhou")?;

    // 3. Buscar Usuários Ativos do AD (para exibir nome completo e setor)
    let (user_entries, _res) = ldap
        .search(
            &cfg.base_dn,
            Scope::Subtree,
            "(&(objectClass=user)(objectCategory=person)(sAMAccountName=*)(!(userAccountControl:1.2.840.113556.1.4.803:=2)))",
            vec!["sAMAccountName", "displayName", "department", "distinguishedName"],
        )
        .await
        .context("Erro ao consultar usuários no AD")?
        .success()
        .context("Busca de usuários no AD falhou")?;

    let _ = ldap.unbind().await;

    let mut users = Vec::with_capacity(user_entries.len());
    for entry in user_entries {
        let se = SearchEntry::construct(entry);
        let username = se
            .attrs
            .get("sAMAccountName")
            .and_then(|v| v.first())
            .cloned()
            .unwrap_or_default()
            .to_lowercase();
        if username.is_empty() || username.ends_with('$') {
            continue;
        }
        let display_name = se
            .attrs
            .get("displayName")
            .and_then(|v| v.first())
            .cloned()
            .unwrap_or_default();
        let department = se
            .attrs
            .get("department")
            .and_then(|v| v.first())
            .cloned()
            .unwrap_or_default();
        let dn = se
            .attrs
            .get("distinguishedName")
            .and_then(|v| v.first())
            .cloned()
            .unwrap_or(se.dn);
        users.push(AdUserInfo {
            username,
            display_name,
            department,
            distinguished_name: dn,
        });
    }

    let mut stations = Vec::with_capacity(comp_entries.len());
    for entry in comp_entries {
        let se = SearchEntry::construct(entry);
        let hostname = se
            .attrs
            .get("name")
            .and_then(|v| v.first())
            .cloned()
            .unwrap_or_default()
            .to_uppercase();
        if hostname.is_empty() {
            continue;
        }
        let dns_hostname = se
            .attrs
            .get("dNSHostName")
            .and_then(|v| v.first())
            .cloned()
            .unwrap_or_default();
        let dn = se
            .attrs
            .get("distinguishedName")
            .and_then(|v| v.first())
            .cloned()
            .unwrap_or(se.dn);
        let os = se
            .attrs
            .get("operatingSystem")
            .and_then(|v| v.first())
            .cloned()
            .unwrap_or_else(|| "Windows".to_string());

        let ou_dn = extract_parent_dn(&dn).unwrap_or_default();
        let ou_name = if ou_dn.is_empty() {
            "Sem OU".to_string()
        } else {
            extract_ou_name(&ou_dn)
        };

        stations.push(StationInfo {
            hostname,
            dns_hostname,
            ip_address: String::new(),
            logged_user: String::new(),
            user_full_name: String::new(),
            user_department: String::new(),
            ou_dn,
            ou_name,
            os,
            online: false,
            last_seen: None,
        });
    }

    stations.sort_by(|a, b| a.hostname.cmp(&b.hostname));
    info!(
        "AD Sync concluído: {} OUs, {} computadores, {} usuários ativos",
        ous.len(),
        stations.len(),
        users.len()
    );

    Ok(AdSyncResult { ous, stations, users })
}

pub fn log_ad_warning(err: &anyhow::Error) {
    warn!("Sincronização AD falhou: {:#}", err);
}
