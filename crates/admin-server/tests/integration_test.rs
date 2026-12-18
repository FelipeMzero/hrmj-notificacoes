use admin_server::ad::fetch_ad_directory;
use admin_server::config::AppConfig;
use admin_server::db::Database;
use admin_server::server::{create_and_dispatch_notification, start_server};
use chrono::{Duration, Utc};
use futures_util::{SinkExt, StreamExt};
use shared::models::{
    AckPayload, AdUserInfo, ClientHeartbeat, CreateNotificationRequest, OuInfo, Recurrence,
    StationInfo, TargetScope, WsClientMessage, WsServerMessage,
};
use std::collections::HashSet;
use tokio_tungstenite::tungstenite::Message;

#[test]
fn test_recurrence_calculations() {
    let now = Utc::now();
    assert_eq!(Recurrence::Once.next_run(now), None);
    assert_eq!(Recurrence::Hourly.next_run(now), Some(now + Duration::hours(1)));
    assert_eq!(Recurrence::Daily.next_run(now), Some(now + Duration::days(1)));
    assert_eq!(Recurrence::Weekly.next_run(now), Some(now + Duration::weeks(1)));
    assert_eq!(
        Recurrence::CustomMinutes(15).next_run(now),
        Some(now + Duration::minutes(15))
    );
}

#[test]
fn test_sqlite_persistence_and_pending_deliveries() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("test.db");
    let mut db = Database::open(&db_path).unwrap();

    db.upsert_ous(&[OuInfo {
        name: "TI".to_string(),
        distinguished_name: "OU=TI,OU=ADM,DC=hrmj,DC=pa,DC=org".to_string(),
        parent_dn: Some("OU=ADM,DC=hrmj,DC=pa,DC=org".to_string()),
    }])
    .unwrap();

    db.upsert_ad_users(&[AdUserInfo {
        username: "felipe.monteiro".to_string(),
        display_name: "Felipe Monteiro".to_string(),
        department: "TI".to_string(),
        distinguished_name: "CN=Felipe Monteiro,OU=TI,DC=hrmj,DC=pa,DC=org".to_string(),
    }])
    .unwrap();

    db.upsert_ad_stations(&[StationInfo {
        hostname: "SUPORTE-01".to_string(),
        dns_hostname: "SUPORTE-01.hrmj.pa.org".to_string(),
        ip_address: "10.0.0.15".to_string(),
        logged_user: String::new(),
        user_full_name: String::new(),
        user_department: String::new(),
        ou_dn: "OU=TI,OU=ADM,DC=hrmj,DC=pa,DC=org".to_string(),
        ou_name: "TI".to_string(),
        os: "Windows 11 Pro".to_string(),
        online: false,
        last_seen: None,
    }])
    .unwrap();

    db.record_heartbeat(&ClientHeartbeat {
        hostname: "SUPORTE-01".to_string(),
        ip_address: "10.0.0.15".to_string(),
        logged_user: "felipe.monteiro".to_string(),
        domain: "HRMJ".to_string(),
        version: "0.0.6".to_string(),
    })
    .unwrap();

    let mut online = HashSet::new();
    online.insert("SUPORTE-01".to_string());
    let stations = db.list_stations(&online).unwrap();
    assert_eq!(stations.len(), 1);
    assert_eq!(stations[0].logged_user, "felipe.monteiro");
    assert_eq!(stations[0].user_full_name, "Felipe Monteiro");
    assert_eq!(stations[0].user_department, "TI");
    assert_eq!(stations[0].ou_name, "TI");
    assert!(stations[0].online);
}

#[tokio::test]
#[ignore = "Requer rede interna HRMJ para acessar HRMJSER004.hrmj.pa.org"]
async fn test_active_directory_real_ldap_query() {
    let cfg_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("config.toml");
    let cfg = AppConfig::load_from_file(&cfg_path).expect("config.toml deve existir");
    let res = fetch_ad_directory(&cfg.active_directory)
        .await
        .expect("Consulta LDAP ao AD deve ter sucesso");

    assert!(!res.ous.is_empty(), "Deve retornar OUs do AD");
    assert!(!res.stations.is_empty(), "Deve retornar estações do AD");
    assert!(!res.users.is_empty(), "Deve retornar usuários ativos do AD");
}

#[tokio::test]
async fn test_end_to_end_websocket_dispatch_and_ack() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("e2e.db");

    let cfg = AppConfig {
        server: admin_server::config::ServerConfig {
            listen_addr: "127.0.0.1:18089".to_string(),
            database_path: db_path.to_string_lossy().to_string(),
        },
        active_directory: admin_server::config::AdConfig {
            ldap_url: "ldap://127.0.0.1:389".to_string(),
            base_dn: "DC=hrmj,DC=pa,DC=org".to_string(),
            username: "test".to_string(),
            password: "test".to_string(),
            sync_interval_secs: 3600,
        },
    };

    let state = start_server(cfg).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;

    let (ws, _) = tokio_tungstenite::connect_async("ws://127.0.0.1:18089/ws")
        .await
        .expect("Cliente WS deve conectar");
    let (mut write, mut read) = ws.split();

    let hb = WsClientMessage::Heartbeat(ClientHeartbeat {
        hostname: "ESTACAO-TESTE-01".to_string(),
        ip_address: "192.168.10.50".to_string(),
        logged_user: "joao.silva".to_string(),
        domain: "HRMJ".to_string(),
        version: "0.1.0".to_string(),
    });
    write
        .send(Message::Text(serde_json::to_string(&hb).unwrap()))
        .await
        .unwrap();

    tokio::time::sleep(std::time::Duration::from_millis(150)).await;

    // Dispara notificação para a estação conectada
    let created = create_and_dispatch_notification(
        &state,
        CreateNotificationRequest {
            title: "Aviso Teste E2E".to_string(),
            message: "Reinicialização às 18h.".to_string(),
            image_base64: None,
            recurrence: Recurrence::Hourly,
            target_scope: TargetScope::Hosts(vec!["ESTACAO-TESTE-01".to_string()]),
            duration_minutes: Some(60),
            sender: "TI".to_string(),
        },
    )
    .await
    .unwrap();

    // Cliente deve receber a notificação em tempo real
    let msg = tokio::time::timeout(std::time::Duration::from_secs(3), read.next())
        .await
        .expect("Timeout esperando notificação")
        .unwrap()
        .unwrap();

    let Message::Text(txt) = msg else {
        panic!("Esperado texto WebSocket");
    };
    let srv_msg: WsServerMessage = serde_json::from_str(&txt).unwrap();
    let WsServerMessage::Notify(received) = srv_msg else {
        panic!("Esperado Notify");
    };
    assert_eq!(received.id, created.id);
    assert_eq!(received.title, "Aviso Teste E2E");

    // Cliente envia Ack
    let ack = WsClientMessage::Ack(AckPayload {
        notification_id: received.id.clone(),
        hostname: "ESTACAO-TESTE-01".to_string(),
        logged_user: "joao.silva".to_string(),
        ack_at: Utc::now(),
    });
    write
        .send(Message::Text(serde_json::to_string(&ack).unwrap()))
        .await
        .unwrap();

    tokio::time::sleep(std::time::Duration::from_millis(150)).await;

    let acks = state.db.lock().unwrap().list_acks(Some(&received.id)).unwrap();
    assert_eq!(acks.len(), 1);
    assert_eq!(acks[0].hostname, "ESTACAO-TESTE-01");
    assert_eq!(acks[0].logged_user, "joao.silva");
}
