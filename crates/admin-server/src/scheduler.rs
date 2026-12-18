use crate::ad;
use crate::state::AppState;
use chrono::Utc;
use shared::models::{NotificationPayload, StationInfo, TargetScope, WsServerMessage};
use std::collections::HashSet;
use tracing::{info, warn};

/// Sincroniza OUs e Computadores com o Active Directory.
pub async fn sync_active_directory(state: &AppState) -> anyhow::Result<(usize, usize)> {
    let ad_cfg = { state.config.read().await.active_directory.clone() };
    let result = match ad::fetch_ad_directory(&ad_cfg).await {
        Ok(r) => r,
        Err(e) => {
            *state.last_ad_error.write().await = Some(format!("{:#}", e));
            return Err(e);
        }
    };
    let ou_count = result.ous.len();
    let st_count = result.stations.len();

    {
        let mut db = state
            .db
            .lock()
            .map_err(|_| anyhow::anyhow!("Mutex do banco envenenado"))?;
        db.upsert_ous(&result.ous)?;
        db.upsert_ad_stations(&result.stations)?;
        db.upsert_ad_users(&result.users)?;
    }

    let now_str = Utc::now().format("%d/%m/%Y %H:%M:%S").to_string();
    *state.last_ad_sync.write().await = Some(now_str);
    *state.last_ad_error.write().await = None;

    Ok((ou_count, st_count))
}

/// Verifica se uma estação pertence ao TargetScope especificado.
fn station_matches_scope(station: &StationInfo, scope: &TargetScope) -> bool {
    match scope {
        TargetScope::All => true,
        TargetScope::Hosts(hosts) => hosts
            .iter()
            .any(|h| h.eq_ignore_ascii_case(&station.hostname)),
        TargetScope::OUs(ous) => {
            let st_ou_lower = station.ou_dn.to_lowercase();
            ous.iter().any(|ou| {
                let target_lower = ou.to_lowercase();
                st_ou_lower == target_lower || st_ou_lower.ends_with(&format!(",{}", target_lower))
            })
        }
        TargetScope::Team { members, .. } => members.iter().any(|m| {
            (!station.logged_user.is_empty() && m.eq_ignore_ascii_case(&station.logged_user))
                || m.eq_ignore_ascii_case(&station.hostname)
        }),
    }
}

/// Dispara uma notificação para as estações alvo (envia em tempo real às online e enfileira às offline).
pub async fn send_notification_to_targets(state: &AppState, notif: &NotificationPayload) {
    if notif.is_expired(Utc::now()) {
        info!("Notificação '{}' ({}) expirada — envio ignorado.", notif.title, notif.id);
        return;
    }
    let online_hosts = state.online_hostnames().await;
    let stations = {
        let Ok(db) = state.db.lock() else { return };
        db.list_stations(&online_hosts).unwrap_or_default()
    };

    let mut target_hosts: HashSet<String> = HashSet::new();
    for st in &stations {
        if station_matches_scope(st, &notif.target_scope) {
            target_hosts.insert(st.hostname.to_uppercase());
        }
    }
    if matches!(notif.target_scope, TargetScope::All) {
        target_hosts.extend(online_hosts);
    }

    // Se o escopo for Hosts explícitos e algum ainda não estiver na tabela stations, inclui mesmo assim
    if let TargetScope::Hosts(hosts) = &notif.target_scope {
        for h in hosts {
            target_hosts.insert(h.to_uppercase());
        }
    }

    let clients_guard = state.clients.read().await;
    let mut sent_online = 0usize;
    let mut queued_offline = 0usize;

    for host in &target_hosts {
        if let Some(tx) = clients_guard.get(host) {
            if tx.send(WsServerMessage::Notify(notif.clone())).is_ok() {
                sent_online += 1;
                continue;
            }
        }
        // Estação offline: enfileira para entrega quando reconectar (apenas se for envio único ou ativo)
        if let Ok(db) = state.db.lock() {
            if db.queue_pending_delivery(&notif.id, host).is_ok() {
                queued_offline += 1;
            }
        }
    }

    info!(
        "Notificação '{}' ({}) disparada: {} online, {} em fila offline",
        notif.title, notif.id, sent_online, queued_offline
    );
}

/// Loop em background do agendador de notificações e sincronização periódica do AD.
pub fn spawn_background_tasks(state: AppState) {
    // Task 1: Sincronização AD periódica
    let ad_state = state.clone();
    tokio::spawn(async move {
        loop {
            let interval_secs = {
                ad_state
                    .config
                    .read()
                    .await
                    .active_directory
                    .sync_interval_secs
                    .max(30)
            };
            if let Err(e) = sync_active_directory(&ad_state).await {
                ad::log_ad_warning(&e);
            }
            tokio::time::sleep(std::time::Duration::from_secs(interval_secs)).await;
        }
    });

    // Task 2: Loop do agendador de notificações (verifica a cada 5 segundos)
    let sched_state = state;
    tokio::spawn(async move {
        loop {
            let now = Utc::now();
            let due_list = {
                if let Ok(db) = sched_state.db.lock() {
                    db.due_notifications(now).unwrap_or_default()
                } else {
                    Vec::new()
                }
            };

            for notif in due_list {
                if notif.is_expired(now) {
                    if let Ok(db) = sched_state.db.lock() {
                        let _ = db.update_notification_schedule(
                            &notif.id,
                            notif.last_sent_at.unwrap_or(now),
                            None,
                            false,
                        );
                    }
                    continue;
                }

                send_notification_to_targets(&sched_state, &notif).await;
                let mut next_run = notif.recurrence.next_run(now);
                if let Some(nr) = next_run {
                    if notif.is_expired(nr) {
                        next_run = None;
                    }
                }
                let still_active = next_run.is_some();
                if let Ok(db) = sched_state.db.lock() {
                    if let Err(e) = db.update_notification_schedule(&notif.id, now, next_run, still_active) {
                        warn!("Erro ao atualizar agendamento de {}: {}", notif.id, e);
                    }
                }
            }

            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        }
    });
}
