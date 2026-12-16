#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use chrono::{Local, Utc};
use eframe::egui;
use egui::{Color32, RichText, Rounding, TextureHandle, Vec2, ViewportCommand, WindowLevel};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use shared::models::{
    AckPayload, ClientHeartbeat, NotificationPayload, WsClientMessage, WsServerMessage,
};
use shared::ui_theme::{
    colors, heading_text, load_texture_from_base64, load_texture_from_bytes, setup_outfit_theme,
    subheading_text, LOGO_HRMJ, LOGO_IMS,
};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tracing::{info, warn};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, TrayIconBuilder};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ClientConfig {
    server_url: String,
    heartbeat_interval_secs: u64,
}

fn client_data_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let dir = PathBuf::from(local).join("HRMJ").join("NotificacoesCliente");
        let _ = std::fs::create_dir_all(&dir);
        return dir;
    }
    PathBuf::from(".")
}

fn resolve_client_config_path() -> PathBuf {
    if let Some(arg) = std::env::args().nth(1) {
        if arg != "--status" {
            return PathBuf::from(arg);
        }
    }
    let user_cfg = client_data_dir().join("client-config.toml");
    if user_cfg.exists() {
        return user_cfg;
    }
    let cwd = PathBuf::from("client-config.toml");
    if cwd.exists() {
        return cwd;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let beside_exe = parent.join("client-config.toml");
            if beside_exe.exists() {
                return beside_exe;
            }
        }
    }
    user_cfg
}

impl ClientConfig {
    fn load(path: &PathBuf) -> Self {
        if let Ok(content) = std::fs::read_to_string(path) {
            if let Ok(cfg) = toml::from_str::<ClientConfig>(&content) {
                return cfg;
            }
        }
        Self {
            server_url: "ws://127.0.0.1:8080/ws".to_string(),
            heartbeat_interval_secs: 15,
        }
    }
}

fn current_heartbeat() -> ClientHeartbeat {
    let hostname = std::env::var("COMPUTERNAME")
        .unwrap_or_else(|_| "ESTACAO-DESCONHECIDA".to_string())
        .to_uppercase();
    let logged_user = std::env::var("USERNAME").unwrap_or_else(|_| "Desconhecido".to_string());
    let domain = std::env::var("USERDOMAIN").unwrap_or_else(|_| "HRMJ".to_string());
    let ip_address = local_ip_address::local_ip()
        .map(|ip| ip.to_string())
        .unwrap_or_else(|_| "127.0.0.1".to_string());

    ClientHeartbeat {
        hostname,
        ip_address,
        logged_user,
        domain,
        version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

fn load_tray_icon() -> Option<Icon> {
    let img = image::load_from_memory(LOGO_HRMJ).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    Icon::from_rgba(img.into_raw(), w, h).ok()
}

struct PopupApp {
    queue: Arc<Mutex<VecDeque<NotificationPayload>>>,
    ack_tx: mpsc::UnboundedSender<WsClientMessage>,
    egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
    should_exit: Arc<Mutex<bool>>,

    current: Option<NotificationPayload>,
    current_image: Option<TextureHandle>,
    logo_hrmj: Option<TextureHandle>,
    logo_ims: Option<TextureHandle>,
    logos_loaded: bool,
    is_visible: bool,
}

impl PopupApp {
    fn new(
        queue: Arc<Mutex<VecDeque<NotificationPayload>>>,
        ack_tx: mpsc::UnboundedSender<WsClientMessage>,
        egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
        should_exit: Arc<Mutex<bool>>,
    ) -> Self {
        Self {
            queue,
            ack_tx,
            egui_ctx_slot,
            should_exit,
            current: None,
            current_image: None,
            logo_hrmj: None,
            logo_ims: None,
            logos_loaded: false,
            is_visible: false,
        }
    }

    fn load_next_from_queue(&mut self, ctx: &egui::Context) {
        let next = self.queue.lock().ok().and_then(|mut q| q.pop_front());
        if let Some(notif) = next {
            self.current_image = notif
                .image_base64
                .as_deref()
                .and_then(|b64| load_texture_from_base64(ctx, &format!("notif_{}", notif.id), b64));
            self.current = Some(notif);
            if !self.is_visible {
                let popup_w = 540.0_f32;
                let popup_h = 440.0_f32;
                if let Some(monitor) = ctx.input(|i| i.viewport().monitor_size) {
                    let x = ((monitor.x - popup_w) * 0.5).max(0.0);
                    let y = ((monitor.y - popup_h) * 0.5).max(0.0);
                    ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(x, y)));
                }
                ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
                self.is_visible = true;
            }
        } else {
            self.current = None;
            self.current_image = None;
            if self.is_visible {
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                self.is_visible = false;
            }
        }
    }

    fn acknowledge_and_close(&mut self, ctx: &egui::Context, notif_id: &str) {
        let hb = current_heartbeat();
        let ack = AckPayload {
            notification_id: notif_id.to_string(),
            hostname: hb.hostname,
            logged_user: hb.logged_user,
            ack_at: Utc::now(),
        };
        let _ = self.ack_tx.send(WsClientMessage::Ack(ack));
        self.current = None;
        self.load_next_from_queue(ctx);
    }
}

impl eframe::App for PopupApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Ok(mut slot) = self.egui_ctx_slot.lock() {
            if slot.is_none() {
                *slot = Some(ctx.clone());
            }
        }

        if self.should_exit.lock().map(|g| *g).unwrap_or(false) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        // Se o usuário fechar a janela pelo botão do SO, apenas oculta e registra ciência
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if let Some(n) = self.current.clone() {
                self.acknowledge_and_close(ctx, &n.id);
            } else {
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                self.is_visible = false;
            }
            return;
        }

        if !self.logos_loaded {
            self.logo_hrmj = load_texture_from_bytes(ctx, "popup_hrmj", LOGO_HRMJ);
            self.logo_ims = load_texture_from_bytes(ctx, "popup_ims", LOGO_IMS);
            self.logos_loaded = true;
        }

        if self.current.is_none() {
            self.load_next_from_queue(ctx);
        }

        ctx.request_repaint_after(std::time::Duration::from_millis(500));

        let Some(notif) = self.current.clone() else {
            return;
        };

        // Barra superior do Popup com logos
        egui::TopBottomPanel::top("popup_header")
            .frame(
                egui::Frame::none()
                    .fill(colors::BG_CARD)
                    .inner_margin(egui::Margin::symmetric(18.0, 12.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(tex) = &self.logo_hrmj {
                        ui.add(egui::Image::new(tex).max_height(32.0).maintain_aspect_ratio(true));
                        ui.add_space(8.0);
                    }
                    if let Some(tex) = &self.logo_ims {
                        ui.add(egui::Image::new(tex).max_height(32.0).maintain_aspect_ratio(true));
                        ui.add_space(12.0);
                    }
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("COMUNICADO INTERNO")
                                .size(11.5)
                                .color(colors::ACCENT),
                        );
                        ui.label(heading_text(&notif.title, 18.0));
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                        let close_btn = egui::Button::new(
                            RichText::new("  ✕  ")
                                .size(15.0)
                                .color(colors::TEXT_PRIMARY),
                        )
                        .fill(Color32::from_rgb(237, 235, 233))
                        .rounding(Rounding::same(6.0));
                        if ui.add(close_btn).on_hover_text("Fechar notificação").clicked() {
                            self.acknowledge_and_close(ctx, &notif.id);
                        }
                    });
                });
            });

        // Rodapé do Popup com botão "Ciente / Fechar"
        egui::TopBottomPanel::bottom("popup_footer")
            .frame(
                egui::Frame::none()
                    .fill(colors::BG_CARD)
                    .inner_margin(egui::Margin::symmetric(18.0, 10.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let sent_time = notif
                        .last_sent_at
                        .unwrap_or(notif.created_at)
                        .with_timezone(&Local)
                        .format("%d/%m/%Y %H:%M")
                        .to_string();
                    ui.label(
                        RichText::new(format!("Enviado por {} em {}", notif.sender, sent_time))
                            .size(12.0)
                            .color(colors::TEXT_MUTED),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn = egui::Button::new(
                            RichText::new("  Ciente / Fechar  ")
                                .size(14.0)
                                .color(Color32::WHITE),
                        )
                        .fill(colors::ACCENT)
                        .rounding(Rounding::same(6.0))
                        .min_size(Vec2::new(140.0, 32.0));

                        if ui.add(btn).clicked() {
                            self.acknowledge_and_close(ctx, &notif.id);
                        }
                    });
                });
            });

        // Corpo da mensagem e foto opcional
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(colors::BG_PRIMARY)
                    .inner_margin(egui::Margin::same(18.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.label(subheading_text(&notif.title, 16.0));
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(&notif.message)
                            .size(14.5)
                            .color(colors::TEXT_PRIMARY),
                    );
                    if let Some(tex) = &self.current_image {
                        ui.add_space(12.0);
                        ui.centered_and_justified(|ui| {
                            ui.add(
                                egui::Image::new(tex)
                                    .max_size(Vec2::new(460.0, 260.0))
                                    .maintain_aspect_ratio(true)
                                    .rounding(Rounding::same(8.0)),
                            );
                        });
                    }
                });
            });
    }
}

fn spawn_ws_client(
    cfg: ClientConfig,
    queue: Arc<Mutex<VecDeque<NotificationPayload>>>,
    mut ack_rx: mpsc::UnboundedReceiver<WsClientMessage>,
    connected: Arc<Mutex<bool>>,
    egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
) {
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        rt.block_on(async move {
            loop {
                info!("Conectando ao servidor {}", cfg.server_url);
                match tokio_tungstenite::connect_async(&cfg.server_url).await {
                    Ok((ws_stream, _)) => {
                        info!("Conectado ao servidor de notificações!");
                        if let Ok(mut c) = connected.lock() {
                            *c = true;
                        }
                        let (mut write, mut read) = ws_stream.split();

                        // Envia heartbeat inicial
                        let hb_msg = WsClientMessage::Heartbeat(current_heartbeat());
                        if let Ok(txt) = serde_json::to_string(&hb_msg) {
                            let _ = write.send(Message::Text(txt)).await;
                        }

                        let mut hb_interval = tokio::time::interval(
                            std::time::Duration::from_secs(cfg.heartbeat_interval_secs.max(5)),
                        );

                        loop {
                            tokio::select! {
                                _ = hb_interval.tick() => {
                                    let hb = WsClientMessage::Heartbeat(current_heartbeat());
                                    if let Ok(txt) = serde_json::to_string(&hb) {
                                        if write.send(Message::Text(txt)).await.is_err() {
                                            break;
                                        }
                                    }
                                }
                                Some(out_msg) = ack_rx.recv() => {
                                    if let Ok(txt) = serde_json::to_string(&out_msg) {
                                        if write.send(Message::Text(txt)).await.is_err() {
                                            break;
                                        }
                                    }
                                }
                                incoming = read.next() => {
                                    match incoming {
                                        Some(Ok(Message::Text(txt))) => {
                                            if let Ok(srv_msg) = serde_json::from_str::<WsServerMessage>(&txt) {
                                                match srv_msg {
                                                    WsServerMessage::Notify(notif) => {
                                                        info!("Notificação recebida: {}", notif.title);
                                                        if let Ok(mut q) = queue.lock() {
                                                            q.push_back(notif);
                                                        }
                                                        if let Ok(slot) = egui_ctx_slot.lock() {
                                                            if let Some(ctx) = slot.as_ref() {
                                                                ctx.request_repaint();
                                                            }
                                                        }
                                                    }
                                                    WsServerMessage::Ping => {}
                                                }
                                            }
                                        }
                                        Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                    Err(e) => {
                        warn!("Falha ao conectar ao servidor ({}): {}", cfg.server_url, e);
                    }
                }
                if let Ok(mut c) = connected.lock() {
                    *c = false;
                }
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            }
        });
    });
}

fn run_client() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let cfg_path = resolve_client_config_path();
    let cfg = ClientConfig::load(&cfg_path);

    let queue = Arc::new(Mutex::new(VecDeque::new()));
    let (ack_tx, ack_rx) = mpsc::unbounded_channel();
    let connected = Arc::new(Mutex::new(false));
    let egui_ctx_slot: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
    let should_exit = Arc::new(Mutex::new(false));

    // Configura ícone na bandeja do sistema (System Tray)
    let tray_menu = Menu::new();
    let item_test = MenuItem::new("Testar Popup", true, None);
    let item_exit = MenuItem::new("Sair", true, None);
    let test_id = item_test.id().clone();
    let exit_id = item_exit.id().clone();
    let _ = tray_menu.append(&item_test);
    let _ = tray_menu.append(&item_exit);

    let _tray_icon = load_tray_icon().and_then(|icon| {
        TrayIconBuilder::new()
            .with_menu(Box::new(tray_menu))
            .with_tooltip("HRMJ / IMS - Agente de Notificações")
            .with_icon(icon)
            .build()
            .ok()
    });

    // Thread para tratar cliques no menu da bandeja
    let tray_queue = queue.clone();
    let tray_ctx = egui_ctx_slot.clone();
    let tray_exit = should_exit.clone();
    std::thread::spawn(move || {
        while let Ok(event) = MenuEvent::receiver().recv() {
            if event.id == test_id {
                let test_notif = NotificationPayload {
                    id: "test-local".to_string(),
                    title: "Teste de Notificação HRMJ".to_string(),
                    message: "O agente de notificações está ativo e funcionando corretamente nesta estação.".to_string(),
                    image_base64: None,
                    recurrence: shared::models::Recurrence::Once,
                    target_scope: shared::models::TargetScope::All,
                    created_at: Utc::now(),
                    next_run_at: None,
                    last_sent_at: Some(Utc::now()),
                    active: false,
                    sender: "Sistema".to_string(),
                };
                if let Ok(mut q) = tray_queue.lock() {
                    q.push_back(test_notif);
                }
                if let Ok(slot) = tray_ctx.lock() {
                    if let Some(ctx) = slot.as_ref() {
                        ctx.request_repaint();
                    }
                }
            } else if event.id == exit_id {
                if let Ok(mut e) = tray_exit.lock() {
                    *e = true;
                }
                if let Ok(slot) = tray_ctx.lock() {
                    if let Some(ctx) = slot.as_ref() {
                        ctx.request_repaint();
                    }
                }
                break;
            }
        }
    });

    spawn_ws_client(
        cfg,
        queue.clone(),
        ack_rx,
        connected.clone(),
        egui_ctx_slot.clone(),
    );

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([540.0, 440.0])
            .with_min_inner_size([420.0, 320.0])
            .with_visible(false)
            .with_always_on_top()
            .with_title("Comunicado Corporativo - HRMJ / IMS"),
        ..Default::default()
    };

    eframe::run_native(
        "HRMJ Notificações Cliente",
        options,
        Box::new(move |cc| {
            setup_outfit_theme(&cc.egui_ctx);
            Ok(Box::new(PopupApp::new(
                queue,
                ack_tx,
                egui_ctx_slot,
                should_exit,
            )))
        }),
    )
    .map_err(|e| anyhow::anyhow!("Erro no cliente popup: {}", e))?;

    Ok(())
}

fn main() {
    if let Err(err) = run_client() {
        let msg = format!("Falha ao iniciar Agente de Notificações:\n\n{:#}", err);
        let log_path = client_data_dir().join("error.log");
        let _ = std::fs::write(&log_path, &msg);
        rfd::MessageDialog::new()
            .set_title("Erro - Agente de Notificações HRMJ")
            .set_level(rfd::MessageLevel::Error)
            .set_description(&msg)
            .show();
        std::process::exit(1);
    }
}
