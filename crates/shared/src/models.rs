use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

/// Frequência de envio/recorrência de uma notificação.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", content = "value")]
pub enum Recurrence {
    /// Envio único (imediato).
    Once,
    /// A cada 1 hora.
    Hourly,
    /// A cada 1 dia (24 horas).
    Daily,
    /// A cada 1 semana (7 dias).
    Weekly,
    /// Intervalo customizado em minutos.
    CustomMinutes(u64),
}

impl Recurrence {
    pub fn label(&self) -> String {
        match self {
            Recurrence::Once => "Único (Imediato)".to_string(),
            Recurrence::Hourly => "De hora em hora".to_string(),
            Recurrence::Daily => "De dia em dia (Diário)".to_string(),
            Recurrence::Weekly => "De semana em semana (Semanal)".to_string(),
            Recurrence::CustomMinutes(m) => format!("A cada {} minuto(s)", m),
        }
    }

    pub fn next_run(&self, from: DateTime<Utc>) -> Option<DateTime<Utc>> {
        match self {
            Recurrence::Once => None,
            Recurrence::Hourly => Some(from + Duration::hours(1)),
            Recurrence::Daily => Some(from + Duration::days(1)),
            Recurrence::Weekly => Some(from + Duration::weeks(1)),
            Recurrence::CustomMinutes(mins) => {
                let m = (*mins).max(1) as i64;
                Some(from + Duration::minutes(m))
            }
        }
    }
}

/// Escopo de destino da notificação baseado no Active Directory.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "scope", content = "targets")]
pub enum TargetScope {
    /// Todas as estações conectadas.
    All,
    /// Estações pertencentes a uma ou mais Unidades Organizacionais (DNs).
    OUs(Vec<String>),
    /// Hostnames específicos.
    Hosts(Vec<String>),
    /// Equipe / grupo de usuários ou estações.
    Team {
        team_id: String,
        team_name: String,
        members: Vec<String>,
    },
}

impl TargetScope {
    pub fn label(&self) -> String {
        match self {
            TargetScope::All => "Todas as estações".to_string(),
            TargetScope::OUs(ous) => format!("{} OU(s) selecionada(s)", ous.len()),
            TargetScope::Hosts(hosts) => format!("{} máquina(s) selecionada(s)", hosts.len()),
            TargetScope::Team { team_name, members, .. } => {
                format!("Equipe: {} ({} membros)", team_name, members.len())
            }
        }
    }
}

/// Equipe (grupo de usuários do AD / estações) montada no painel Admin.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TeamInfo {
    pub id: String,
    pub name: String,
    pub members: Vec<String>,
    pub created_at: DateTime<Utc>,
}

/// Dados de uma notificação corporativa.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotificationPayload {
    pub id: String,
    pub title: String,
    pub message: String,
    /// Imagem opcional codificada em base64 (PNG/JPEG/WebP).
    pub image_base64: Option<String>,
    pub recurrence: Recurrence,
    pub target_scope: TargetScope,
    pub created_at: DateTime<Utc>,
    pub next_run_at: Option<DateTime<Utc>>,
    pub last_sent_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
    pub active: bool,
    pub sender: String,
}

impl NotificationPayload {
    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        matches!(self.expires_at, Some(exp) if now >= exp)
    }
}

/// Requisição para criar uma nova notificação.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateNotificationRequest {
    pub title: String,
    pub message: String,
    pub image_base64: Option<String>,
    pub recurrence: Recurrence,
    pub target_scope: TargetScope,
    #[serde(default)]
    pub duration_minutes: Option<u64>,
    pub sender: String,
}

/// Unidade Organizacional obtida do Active Directory.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OuInfo {
    pub name: String,
    pub distinguished_name: String,
    pub parent_dn: Option<String>,
}

/// Usuário obtido do Active Directory.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AdUserInfo {
    pub username: String,
    pub display_name: String,
    pub department: String,
    pub distinguished_name: String,
}

/// Estação de trabalho (combinação dos dados do AD + Heartbeat em tempo real).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StationInfo {
    pub hostname: String,
    pub dns_hostname: String,
    pub ip_address: String,
    pub logged_user: String,
    #[serde(default)]
    pub user_full_name: String,
    #[serde(default)]
    pub user_department: String,
    pub ou_dn: String,
    pub ou_name: String,
    pub os: String,
    pub online: bool,
    pub last_seen: Option<DateTime<Utc>>,
}

/// Heartbeat enviado periodicamente pelo agente cliente.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientHeartbeat {
    pub hostname: String,
    pub ip_address: String,
    pub logged_user: String,
    pub domain: String,
    pub version: String,
}

/// Confirmação de leitura enviada pelo agente quando o usuário clica em "Ciente".
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AckPayload {
    pub notification_id: String,
    pub hostname: String,
    pub logged_user: String,
    pub ack_at: DateTime<Utc>,
}

/// Resumo de leitura para exibição no painel admin.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotificationAckInfo {
    pub notification_id: String,
    pub hostname: String,
    pub logged_user: String,
    pub ack_at: DateTime<Utc>,
}

/// Mensagens enviadas do Servidor para o Agente Cliente via WebSocket.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload")]
pub enum WsServerMessage {
    Notify(NotificationPayload),
    Ping,
}

/// Mensagens enviadas do Agente Cliente para o Servidor via WebSocket.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload")]
pub enum WsClientMessage {
    Heartbeat(ClientHeartbeat),
    Ack(AckPayload),
    Pong,
}
