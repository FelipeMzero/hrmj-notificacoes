#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use chrono::{Local, Utc};
use eframe::egui;
use egui::{Color32, RichText, Rounding, TextureHandle, Vec2, ViewportCommand, WindowLevel};
use futures_util::{SinkExt, StreamExt};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde::{Deserialize, Serialize};
use shared::models::{
    AckPayload, ClientHeartbeat, NotificationPayload, WsClientMessage, WsServerMessage,
};
use shared::ui_theme::{
    colors, danger_button, heading_text, load_eframe_icon, load_texture_from_base64,
    load_texture_from_bytes, load_tray_rgba, office_card_frame, primary_button, secondary_button,
    setup_outfit_theme, status_pill, subheading_text, LOGO_HRMJ, LOGO_IMS,
};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tracing::{info, warn};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, TrayIconBuilder, TrayIconEvent};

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
            server_url: "auto".to_string(),
            heartbeat_interval_secs: 15,
        }
    }

    fn save(&self, path: &PathBuf) -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(path, toml::to_string_pretty(self)?)?;
        Ok(())
    }
}

/// Retorna todos os IPs IPv4 locais priorizando a faixa corporativa 10.172.x.x (Ethernet/Wi-Fi).
fn list_lan_ipv4s() -> Vec<std::net::Ipv4Addr> {
    let mut preferred_10_172 = Vec::new();
    let mut others = Vec::new();
    if let Ok(ifaces) = local_ip_address::list_afinet_netifas() {
        for (_name, ip) in ifaces {
            if let std::net::IpAddr::V4(v4) = ip {
                if v4.is_loopback() || v4.is_link_local() {
                    continue;
                }
                let oct = v4.octets();
                if oct[0] == 10 && oct[1] == 172 {
                    if !preferred_10_172.contains(&v4) {
                        preferred_10_172.push(v4);
                    }
                } else if !others.contains(&v4) {
                    others.push(v4);
                }
            }
        }
    }
    preferred_10_172.extend(others);
    preferred_10_172
}

/// Descobre automaticamente o servidor Admin na rede local (priorizando adaptadores 10.172.x.x).
async fn discover_admin_ws_url() -> Option<String> {
    let magic = b"HRMJ_NOTIFY_DISCOVER";
    let mut bind_ips = list_lan_ipv4s();
    if bind_ips.is_empty() {
        bind_ips.push(std::net::Ipv4Addr::UNSPECIFIED);
    }

    let mut set = tokio::task::JoinSet::new();
    for ip in bind_ips {
        set.spawn(async move {
            let bind_addr = std::net::SocketAddr::new(std::net::IpAddr::V4(ip), 0);
            let sock = tokio::net::UdpSocket::bind(bind_addr).await.ok()?;
            let _ = sock.set_broadcast(true);

            let oct = ip.octets();
            if oct[0] == 10 && oct[1] == 172 {
                let bcast_16 = format!("10.172.255.255:8081");
                let _ = sock.send_to(magic, &bcast_16).await;
            }
            if !ip.is_unspecified() {
                let bcast_24 = format!("{}.{}.{}.255:8081", oct[0], oct[1], oct[2]);
                let _ = sock.send_to(magic, &bcast_24).await;
            }
            let _ = sock.send_to(magic, "255.255.255.255:8081").await;
            let _ = sock.send_to(magic, "127.0.0.1:8081").await;

            let mut buf = [0u8; 512];
            if let Ok(Ok((len, peer))) = tokio::time::timeout(
                std::time::Duration::from_millis(1400),
                sock.recv_from(&mut buf),
            )
            .await
            {
                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&buf[..len]) {
                    let port = val.get("port").and_then(|p| p.as_u64()).unwrap_or(8080);
                    return Some(format!("ws://{}:{}/ws", peer.ip(), port));
                }
            }
            None
        });
    }

    while let Some(res) = set.join_next().await {
        if let Ok(Some(url)) = res {
            return Some(url);
        }
    }
    None
}

fn pick_best_lan_ipv4() -> String {
    if let Some(first) = list_lan_ipv4s().into_iter().next() {
        return first.to_string();
    }
    local_ip_address::local_ip()
        .map(|ip| ip.to_string())
        .unwrap_or_else(|_| "127.0.0.1".to_string())
}

fn current_heartbeat() -> ClientHeartbeat {
    let hostname = std::env::var("COMPUTERNAME")
        .unwrap_or_else(|_| "ESTACAO-DESCONHECIDA".to_string())
        .to_uppercase();
    let logged_user = std::env::var("USERNAME").unwrap_or_else(|_| "Desconhecido".to_string());
    let domain = std::env::var("USERDOMAIN").unwrap_or_else(|_| "HRMJ".to_string());
    let ip_address = pick_best_lan_ipv4();

    ClientHeartbeat {
        hostname,
        ip_address,
        logged_user,
        domain,
        version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

fn load_tray_icon() -> Option<Icon> {
    let (rgba, w, h) = load_tray_rgba()?;
    Icon::from_rgba(rgba, w, h).ok()
}

#[cfg(windows)]
fn wake_and_center_win32(hwnd_val: isize, width: i32, height: i32) {
    if hwnd_val == 0 {
        return;
    }
    unsafe {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SetForegroundWindow, SetWindowPos, ShowWindow, HWND_TOPMOST,
            SM_CXSCREEN, SM_CYSCREEN, SWP_SHOWWINDOW, SW_RESTORE, SW_SHOW,
        };
        let hwnd = hwnd_val as HWND;
        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        let x = ((screen_w - width) / 2).max(0);
        let y = ((screen_h - height) / 2).max(0);

        ShowWindow(hwnd, SW_SHOW);
        ShowWindow(hwnd, SW_RESTORE);
        SetWindowPos(hwnd, HWND_TOPMOST, x, y, width, height, SWP_SHOWWINDOW);
        SetForegroundWindow(hwnd);
    }
}

#[cfg(not(windows))]
fn wake_and_center_win32(_hwnd_val: isize, _width: i32, _height: i32) {}

#[cfg(windows)]
fn hide_win32(hwnd_val: isize) {
    if hwnd_val == 0 {
        return;
    }
    unsafe {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
        ShowWindow(hwnd_val as HWND, SW_HIDE);
    }
}

#[cfg(not(windows))]
fn hide_win32(_hwnd_val: isize) {}

#[cfg(windows)]
fn play_notification_alert() {
    std::thread::spawn(|| {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let _ = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-WindowStyle",
                "Hidden",
                "-Command",
                "[System.Media.SystemSounds]::Exclamation.Play(); Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; $s.Rate = 1; $s.Speak('Atenção, um novo aviso!')",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    });
}

#[cfg(not(windows))]
fn play_notification_alert() {}

fn wake_popup_window(hwnd_slot: &Arc<AtomicIsize>, ctx_slot: &Arc<Mutex<Option<egui::Context>>>) {
    wake_and_center_win32(hwnd_slot.load(Ordering::Relaxed), 560, 460);
    if let Ok(slot) = ctx_slot.lock() {
        if let Some(ctx) = slot.as_ref() {
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            ctx.request_repaint();
        }
    }
}

struct PopupApp {
    queue: Arc<Mutex<VecDeque<NotificationPayload>>>,
    ack_tx: mpsc::UnboundedSender<WsClientMessage>,
    connected: Arc<Mutex<bool>>,
    active_server_url: Arc<Mutex<String>>,
    shared_cfg: Arc<Mutex<ClientConfig>>,
    reconnect_tx: tokio::sync::watch::Sender<u64>,
    cfg_url_input: String,
    cfg_status_msg: Option<String>,
    show_status_mode: Arc<Mutex<bool>>,
    egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
    hwnd_slot: Arc<AtomicIsize>,
    should_exit: Arc<Mutex<bool>>,

    current: Option<NotificationPayload>,
    current_image: Option<TextureHandle>,
    logo_hrmj: Option<TextureHandle>,
    logo_ims: Option<TextureHandle>,
    logos_loaded: bool,
    initialized_hide: bool,
    is_visible: bool,
}

impl PopupApp {
    fn new(
        queue: Arc<Mutex<VecDeque<NotificationPayload>>>,
        ack_tx: mpsc::UnboundedSender<WsClientMessage>,
        connected: Arc<Mutex<bool>>,
        active_server_url: Arc<Mutex<String>>,
        shared_cfg: Arc<Mutex<ClientConfig>>,
        reconnect_tx: tokio::sync::watch::Sender<u64>,
        show_status_mode: Arc<Mutex<bool>>,
        egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
        hwnd_slot: Arc<AtomicIsize>,
        should_exit: Arc<Mutex<bool>>,
    ) -> Self {
        let initial_url = shared_cfg
            .lock()
            .map(|c| c.server_url.clone())
            .unwrap_or_default();
        Self {
            queue,
            ack_tx,
            connected,
            active_server_url,
            shared_cfg,
            reconnect_tx,
            cfg_url_input: initial_url,
            cfg_status_msg: None,
            show_status_mode,
            egui_ctx_slot,
            hwnd_slot,
            should_exit,
            current: None,
            current_image: None,
            logo_hrmj: None,
            logo_ims: None,
            logos_loaded: false,
            initialized_hide: false,
            is_visible: false,
        }
    }

    fn hide_window(&mut self, ctx: &egui::Context) {
        self.is_visible = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        hide_win32(self.hwnd_slot.load(Ordering::Relaxed));
    }

    fn show_centered(&mut self, ctx: &egui::Context) {
        self.is_visible = true;
        let popup_w = 560.0_f32;
        let popup_h = 460.0_f32;
        if let Some(monitor) = ctx.input(|i| i.viewport().monitor_size) {
            let x = ((monitor.x - popup_w) * 0.5).max(0.0);
            let y = ((monitor.y - popup_h) * 0.5).max(0.0);
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(x, y)));
        }
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        wake_and_center_win32(self.hwnd_slot.load(Ordering::Relaxed), 560, 460);
    }

    fn load_next_from_queue(&mut self, ctx: &egui::Context) {
        let now = Utc::now();
        let next = self.queue.lock().ok().and_then(|mut q| {
            while let Some(item) = q.pop_front() {
                if !item.is_expired(now) {
                    return Some(item);
                }
            }
            None
        });
        if let Some(notif) = next {
            self.current_image = notif
                .image_base64
                .as_deref()
                .and_then(|b64| load_texture_from_base64(ctx, &format!("notif_{}", notif.id), b64));
            self.current = Some(notif);
            self.show_centered(ctx);
        } else {
            self.current = None;
            self.current_image = None;
            let status_open = self.show_status_mode.lock().map(|g| *g).unwrap_or(false);
            if !status_open && self.is_visible {
                self.hide_window(ctx);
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
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let Ok(mut slot) = self.egui_ctx_slot.lock() {
            if slot.is_none() {
                *slot = Some(ctx.clone());
            }
        }
        if self.hwnd_slot.load(Ordering::Relaxed) == 0 {
            if let Ok(handle) = frame.window_handle() {
                if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                    self.hwnd_slot.store(win32.hwnd.get(), Ordering::Relaxed);
                }
            }
        }

        if self.should_exit.lock().map(|g| *g).unwrap_or(false) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        if !self.logos_loaded {
            self.logo_hrmj = load_texture_from_bytes(ctx, "popup_hrmj", LOGO_HRMJ);
            self.logo_ims = load_texture_from_bytes(ctx, "popup_ims", LOGO_IMS);
            self.logos_loaded = true;
        }

        // Na primeira execução, oculta a janela imediatamente para ficar em 2º plano na bandeja
        if !self.initialized_hide {
            self.initialized_hide = true;
            let has_pending = self.queue.lock().map(|q| !q.is_empty()).unwrap_or(false);
            let status_open = self.show_status_mode.lock().map(|g| *g).unwrap_or(false);
            if !has_pending && !status_open {
                self.hide_window(ctx);
                return;
            }
        }

        // Se o usuário fechar a janela pelo botão X do Windows, apenas fecha o popup / oculta
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if let Some(n) = self.current.clone() {
                self.acknowledge_and_close(ctx, &n.id);
            } else {
                if let Ok(mut s) = self.show_status_mode.lock() {
                    *s = false;
                }
                self.hide_window(ctx);
            }
            return;
        }

        if self.current.is_none() {
            self.load_next_from_queue(ctx);
        }

        ctx.request_repaint_after(std::time::Duration::from_millis(500));

        // Se o aviso atual já expirou, fecha automaticamente
        if let Some(cur) = self.current.as_ref() {
            if cur.is_expired(Utc::now()) {
                self.current = None;
                self.load_next_from_queue(ctx);
            }
        }

        // Se não há notificação ativa, verifica se a janela de Status foi aberta pela bandeja
        let Some(notif) = self.current.clone() else {
            let status_open = self.show_status_mode.lock().map(|g| *g).unwrap_or(false);
            if status_open {
                self.render_status_window(ctx);
            }
            return;
        };

        // Faixa institucional de 4px no topo + Cabeçalho do Popup
        egui::TopBottomPanel::top("popup_top_accent")
            .exact_height(4.0)
            .frame(egui::Frame::none().fill(colors::ACCENT))
            .show(ctx, |_| {});

        egui::TopBottomPanel::top("popup_header")
            .frame(
                egui::Frame::none()
                    .fill(colors::BG_CARD)
                    .stroke(egui::Stroke::new(1.0_f32, colors::BORDER))
                    .inner_margin(egui::Margin::symmetric(20.0, 14.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(tex) = &self.logo_hrmj {
                        ui.add(egui::Image::new(tex).max_height(34.0).maintain_aspect_ratio(true));
                        ui.add_space(8.0);
                    }
                    if let Some(tex) = &self.logo_ims {
                        ui.add(egui::Image::new(tex).max_height(34.0).maintain_aspect_ratio(true));
                        ui.add_space(12.0);
                    }
                    ui.vertical(|ui| {
                        status_pill(
                            ui,
                            "ATENÇÃO • UM NOVO AVISO",
                            colors::DANGER_SOFT,
                            colors::DANGER,
                        );
                        ui.add_space(2.0);
                        ui.label(heading_text(&notif.title, 18.0));
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                        if ui
                            .add(secondary_button("✕").min_size(Vec2::new(32.0, 30.0)))
                            .on_hover_text("Fechar notificação")
                            .clicked()
                        {
                            self.acknowledge_and_close(ctx, &notif.id);
                        }
                    });
                });
            });

        // Rodapé do Popup com botão "Confirmar Leitura (Ciente)"
        egui::TopBottomPanel::bottom("popup_footer")
            .frame(
                egui::Frame::none()
                    .fill(colors::BG_CARD)
                    .stroke(egui::Stroke::new(1.0_f32, colors::BORDER))
                    .inner_margin(egui::Margin::symmetric(20.0, 12.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let sent_time = notif
                        .last_sent_at
                        .unwrap_or(notif.created_at)
                        .with_timezone(&Local)
                        .format("%d/%m/%Y %H:%M")
                        .to_string();
                    let exp_txt = match notif.expires_at {
                        Some(exp) => format!(
                            "  •  Válido até {}",
                            exp.with_timezone(&Local).format("%d/%m %H:%M")
                        ),
                        None => String::new(),
                    };
                    ui.label(
                        RichText::new(format!("Enviado por {} em {}{}", notif.sender, sent_time, exp_txt))
                            .size(12.0)
                            .color(colors::TEXT_MUTED),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                primary_button("Confirmar Leitura (Ciente)")
                                    .min_size(Vec2::new(185.0, 34.0)),
                            )
                            .clicked()
                        {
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
                office_card_frame().show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.label(subheading_text(&notif.title, 16.0));
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(&notif.message)
                                .size(15.0)
                                .color(colors::TEXT_SECONDARY),
                        );
                        if let Some(tex) = &self.current_image {
                            ui.add_space(14.0);
                            ui.centered_and_justified(|ui| {
                                egui::Frame::none()
                                    .stroke(egui::Stroke::new(1.0_f32, colors::BORDER))
                                    .rounding(Rounding::same(8.0))
                                    .show(ui, |ui| {
                                        ui.add(
                                            egui::Image::new(tex)
                                                .max_size(Vec2::new(450.0, 230.0))
                                                .maintain_aspect_ratio(true)
                                                .rounding(Rounding::same(8.0)),
                                        );
                                    });
                            });
                        }
                    });
                });
            });
    }
}

impl PopupApp {
    fn render_status_window(&mut self, ctx: &egui::Context) {
        let is_conn = self.connected.lock().map(|g| *g).unwrap_or(false);
        let hb = current_heartbeat();
        let active_url = self
            .active_server_url
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();

        egui::TopBottomPanel::top("status_header")
            .frame(
                egui::Frame::none()
                    .fill(colors::BG_CARD)
                    .stroke(egui::Stroke::new(1.0_f32, colors::BORDER))
                    .inner_margin(egui::Margin::symmetric(18.0, 10.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(tex) = &self.logo_hrmj {
                        ui.add(egui::Image::new(tex).max_height(30.0).maintain_aspect_ratio(true));
                        ui.add_space(8.0);
                    }
                    if let Some(tex) = &self.logo_ims {
                        ui.add(egui::Image::new(tex).max_height(30.0).maintain_aspect_ratio(true));
                        ui.add_space(10.0);
                    }
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(heading_text("Agente de Notificações", 16.5));
                            status_pill(
                                ui,
                                concat!("v", env!("CARGO_PKG_VERSION")),
                                colors::ACCENT_SOFT,
                                colors::ACCENT_TEXT,
                            );
                        });
                        ui.label(
                            RichText::new("Estação Cliente HRMJ / IMS")
                                .size(11.5)
                                .color(colors::TEXT_MUTED),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(secondary_button("✕").min_size(Vec2::new(30.0, 28.0)))
                            .on_hover_text("Ocultar para bandeja")
                            .clicked()
                        {
                            if let Ok(mut s) = self.show_status_mode.lock() {
                                *s = false;
                            }
                            self.hide_window(ctx);
                        }
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(colors::BG_PRIMARY)
                    .inner_margin(egui::Margin::same(16.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    // Card 1: Status e Identificação
                    office_card_frame().show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(subheading_text("Conexão & Estação", 14.5));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if is_conn {
                                    status_pill(ui, "● Conectado", colors::SUCCESS_SOFT, colors::SUCCESS);
                                } else {
                                    status_pill(
                                        ui,
                                        "○ Procurando Admin...",
                                        colors::DANGER_SOFT,
                                        colors::DANGER,
                                    );
                                }
                            });
                        });
                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(8.0);

                        egui::Grid::new("client_info_grid")
                            .spacing([20.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new("Estação:").color(colors::TEXT_MUTED));
                                ui.label(subheading_text(&hb.hostname, 13.0));
                                ui.label(RichText::new("IP Rede:").color(colors::TEXT_MUTED));
                                ui.label(subheading_text(&hb.ip_address, 13.0));
                                ui.end_row();

                                ui.label(RichText::new("Usuário:").color(colors::TEXT_MUTED));
                                ui.label(subheading_text(&hb.logged_user, 13.0));
                                ui.label(RichText::new("Domínio:").color(colors::TEXT_MUTED));
                                ui.label(subheading_text(&hb.domain, 13.0));
                                ui.end_row();
                            });

                        if is_conn && !active_url.is_empty() {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!("Servidor ativo: {}", active_url))
                                    .size(12.0)
                                    .color(colors::SUCCESS),
                            );
                        }
                    });

                    ui.add_space(10.0);

                    // Card 2: Configuração e Ações
                    office_card_frame().show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(subheading_text("Servidor Principal", 14.5));
                        ui.add_space(6.0);

                        ui.label(
                            RichText::new("Use 'auto' para descoberta automática na rede 10.172.x.x ou informe ws://IP:8080/ws:")
                                .size(12.0)
                                .color(colors::TEXT_MUTED),
                        );
                        ui.add_space(4.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.cfg_url_input)
                                .hint_text("auto ou ws://10.172.x.x:8080/ws")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(10.0);

                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add(primary_button("Salvar e Reconectar"))
                                .clicked()
                            {
                                let new_url = self.cfg_url_input.trim().to_string();
                                let save_path = client_data_dir().join("client-config.toml");
                                if let Ok(mut cfg) = self.shared_cfg.lock() {
                                    cfg.server_url = if new_url.is_empty() {
                                        "auto".to_string()
                                    } else {
                                        new_url
                                    };
                                    match cfg.save(&save_path) {
                                        Ok(_) => {
                                            let next_gen = *self.reconnect_tx.borrow() + 1;
                                            let _ = self.reconnect_tx.send(next_gen);
                                            self.cfg_status_msg =
                                                Some("Salvo! Reconectando ao servidor...".to_string());
                                        }
                                        Err(e) => {
                                            self.cfg_status_msg = Some(format!("Erro ao salvar: {}", e));
                                        }
                                    }
                                }
                            }

                            if ui.add(secondary_button("Descobrir na Rede")).clicked() {
                                self.cfg_url_input = "auto".to_string();
                                let save_path = client_data_dir().join("client-config.toml");
                                if let Ok(mut cfg) = self.shared_cfg.lock() {
                                    cfg.server_url = "auto".to_string();
                                    let _ = cfg.save(&save_path);
                                }
                                let next_gen = *self.reconnect_tx.borrow() + 1;
                                let _ = self.reconnect_tx.send(next_gen);
                                self.cfg_status_msg =
                                    Some("Buscando servidor Admin na rede 10.172.x.x...".to_string());
                            }

                            if ui.add(secondary_button("Testar Popup")).clicked() {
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
                                    expires_at: None,
                                    active: false,
                                    sender: "Sistema".to_string(),
                                };
                                if let Ok(mut q) = self.queue.lock() {
                                    q.push_back(test_notif);
                                }
                                if let Ok(mut s) = self.show_status_mode.lock() {
                                    *s = false;
                                }
                                play_notification_alert();
                                self.load_next_from_queue(ctx);
                            }

                            if ui.add(secondary_button("Ocultar")).clicked() {
                                if let Ok(mut s) = self.show_status_mode.lock() {
                                    *s = false;
                                }
                                self.hide_window(ctx);
                            }

                            if ui.add(danger_button("Encerrar Agente")).clicked() {
                                std::process::exit(0);
                            }
                        });

                        if let Some(msg) = &self.cfg_status_msg {
                            ui.add_space(8.0);
                            ui.label(RichText::new(msg).size(12.5).color(colors::ACCENT));
                        }
                    });
                });
            });
    }
}

fn spawn_ws_client(
    shared_cfg: Arc<Mutex<ClientConfig>>,
    queue: Arc<Mutex<VecDeque<NotificationPayload>>>,
    mut ack_rx: mpsc::UnboundedReceiver<WsClientMessage>,
    mut reconnect_rx: tokio::sync::watch::Receiver<u64>,
    connected: Arc<Mutex<bool>>,
    active_server_url: Arc<Mutex<String>>,
    egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
    hwnd_slot: Arc<AtomicIsize>,
) {
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        rt.block_on(async move {
            loop {
                let cfg = shared_cfg.lock().map(|c| c.clone()).unwrap_or(ClientConfig {
                    server_url: "auto".to_string(),
                    heartbeat_interval_secs: 15,
                });

                let configured = cfg.server_url.trim();
                let target_url = if configured.is_empty()
                    || configured.eq_ignore_ascii_case("auto")
                    || configured == "ws://127.0.0.1:8080/ws"
                {
                    if let Some(found) = discover_admin_ws_url().await {
                        info!("Servidor Admin descoberto automaticamente: {}", found);
                        found
                    } else if configured.eq_ignore_ascii_case("auto") || configured.is_empty() {
                        "ws://127.0.0.1:8080/ws".to_string()
                    } else {
                        configured.to_string()
                    }
                } else {
                    configured.to_string()
                };

                info!("Conectando ao servidor {}", target_url);
                let connect_res = match tokio_tungstenite::connect_async(&target_url).await {
                    Ok(ok) => Ok((target_url.clone(), ok)),
                    Err(e) => {
                        // Se a URL configurada falhou, tenta descoberta automática na LAN como fallback
                        if let Some(found) = discover_admin_ws_url().await {
                            if found != target_url {
                                info!("Fallback por descoberta automática: {}", found);
                                tokio_tungstenite::connect_async(&found)
                                    .await
                                    .map(|ok| (found, ok))
                            } else {
                                Err(e)
                            }
                        } else {
                            Err(e)
                        }
                    }
                };

                match connect_res {
                    Ok((used_url, (ws_stream, _))) => {
                        info!("Conectado ao servidor de notificações em {}!", used_url);
                        if let Ok(mut u) = active_server_url.lock() {
                            *u = used_url;
                        }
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
                                Ok(_) = reconnect_rx.changed() => {
                                    info!("Reconectando por solicitação do usuário...");
                                    break;
                                }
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
                                                        play_notification_alert();
                                                        wake_popup_window(&hwnd_slot, &egui_ctx_slot);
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
                tokio::select! {
                    _ = tokio::time::sleep(std::time::Duration::from_secs(5)) => {}
                    _ = reconnect_rx.changed() => {}
                }
            }
        });
    });
}

fn run_client() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let cfg_path = resolve_client_config_path();
    let cfg = ClientConfig::load(&cfg_path);
    let shared_cfg = Arc::new(Mutex::new(cfg));

    let queue = Arc::new(Mutex::new(VecDeque::new()));
    let (ack_tx, ack_rx) = mpsc::unbounded_channel();
    let (reconnect_tx, reconnect_rx) = tokio::sync::watch::channel(0u64);
    let connected = Arc::new(Mutex::new(false));
    let active_server_url = Arc::new(Mutex::new(String::new()));
    let show_status_mode = Arc::new(Mutex::new(false));
    let egui_ctx_slot: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
    let hwnd_slot = Arc::new(AtomicIsize::new(0));
    let should_exit = Arc::new(Mutex::new(false));

    // Configura ícone na bandeja do sistema (System Tray)
    let tray_menu = Menu::new();
    let item_status = MenuItem::new("Status / Servidor", true, None);
    let item_test = MenuItem::new("Testar Popup", true, None);
    let item_exit = MenuItem::new("Sair", true, None);
    let status_id = item_status.id().clone();
    let test_id = item_test.id().clone();
    let exit_id = item_exit.id().clone();
    let _ = tray_menu.append(&item_status);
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
    let tray_hwnd = hwnd_slot.clone();
    let tray_status = show_status_mode.clone();
    let tray_exit = should_exit.clone();
    std::thread::spawn(move || {
        while let Ok(event) = MenuEvent::receiver().recv() {
            if event.id == status_id {
                if let Ok(mut s) = tray_status.lock() {
                    *s = true;
                }
                wake_popup_window(&tray_hwnd, &tray_ctx);
            } else if event.id == test_id {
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
                    expires_at: None,
                    active: false,
                    sender: "Sistema".to_string(),
                };
                if let Ok(mut q) = tray_queue.lock() {
                    q.push_back(test_notif);
                }
                play_notification_alert();
                wake_popup_window(&tray_hwnd, &tray_ctx);
            } else if event.id == exit_id {
                if let Ok(mut e) = tray_exit.lock() {
                    *e = true;
                }
                std::process::exit(0);
            }
        }
    });

    // Clique esquerdo na bandeja abre o Status / Servidor
    let click_ctx = egui_ctx_slot.clone();
    let click_hwnd = hwnd_slot.clone();
    let click_status = show_status_mode.clone();
    std::thread::spawn(move || {
        while let Ok(ev) = TrayIconEvent::receiver().recv() {
            if matches!(
                ev,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    ..
                } | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            ) {
                if let Ok(mut s) = click_status.lock() {
                    *s = true;
                }
                wake_popup_window(&click_hwnd, &click_ctx);
            }
        }
    });

    spawn_ws_client(
        shared_cfg.clone(),
        queue.clone(),
        ack_rx,
        reconnect_rx,
        connected.clone(),
        active_server_url.clone(),
        egui_ctx_slot.clone(),
        hwnd_slot.clone(),
    );

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([560.0, 460.0])
        .with_min_inner_size([420.0, 320.0])
        .with_position([-3000.0, -3000.0])
        .with_visible(true)
        .with_always_on_top()
        .with_title("Comunicado Corporativo - HRMJ / IMS");
    if let Some(icon) = load_eframe_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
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
                connected,
                active_server_url,
                shared_cfg,
                reconnect_tx,
                show_status_mode,
                egui_ctx_slot,
                hwnd_slot,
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
