use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection};
use shared::models::{
    AckPayload, AdUserInfo, ClientHeartbeat, NotificationAckInfo, NotificationPayload, OuInfo,
    Recurrence, StationInfo, TargetScope, TeamInfo,
};
use std::path::Path;

pub struct Database {
    conn: Connection,
}

impl Database {
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        let conn = Connection::open(path.as_ref())
            .with_context(|| format!("Falha ao abrir banco SQLite {:?}", path.as_ref()))?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            CREATE TABLE IF NOT EXISTS ous (
                distinguished_name TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                parent_dn TEXT
            );
            CREATE TABLE IF NOT EXISTS stations (
                hostname TEXT PRIMARY KEY,
                dns_hostname TEXT NOT NULL DEFAULT '',
                ip_address TEXT NOT NULL DEFAULT '',
                logged_user TEXT NOT NULL DEFAULT '',
                ou_dn TEXT NOT NULL DEFAULT '',
                ou_name TEXT NOT NULL DEFAULT '',
                os TEXT NOT NULL DEFAULT '',
                last_seen TEXT
            );
            CREATE TABLE IF NOT EXISTS notifications (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                message TEXT NOT NULL,
                image_base64 TEXT,
                recurrence_json TEXT NOT NULL,
                target_scope_json TEXT NOT NULL,
                created_at TEXT NOT NULL,
                next_run_at TEXT,
                last_sent_at TEXT,
                expires_at TEXT,
                active INTEGER NOT NULL DEFAULT 1,
                sender TEXT NOT NULL DEFAULT 'Admin'
            );
            CREATE TABLE IF NOT EXISTS acks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                notification_id TEXT NOT NULL,
                hostname TEXT NOT NULL,
                logged_user TEXT NOT NULL,
                ack_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS pending_deliveries (
                notification_id TEXT NOT NULL,
                hostname TEXT NOT NULL,
                queued_at TEXT NOT NULL,
                PRIMARY KEY (notification_id, hostname)
            );
            CREATE TABLE IF NOT EXISTS ad_users (
                username TEXT PRIMARY KEY,
                display_name TEXT NOT NULL DEFAULT '',
                department TEXT NOT NULL DEFAULT '',
                distinguished_name TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS teams (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                members_json TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            ",
        )?;
        // Migração segura para bancos existentes sem a coluna expires_at
        let _ = self
            .conn
            .execute("ALTER TABLE notifications ADD COLUMN expires_at TEXT", []);
        Ok(())
    }

    pub fn upsert_ous(&mut self, ous: &[OuInfo]) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM ous", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO ous (distinguished_name, name, parent_dn) VALUES (?1, ?2, ?3)",
            )?;
            for ou in ous {
                stmt.execute(params![ou.distinguished_name, ou.name, ou.parent_dn])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn list_ous(&self) -> Result<Vec<OuInfo>> {
        let mut stmt = self
            .conn
            .prepare("SELECT name, distinguished_name, parent_dn FROM ous ORDER BY name ASC")?;
        let rows = stmt.query_map([], |row| {
            Ok(OuInfo {
                name: row.get(0)?,
                distinguished_name: row.get(1)?,
                parent_dn: row.get(2)?,
            })
        })?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    /// Atualiza ou insere estações vindas do AD preservando usuário logado e last_seen.
    pub fn upsert_ad_stations(&mut self, stations: &[StationInfo]) -> Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO stations (hostname, dns_hostname, ip_address, logged_user, ou_dn, ou_name, os, last_seen)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL)
                 ON CONFLICT(hostname) DO UPDATE SET
                   dns_hostname = excluded.dns_hostname,
                   ip_address = CASE WHEN excluded.ip_address != '' THEN excluded.ip_address ELSE stations.ip_address END,
                   ou_dn = excluded.ou_dn,
                   ou_name = excluded.ou_name,
                   os = excluded.os",
            )?;
            for st in stations {
                stmt.execute(params![
                    st.hostname.to_uppercase(),
                    st.dns_hostname,
                    st.ip_address,
                    st.logged_user,
                    st.ou_dn,
                    st.ou_name,
                    st.os,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn record_heartbeat(&self, hb: &ClientHeartbeat) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let host = hb.hostname.to_uppercase();
        self.conn.execute(
            "INSERT INTO stations (hostname, dns_hostname, ip_address, logged_user, ou_dn, ou_name, os, last_seen)
             VALUES (?1, '', ?2, ?3, '', 'Estação Local', 'Windows', ?4)
             ON CONFLICT(hostname) DO UPDATE SET
               ip_address = excluded.ip_address,
               logged_user = excluded.logged_user,
               last_seen = excluded.last_seen",
            params![host, hb.ip_address, hb.logged_user, now],
        )?;
        Ok(())
    }

    pub fn upsert_ad_users(&mut self, users: &[AdUserInfo]) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM ad_users", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO ad_users (username, display_name, department, distinguished_name) VALUES (?1, ?2, ?3, ?4)",
            )?;
            for u in users {
                stmt.execute(params![
                    u.username.to_lowercase(),
                    u.display_name,
                    u.department,
                    u.distinguished_name
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn upsert_team(&self, team: &TeamInfo) -> Result<()> {
        let members_json = serde_json::to_string(&team.members)?;
        self.conn.execute(
            "INSERT INTO teams (id, name, members_json, created_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, members_json = excluded.members_json",
            params![team.id, team.name, members_json, team.created_at.to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn list_teams(&self) -> Result<Vec<TeamInfo>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, members_json, created_at FROM teams ORDER BY name ASC")?;
        let rows = stmt.query_map([], |row| {
            let members_json: String = row.get(2)?;
            let created_str: String = row.get(3)?;
            let members: Vec<String> = serde_json::from_str(&members_json).unwrap_or_default();
            let created_at = DateTime::parse_from_rfc3339(&created_str)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            Ok(TeamInfo {
                id: row.get(0)?,
                name: row.get(1)?,
                members,
                created_at,
            })
        })?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn delete_team(&self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM teams WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn list_ad_users(&self) -> Result<Vec<AdUserInfo>> {
        let mut stmt = self.conn.prepare(
            "SELECT username, display_name, department, distinguished_name FROM ad_users ORDER BY display_name ASC, username ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(AdUserInfo {
                username: row.get(0)?,
                display_name: row.get(1)?,
                department: row.get(2)?,
                distinguished_name: row.get(3)?,
            })
        })?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn list_stations(&self, online_hosts: &std::collections::HashSet<String>) -> Result<Vec<StationInfo>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.hostname, s.dns_hostname, s.ip_address, s.logged_user,
                    COALESCE(u.display_name, ''), COALESCE(u.department, ''),
                    s.ou_dn, s.ou_name, s.os, s.last_seen
             FROM stations s
             LEFT JOIN ad_users u ON LOWER(u.username) = LOWER(s.logged_user)
             ORDER BY s.hostname ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let hostname: String = row.get(0)?;
            let last_seen_str: Option<String> = row.get(9)?;
            let last_seen = last_seen_str
                .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
                .map(|dt| dt.with_timezone(&Utc));
            let online = online_hosts.contains(&hostname.to_uppercase());
            Ok(StationInfo {
                hostname,
                dns_hostname: row.get(1)?,
                ip_address: row.get(2)?,
                logged_user: row.get(3)?,
                user_full_name: row.get(4)?,
                user_department: row.get(5)?,
                ou_dn: row.get(6)?,
                ou_name: row.get(7)?,
                os: row.get(8)?,
                online,
                last_seen,
            })
        })?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        // Ordena primeiro as estações online e com usuário conectado
        list.sort_by(|a, b| {
            b.online
                .cmp(&a.online)
                .then_with(|| (!b.logged_user.is_empty()).cmp(&!a.logged_user.is_empty()))
                .then_with(|| a.hostname.cmp(&b.hostname))
        });
        Ok(list)
    }

    pub fn insert_notification(&self, n: &NotificationPayload) -> Result<()> {
        let rec_json = serde_json::to_string(&n.recurrence)?;
        let scope_json = serde_json::to_string(&n.target_scope)?;
        self.conn.execute(
            "INSERT INTO notifications (id, title, message, image_base64, recurrence_json, target_scope_json, created_at, next_run_at, last_sent_at, expires_at, active, sender)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                n.id,
                n.title,
                n.message,
                n.image_base64,
                rec_json,
                scope_json,
                n.created_at.to_rfc3339(),
                n.next_run_at.map(|d| d.to_rfc3339()),
                n.last_sent_at.map(|d| d.to_rfc3339()),
                n.expires_at.map(|d| d.to_rfc3339()),
                if n.active { 1 } else { 0 },
                n.sender,
            ],
        )?;
        Ok(())
    }

    pub fn list_notifications(&self) -> Result<Vec<NotificationPayload>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, message, image_base64, recurrence_json, target_scope_json, created_at, next_run_at, last_sent_at, expires_at, active, sender
             FROM notifications ORDER BY created_at DESC LIMIT 200",
        )?;
        let rows = stmt.query_map([], Self::map_notification_row)?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn due_notifications(&self, now: DateTime<Utc>) -> Result<Vec<NotificationPayload>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, message, image_base64, recurrence_json, target_scope_json, created_at, next_run_at, last_sent_at, expires_at, active, sender
             FROM notifications WHERE active = 1 AND next_run_at IS NOT NULL",
        )?;
        let rows = stmt.query_map([], Self::map_notification_row)?;
        let mut due = Vec::new();
        for r in rows {
            let n = r?;
            if let Some(next) = n.next_run_at {
                if next <= now {
                    due.push(n);
                }
            }
        }
        Ok(due)
    }

    pub fn update_notification_schedule(
        &self,
        id: &str,
        last_sent_at: DateTime<Utc>,
        next_run_at: Option<DateTime<Utc>>,
        active: bool,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE notifications SET last_sent_at = ?1, next_run_at = ?2, active = ?3 WHERE id = ?4",
            params![
                last_sent_at.to_rfc3339(),
                next_run_at.map(|d| d.to_rfc3339()),
                if active { 1 } else { 0 },
                id
            ],
        )?;
        Ok(())
    }

    pub fn set_notification_active(&self, id: &str, active: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE notifications SET active = ?1 WHERE id = ?2",
            params![if active { 1 } else { 0 }, id],
        )?;
        Ok(())
    }

    pub fn delete_notification(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM pending_deliveries WHERE notification_id = ?1", params![id])?;
        self.conn
            .execute("DELETE FROM acks WHERE notification_id = ?1", params![id])?;
        self.conn
            .execute("DELETE FROM notifications WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn queue_pending_delivery(&self, notification_id: &str, hostname: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO pending_deliveries (notification_id, hostname, queued_at) VALUES (?1, ?2, ?3)",
            params![notification_id, hostname.to_uppercase(), Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn take_pending_deliveries(&self, hostname: &str) -> Result<Vec<NotificationPayload>> {
        let host = hostname.to_uppercase();
        let now = Utc::now();
        let mut stmt = self.conn.prepare(
            "SELECT n.id, n.title, n.message, n.image_base64, n.recurrence_json, n.target_scope_json, n.created_at, n.next_run_at, n.last_sent_at, n.expires_at, n.active, n.sender
             FROM pending_deliveries p
             JOIN notifications n ON n.id = p.notification_id
             WHERE p.hostname = ?1",
        )?;
        let rows = stmt.query_map(params![host], Self::map_notification_row)?;
        let mut list = Vec::new();
        for r in rows {
            let n = r?;
            if !n.is_expired(now) {
                list.push(n);
            }
        }
        self.conn
            .execute("DELETE FROM pending_deliveries WHERE hostname = ?1", params![host])?;
        Ok(list)
    }

    pub fn record_ack(&self, ack: &AckPayload) -> Result<()> {
        self.conn.execute(
            "INSERT INTO acks (notification_id, hostname, logged_user, ack_at) VALUES (?1, ?2, ?3, ?4)",
            params![
                ack.notification_id,
                ack.hostname.to_uppercase(),
                ack.logged_user,
                ack.ack_at.to_rfc3339()
            ],
        )?;
        Ok(())
    }

    pub fn list_acks(&self, notification_id: Option<&str>) -> Result<Vec<NotificationAckInfo>> {
        let mut list = Vec::new();
        if let Some(nid) = notification_id {
            let mut stmt = self.conn.prepare(
                "SELECT notification_id, hostname, logged_user, ack_at FROM acks WHERE notification_id = ?1 ORDER BY ack_at DESC LIMIT 200",
            )?;
            let rows = stmt.query_map(params![nid], Self::map_ack_row)?;
            for r in rows {
                list.push(r?);
            }
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT notification_id, hostname, logged_user, ack_at FROM acks ORDER BY ack_at DESC LIMIT 200",
            )?;
            let rows = stmt.query_map([], Self::map_ack_row)?;
            for r in rows {
                list.push(r?);
            }
        }
        Ok(list)
    }

    fn map_ack_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<NotificationAckInfo> {
        let ack_str: String = row.get(3)?;
        let ack_at = DateTime::parse_from_rfc3339(&ack_str)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());
        Ok(NotificationAckInfo {
            notification_id: row.get(0)?,
            hostname: row.get(1)?,
            logged_user: row.get(2)?,
            ack_at,
        })
    }

    fn map_notification_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<NotificationPayload> {
        let rec_json: String = row.get(4)?;
        let scope_json: String = row.get(5)?;
        let created_str: String = row.get(6)?;
        let next_str: Option<String> = row.get(7)?;
        let last_str: Option<String> = row.get(8)?;
        let exp_str: Option<String> = row.get(9)?;
        let active_int: i64 = row.get(10)?;

        let recurrence: Recurrence =
            serde_json::from_str(&rec_json).unwrap_or(Recurrence::Once);
        let target_scope: TargetScope =
            serde_json::from_str(&scope_json).unwrap_or(TargetScope::All);

        let created_at = DateTime::parse_from_rfc3339(&created_str)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());
        let next_run_at = next_str
            .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
            .map(|d| d.with_timezone(&Utc));
        let last_sent_at = last_str
            .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
            .map(|d| d.with_timezone(&Utc));
        let expires_at = exp_str
            .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
            .map(|d| d.with_timezone(&Utc));

        Ok(NotificationPayload {
            id: row.get(0)?,
            title: row.get(1)?,
            message: row.get(2)?,
            image_base64: row.get(3)?,
            recurrence,
            target_scope,
            created_at,
            next_run_at,
            last_sent_at,
            expires_at,
            active: active_int != 0,
            sender: row.get(11)?,
        })
    }
}
