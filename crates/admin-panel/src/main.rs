#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use admin_server::config::{app_data_dir, AppConfig};
use admin_server::scheduler::sync_active_directory;
use admin_server::server::{create_and_dispatch_notification, start_server};
use admin_server::state::AppState;
use base64::Engine;
use chrono::{DateTime, Local, Utc};
use eframe::egui;
use egui::{Color32, RichText, Rounding, TextureHandle, Vec2, ViewportCommand};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use shared::models::{
    AdUserInfo, CreateNotificationRequest, NotificationAckInfo, NotificationPayload, OuInfo,
    Recurrence, StationInfo, TargetScope, TeamInfo,
};
use shared::ui_theme::{
    colors, danger_button, heading_text, kpi_card, load_eframe_icon, load_texture_from_bytes,
    load_tray_rgba, office_card_frame, primary_button, secondary_button, setup_outfit_theme,
    status_pill, subheading_text, subtle_card_frame, LOGO_HRMJ, LOGO_IMS,
};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::runtime::Runtime;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, TrayIconBuilder, TrayIconEvent};

#[derive(PartialEq, Eq, Clone, Copy)]
enum ActiveTab {
    Compose,
    Teams,
    Stations,
    History,
    Settings,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum RecurrenceChoice {
    Once,
    Hourly,
    Daily,
    Weekly,
    CustomMinutes,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum TargetChoice {
    All,
    OUs,
    Hosts,
    Team,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum DurationChoice {
    Never,
    Minutes30,
    Hours2,
    Hours24,
    Days7,
    CustomMinutes,
}

struct AdminPanelApp {
    rt: Arc<Runtime>,
    state: AppState,
    active_tab: ActiveTab,

    // Logos
    logo_hrmj: Option<TextureHandle>,
    logo_ims: Option<TextureHandle>,
    logos_loaded: bool,

    // Cache de dados para UI
    ous: Vec<OuInfo>,
    stations: Vec<StationInfo>,
    ad_users: Vec<AdUserInfo>,
    teams: Vec<TeamInfo>,
    notifications: Vec<NotificationPayload>,
    acks: Vec<NotificationAckInfo>,
    all_acks: Vec<NotificationAckInfo>,
    last_ad_sync: Option<String>,
    last_ad_error: Option<String>,
    last_refresh: std::time::Instant,
    status_banner: Arc<Mutex<Option<(String, bool)>>>,

    // Formulário Nova Notificação
    title: String,
    message: String,
    sender_name: String,
    image_base64: Option<String>,
    image_preview: Option<TextureHandle>,
    image_filename: Option<String>,
    recurrence_choice: RecurrenceChoice,
    custom_minutes: String,
    duration_choice: DurationChoice,
    custom_duration_minutes: String,
    target_choice: TargetChoice,
    selected_ous: HashSet<String>,
    selected_hosts: HashSet<String>,
    selected_team_id: Option<String>,
    target_search: String,

    // Aba Equipes
    team_edit_id: Option<String>,
    team_name_input: String,
    team_members_selected: HashSet<String>,
    team_member_search: String,

    // Aba Estações
    station_search: String,
    station_ou_filter: String,
    only_online: bool,
    only_with_user: bool,
    show_ad_users_list: bool,

    // Aba Histórico
    selected_notif_for_acks: Option<String>,

    // Aba Configurações AD
    cfg_ldap_url: String,
    cfg_base_dn: String,
    cfg_username: String,
    cfg_password: String,
    cfg_sync_interval: String,

    // Bandeja / Segundo Plano
    egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
    hwnd_slot: Arc<AtomicIsize>,
    show_requested: Arc<Mutex<bool>>,
    allow_exit: Arc<Mutex<bool>>,
}

impl AdminPanelApp {
    fn new(
        rt: Arc<Runtime>,
        state: AppState,
        egui_ctx_slot: Arc<Mutex<Option<egui::Context>>>,
        hwnd_slot: Arc<AtomicIsize>,
        show_requested: Arc<Mutex<bool>>,
        allow_exit: Arc<Mutex<bool>>,
    ) -> Self {
        let current_user = std::env::var("USERNAME").unwrap_or_else(|_| "Admin TI".to_string());
        let ad_cfg = rt.block_on(async { state.config.read().await.active_directory.clone() });
        let mut app = Self {
            rt,
            state,
            active_tab: ActiveTab::Compose,
            logo_hrmj: None,
            logo_ims: None,
            logos_loaded: false,
            ous: Vec::new(),
            stations: Vec::new(),
            ad_users: Vec::new(),
            teams: Vec::new(),
            notifications: Vec::new(),
            acks: Vec::new(),
            all_acks: Vec::new(),
            last_ad_sync: None,
            last_ad_error: None,
            last_refresh: std::time::Instant::now() - std::time::Duration::from_secs(10),
            status_banner: Arc::new(Mutex::new(None)),
            title: String::new(),
            message: String::new(),
            sender_name: current_user,
            image_base64: None,
            image_preview: None,
            image_filename: None,
            recurrence_choice: RecurrenceChoice::Once,
            custom_minutes: "30".to_string(),
            duration_choice: DurationChoice::Hours24,
            custom_duration_minutes: "60".to_string(),
            target_choice: TargetChoice::All,
            selected_ous: HashSet::new(),
            selected_hosts: HashSet::new(),
            selected_team_id: None,
            target_search: String::new(),
            team_edit_id: None,
            team_name_input: String::new(),
            team_members_selected: HashSet::new(),
            team_member_search: String::new(),
            station_search: String::new(),
            station_ou_filter: String::new(),
            only_online: false,
            only_with_user: false,
            show_ad_users_list: false,
            selected_notif_for_acks: None,
            cfg_ldap_url: ad_cfg.ldap_url,
            cfg_base_dn: ad_cfg.base_dn,
            cfg_username: ad_cfg.username,
            cfg_password: ad_cfg.password,
            cfg_sync_interval: ad_cfg.sync_interval_secs.to_string(),
            egui_ctx_slot,
            hwnd_slot,
            show_requested,
            allow_exit,
        };
        app.refresh_data();
        app
    }

    fn refresh_data(&mut self) {
        let online_hosts = self.rt.block_on(self.state.online_hostnames());
        let (sync, err) = self.rt.block_on(async {
            (
                self.state.last_ad_sync.read().await.clone(),
                self.state.last_ad_error.read().await.clone(),
            )
        });
        self.last_ad_sync = sync;
        self.last_ad_error = err;

        if let Ok(db) = self.state.db.lock() {
            self.ous = db.list_ous().unwrap_or_default();
            self.stations = db.list_stations(&online_hosts).unwrap_or_default();
            self.ad_users = db.list_ad_users().unwrap_or_default();
            self.teams = db.list_teams().unwrap_or_default();
            self.notifications = db.list_notifications().unwrap_or_default();
            self.all_acks = db.list_acks(None).unwrap_or_default();
            self.acks = db
                .list_acks(self.selected_notif_for_acks.as_deref())
                .unwrap_or_default();
        }
        self.last_refresh = std::time::Instant::now();
    }

    fn set_banner(&self, msg: impl Into<String>, is_error: bool) {
        if let Ok(mut b) = self.status_banner.lock() {
            *b = Some((msg.into(), is_error));
        }
    }

    fn trigger_ad_sync(&self) {
        let state = self.state.clone();
        let banner = self.status_banner.clone();
        self.rt.spawn(async move {
            match sync_active_directory(&state).await {
                Ok((ous, comps)) => {
                    if let Ok(mut b) = banner.lock() {
                        *b = Some((
                            format!("Active Directory sincronizado: {} OUs e {} estações.", ous, comps),
                            false,
                        ));
                    }
                }
                Err(e) => {
                    if let Ok(mut b) = banner.lock() {
                        *b = Some((format!("Erro ao sincronizar AD: {}", e), true));
                    }
                }
            }
        });
    }

    fn pick_image(&mut self, ctx: &egui::Context) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Imagens", &["png", "jpg", "jpeg", "webp"])
            .pick_file()
        {
            match std::fs::read(&path) {
                Ok(bytes) => {
                    if let Some(tex) = load_texture_from_bytes(ctx, "preview_img", &bytes) {
                        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                        self.image_base64 = Some(b64);
                        self.image_preview = Some(tex);
                        self.image_filename = path
                            .file_name()
                            .map(|s| s.to_string_lossy().to_string());
                    } else {
                        self.set_banner("Formato de imagem inválido.", true);
                    }
                }
                Err(e) => {
                    self.set_banner(format!("Erro ao ler imagem: {}", e), true);
                }
            }
        }
    }

    fn send_notification(&mut self) {
        if self.title.trim().is_empty() || self.message.trim().is_empty() {
            self.set_banner("Preencha o título e a mensagem do aviso.", true);
            return;
        }

        let recurrence = match self.recurrence_choice {
            RecurrenceChoice::Once => Recurrence::Once,
            RecurrenceChoice::Hourly => Recurrence::Hourly,
            RecurrenceChoice::Daily => Recurrence::Daily,
            RecurrenceChoice::Weekly => Recurrence::Weekly,
            RecurrenceChoice::CustomMinutes => {
                let mins = self.custom_minutes.trim().parse::<u64>().unwrap_or(30).max(1);
                Recurrence::CustomMinutes(mins)
            }
        };

        let target_scope = match self.target_choice {
            TargetChoice::All => TargetScope::All,
            TargetChoice::OUs => {
                if self.selected_ous.is_empty() {
                    self.set_banner("Selecione pelo menos uma Unidade Organizacional (OU).", true);
                    return;
                }
                TargetScope::OUs(self.selected_ous.iter().cloned().collect())
            }
            TargetChoice::Hosts => {
                if self.selected_hosts.is_empty() {
                    self.set_banner("Selecione pelo menos uma estação.", true);
                    return;
                }
                TargetScope::Hosts(self.selected_hosts.iter().cloned().collect())
            }
            TargetChoice::Team => {
                let Some(tid) = &self.selected_team_id else {
                    self.set_banner("Selecione uma equipe para enviar.", true);
                    return;
                };
                let Some(team) = self.teams.iter().find(|t| &t.id == tid) else {
                    self.set_banner("Equipe selecionada não encontrada.", true);
                    return;
                };
                TargetScope::Team {
                    team_id: team.id.clone(),
                    team_name: team.name.clone(),
                    members: team.members.clone(),
                }
            }
        };

        let duration_minutes = match self.duration_choice {
            DurationChoice::Never => None,
            DurationChoice::Minutes30 => Some(30),
            DurationChoice::Hours2 => Some(120),
            DurationChoice::Hours24 => Some(24 * 60),
            DurationChoice::Days7 => Some(7 * 24 * 60),
            DurationChoice::CustomMinutes => {
                Some(self.custom_duration_minutes.trim().parse::<u64>().unwrap_or(60).max(1))
            }
        };

        let req = CreateNotificationRequest {
            title: self.title.trim().to_string(),
            message: self.message.trim().to_string(),
            image_base64: self.image_base64.clone(),
            recurrence,
            target_scope,
            duration_minutes,
            sender: self.sender_name.trim().to_string(),
        };

        let state = self.state.clone();
        let banner = self.status_banner.clone();
        self.rt.spawn(async move {
            match create_and_dispatch_notification(&state, req).await {
                Ok(n) => {
                    if let Ok(mut b) = banner.lock() {
                        *b = Some((format!("Notificação '{}' enviada com sucesso!", n.title), false));
                    }
                }
                Err(e) => {
                    if let Ok(mut b) = banner.lock() {
                        *b = Some((format!("Erro ao enviar notificação: {}", e), true));
                    }
                }
            }
        });

        self.title.clear();
        self.message.clear();
        self.image_base64 = None;
        self.image_preview = None;
        self.image_filename = None;
        self.refresh_data();
    }
}

fn fmt_dt(dt: Option<DateTime<Utc>>) -> String {
    match dt {
        Some(d) => d.with_timezone(&Local).format("%d/%m/%Y %H:%M").to_string(),
        None => "-".to_string(),
    }
}

impl eframe::App for AdminPanelApp {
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

        // Verifica se usuário pediu para abrir pela bandeja
        if self.show_requested.lock().map(|mut g| { let v = *g; *g = false; v }).unwrap_or(false) {
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }

        // Se clicou no X da janela, minimiza para a bandeja em vez de fechar o servidor
        let close_requested = ctx.input(|i| i.viewport().close_requested());
        let can_exit = self.allow_exit.lock().map(|g| *g).unwrap_or(false);
        if close_requested && !can_exit {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        } else if can_exit {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        if !self.logos_loaded {
            self.logo_hrmj = load_texture_from_bytes(ctx, "logo_hrmj", LOGO_HRMJ);
            self.logo_ims = load_texture_from_bytes(ctx, "logo_ims", LOGO_IMS);
            self.logos_loaded = true;
        }

        // Atualiza dados a cada 2 segundos para refletir heartbeats e acks em tempo real
        if self.last_refresh.elapsed().as_secs() >= 2 {
            self.refresh_data();
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(2));

        let online_count = self.stations.iter().filter(|s| s.online).count();

        // Cabeçalho Top Bar corporativo Fluent 2
        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::none()
                    .fill(colors::BG_CARD)
                    .stroke(egui::Stroke::new(1.0_f32, colors::BORDER))
                    .inner_margin(egui::Margin::symmetric(22.0, 12.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(tex) = &self.logo_hrmj {
                        ui.add(egui::Image::new(tex).max_height(36.0).maintain_aspect_ratio(true));
                        ui.add_space(10.0);
                    }
                    if let Some(tex) = &self.logo_ims {
                        ui.add(egui::Image::new(tex).max_height(36.0).maintain_aspect_ratio(true));
                        ui.add_space(14.0);
                    }
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(heading_text("Central de Notificações Corporativas", 19.0));
                            status_pill(
                                ui,
                                concat!("v", env!("CARGO_PKG_VERSION")),
                                colors::ACCENT_SOFT,
                                colors::ACCENT_TEXT,
                            );
                        });
                        ui.label(
                            RichText::new(format!(
                                "{} OUs  •  {} Estações ({} Online)  •  {} Usuários AD",
                                self.ous.len(),
                                self.stations.len(),
                                online_count,
                                self.ad_users.len()
                            ))
                            .size(12.5)
                            .color(colors::TEXT_MUTED),
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(secondary_button("Sincronizar AD").min_size(Vec2::new(128.0, 32.0)))
                            .clicked()
                        {
                            self.trigger_ad_sync();
                        }
                        ui.add_space(8.0);
                        if let Some(err) = &self.last_ad_error {
                            if ui
                                .add(danger_button("Erro AD (Ver Config)"))
                                .on_hover_text(err)
                                .clicked()
                            {
                                self.active_tab = ActiveTab::Settings;
                            }
                        } else if let Some(sync) = &self.last_ad_sync {
                            status_pill(
                                ui,
                                &format!("● AD Sync {}", sync),
                                colors::SUCCESS_SOFT,
                                colors::SUCCESS,
                            );
                        } else {
                            status_pill(
                                ui,
                                "Sincronizando AD...",
                                colors::NEUTRAL_SOFT,
                                colors::TEXT_MUTED,
                            );
                        }
                    });
                });
            });

        // Banner de status opcional
        let banner_opt = self.status_banner.lock().ok().and_then(|b| b.clone());
        if let Some((msg, is_err)) = banner_opt {
            egui::TopBottomPanel::top("banner")
                .frame(
                    egui::Frame::none()
                        .fill(if is_err {
                            colors::DANGER_SOFT
                        } else {
                            colors::SUCCESS_SOFT
                        })
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            if is_err { colors::DANGER } else { colors::SUCCESS },
                        ))
                        .inner_margin(egui::Margin::symmetric(22.0, 8.0)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(msg)
                                .color(if is_err { colors::DANGER } else { colors::SUCCESS })
                                .size(13.5),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(secondary_button("Fechar")).clicked() {
                                if let Ok(mut b) = self.status_banner.lock() {
                                    *b = None;
                                }
                            }
                        });
                    });
                });
        }

        // Menu Lateral Agrupado (Fluent 2 / Office Options)
        egui::SidePanel::left("office_sidebar")
            .resizable(false)
            .exact_width(248.0)
            .frame(
                egui::Frame::none()
                    .fill(colors::BG_SIDEBAR)
                    .stroke(egui::Stroke::new(1.0_f32, colors::BORDER))
                    .inner_margin(egui::Margin::symmetric(14.0, 16.0)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("COMUNICAÇÃO")
                        .size(11.0)
                        .color(colors::TEXT_MUTED),
                );
                ui.add_space(4.0);

                Self::render_sidebar_item(
                    ui,
                    &mut self.active_tab,
                    ActiveTab::Compose,
                    "Nova Notificação",
                    "Enviar comunicados e fotos",
                );
                Self::render_sidebar_item(
                    ui,
                    &mut self.active_tab,
                    ActiveTab::History,
                    &format!("Quadro Kanban ({})", self.notifications.len()),
                    "Agendados, enviados e leituras",
                );
                Self::render_sidebar_item(
                    ui,
                    &mut self.active_tab,
                    ActiveTab::Teams,
                    &format!("Equipes ({})", self.teams.len()),
                    "Montar grupos de usuários",
                );

                ui.add_space(10.0);
                ui.label(
                    RichText::new("DIRETÓRIO")
                        .size(11.0)
                        .color(colors::TEXT_MUTED),
                );
                ui.add_space(4.0);
                Self::render_sidebar_item(
                    ui,
                    &mut self.active_tab,
                    ActiveTab::Stations,
                    &format!("Estações & AD ({})", self.stations.len()),
                    "Hostname, IP, usuário e OU",
                );

                ui.add_space(10.0);
                ui.label(
                    RichText::new("SISTEMA")
                        .size(11.0)
                        .color(colors::TEXT_MUTED),
                );
                ui.add_space(4.0);
                Self::render_sidebar_item(
                    ui,
                    &mut self.active_tab,
                    ActiveTab::Settings,
                    "Configurações AD",
                    "Servidor LDAP e credenciais",
                );

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    subtle_card_frame().show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(
                            RichText::new("● Servidor WebSocket :8080")
                                .size(12.0)
                                .color(colors::SUCCESS),
                        );
                        ui.label(
                            RichText::new("Fechar a janela (X) mantém em 2º plano.")
                                .size(11.0)
                                .color(colors::TEXT_MUTED),
                        );
                        ui.add_space(6.0);
                        if ui
                            .add(danger_button("Encerrar Servidor").min_size(Vec2::new(ui.available_width(), 28.0)))
                            .clicked()
                        {
                            if let Ok(mut e) = self.allow_exit.lock() {
                                *e = true;
                            }
                            std::process::exit(0);
                        }
                    });
                });
            });

        // Conteúdo Principal (Canvas claro estilo Office)
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(colors::BG_PRIMARY)
                    .inner_margin(egui::Margin::same(22.0)),
            )
            .show(ctx, |ui| match self.active_tab {
                ActiveTab::Compose => self.render_compose_tab(ctx, ui),
                ActiveTab::Teams => self.render_teams_tab(ui),
                ActiveTab::Stations => self.render_stations_tab(ui),
                ActiveTab::History => self.render_history_tab(ui),
                ActiveTab::Settings => self.render_settings_tab(ui),
            });
    }
}

impl AdminPanelApp {
    fn render_sidebar_item(
        ui: &mut egui::Ui,
        current: &mut ActiveTab,
        target: ActiveTab,
        title: &str,
        subtitle: &str,
    ) {
        let selected = *current == target;
        let bg = if selected {
            colors::ACCENT_SOFT
        } else {
            Color32::TRANSPARENT
        };
        let stroke = if selected {
            egui::Stroke::new(1.0_f32, Color32::from_rgb(199, 224, 244))
        } else {
            egui::Stroke::NONE
        };

        let resp = egui::Frame::none()
            .fill(bg)
            .stroke(stroke)
            .rounding(Rounding::same(6.0))
            .inner_margin(egui::Margin::symmetric(12.0, 9.0))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    if selected {
                        let (rect, _) = ui.allocate_exact_size(Vec2::new(3.5, 28.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, Rounding::same(2.0), colors::ACCENT);
                        ui.add_space(6.0);
                    }
                    ui.vertical(|ui| {
                        let title_color = if selected {
                            colors::ACCENT
                        } else {
                            colors::TEXT_PRIMARY
                        };
                        ui.label(
                            RichText::new(title)
                                .size(14.0)
                                .color(title_color),
                        );
                        ui.label(
                            RichText::new(subtitle)
                                .size(11.5)
                                .color(colors::TEXT_MUTED),
                        );
                    });
                });
            });

        if resp.response.interact(egui::Sense::click()).clicked() {
            *current = target;
        }
    }

    fn render_compose_tab(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.columns(2, |cols| {
                // Coluna Esquerda: Conteúdo do Aviso e Frequência
                office_card_frame().show(&mut cols[0], |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(subheading_text("Conteúdo do Aviso", 16.0));
                    ui.add_space(8.0);

                    ui.label("Título do Aviso:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.title)
                            .hint_text("Ex: Manutenção Programada no Sistema")
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(8.0);

                    ui.label("Mensagem:");
                    ui.add(
                        egui::TextEdit::multiline(&mut self.message)
                            .hint_text("Digite aqui o comunicado completo para os setores...")
                            .desired_rows(5)
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(8.0);

                    ui.label("Remetente:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.sender_name)
                            .desired_width(220.0),
                    );
                    ui.add_space(12.0);

                    ui.label(subheading_text("Foto / Imagem (Opcional)", 15.0));
                    ui.horizontal(|ui| {
                        if ui.button("Selecionar Imagem...").clicked() {
                            self.pick_image(ctx);
                        }
                        if self.image_base64.is_some() && ui.button("Remover Imagem").clicked() {
                            self.image_base64 = None;
                            self.image_preview = None;
                            self.image_filename = None;
                        }
                        if let Some(name) = &self.image_filename {
                            ui.label(RichText::new(name).color(colors::TEXT_MUTED).size(12.5));
                        }
                    });
                    if let Some(tex) = &self.image_preview {
                        ui.add_space(6.0);
                        ui.add(
                            egui::Image::new(tex)
                                .max_size(Vec2::new(320.0, 160.0))
                                .maintain_aspect_ratio(true)
                                .rounding(Rounding::same(6.0)),
                        );
                    }

                    ui.add_space(14.0);
                    ui.label(subheading_text("Frequência de Exibição", 15.0));
                    ui.radio_value(&mut self.recurrence_choice, RecurrenceChoice::Once, "Único (Imediato)");
                    ui.radio_value(&mut self.recurrence_choice, RecurrenceChoice::Hourly, "De hora em hora");
                    ui.radio_value(&mut self.recurrence_choice, RecurrenceChoice::Daily, "De dia em dia (Diário)");
                    ui.radio_value(&mut self.recurrence_choice, RecurrenceChoice::Weekly, "De semana em semana (Semanal)");
                    ui.horizontal(|ui| {
                        ui.radio_value(
                            &mut self.recurrence_choice,
                            RecurrenceChoice::CustomMinutes,
                            "Personalizado a cada",
                        );
                        ui.add_enabled(
                            self.recurrence_choice == RecurrenceChoice::CustomMinutes,
                            egui::TextEdit::singleline(&mut self.custom_minutes).desired_width(50.0),
                        );
                        ui.label("minuto(s)");
                    });

                    ui.add_space(12.0);
                    ui.label(subheading_text("Tempo de Validade (Até quando deve aparecer)", 15.0));
                    ui.horizontal_wrapped(|ui| {
                        ui.radio_value(&mut self.duration_choice, DurationChoice::Minutes30, "30 min");
                        ui.radio_value(&mut self.duration_choice, DurationChoice::Hours2, "2 horas");
                        ui.radio_value(&mut self.duration_choice, DurationChoice::Hours24, "24 horas");
                        ui.radio_value(&mut self.duration_choice, DurationChoice::Days7, "7 dias");
                        ui.radio_value(&mut self.duration_choice, DurationChoice::Never, "Sem limite");
                    });
                    ui.horizontal(|ui| {
                        ui.radio_value(
                            &mut self.duration_choice,
                            DurationChoice::CustomMinutes,
                            "Personalizado:",
                        );
                        ui.add_enabled(
                            self.duration_choice == DurationChoice::CustomMinutes,
                            egui::TextEdit::singleline(&mut self.custom_duration_minutes)
                                .desired_width(55.0),
                        );
                        ui.label("minuto(s) (após esse tempo não aparece mais)");
                    });

                    ui.add_space(16.0);
                    let send_btn = egui::Button::new(
                        RichText::new("  Enviar Notificação Agora  ")
                            .size(15.0)
                            .color(Color32::WHITE),
                    )
                    .fill(colors::ACCENT)
                    .rounding(Rounding::same(8.0))
                    .min_size(Vec2::new(220.0, 38.0));

                    if ui.add(send_btn).clicked() {
                        self.send_notification();
                    }
                });

                // Coluna Direita: Seleção de Alvos (AD)
                office_card_frame().show(&mut cols[1], |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(subheading_text("Destinatários (Active Directory)", 16.0));
                    ui.add_space(8.0);

                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.target_choice, TargetChoice::All, "Todas");
                        ui.radio_value(&mut self.target_choice, TargetChoice::OUs, "Por Setor (OU)");
                        ui.radio_value(&mut self.target_choice, TargetChoice::Hosts, "Por Máquina");
                        ui.radio_value(&mut self.target_choice, TargetChoice::Team, "Por Equipe");
                    });
                    ui.add_space(8.0);

                    if self.target_choice == TargetChoice::All {
                        ui.label(
                            RichText::new(format!(
                                "O aviso será enviado para todas as {} estações cadastradas ({} online agora).",
                                self.stations.len(),
                                self.stations.iter().filter(|s| s.online).count()
                            ))
                            .color(colors::TEXT_MUTED),
                        );
                    } else if self.target_choice == TargetChoice::Team {
                        if self.teams.is_empty() {
                            ui.label(
                                RichText::new("Nenhuma equipe criada ainda. Crie uma na aba 'Equipes'.")
                                    .color(colors::TEXT_MUTED),
                            );
                        } else {
                            egui::ScrollArea::vertical()
                                .id_salt("team_picker_scroll")
                                .max_height(400.0)
                                .show(ui, |ui| {
                                    for team in &self.teams {
                                        let is_sel = self.selected_team_id.as_deref() == Some(&team.id);
                                        let label = format!(
                                            "{} ({} membro(s): {})",
                                            team.name,
                                            team.members.len(),
                                            team.members.iter().take(4).cloned().collect::<Vec<_>>().join(", ")
                                        );
                                        if ui.radio(is_sel, label).clicked() {
                                            self.selected_team_id = Some(team.id.clone());
                                        }
                                    }
                                });
                        }
                    } else {
                        ui.horizontal(|ui| {
                            ui.label("Buscar:");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.target_search)
                                    .hint_text("Filtrar...")
                                    .desired_width(220.0),
                            );
                            if ui.small_button("Limpar seleção").clicked() {
                                self.selected_ous.clear();
                                self.selected_hosts.clear();
                            }
                        });
                        ui.add_space(6.0);
                        let q = self.target_search.to_lowercase();

                        egui::ScrollArea::vertical()
                            .id_salt("target_picker_scroll")
                            .max_height(400.0)
                            .show(ui, |ui| {
                                if self.target_choice == TargetChoice::OUs {
                                    for ou in &self.ous {
                                        if !q.is_empty()
                                            && !ou.name.to_lowercase().contains(&q)
                                            && !ou.distinguished_name.to_lowercase().contains(&q)
                                        {
                                            continue;
                                        }
                                        let mut checked =
                                            self.selected_ous.contains(&ou.distinguished_name);
                                        let label = format!(
                                            "{} ({})",
                                            ou.name, ou.distinguished_name
                                        );
                                        if ui.checkbox(&mut checked, label).changed() {
                                            if checked {
                                                self.selected_ous
                                                    .insert(ou.distinguished_name.clone());
                                            } else {
                                                self.selected_ous.remove(&ou.distinguished_name);
                                            }
                                        }
                                    }
                                } else if self.target_choice == TargetChoice::Hosts {
                                    for st in &self.stations {
                                        if !q.is_empty()
                                            && !st.hostname.to_lowercase().contains(&q)
                                            && !st.logged_user.to_lowercase().contains(&q)
                                            && !st.ip_address.to_lowercase().contains(&q)
                                            && !st.ou_name.to_lowercase().contains(&q)
                                        {
                                            continue;
                                        }
                                        let mut checked = self.selected_hosts.contains(&st.hostname);
                                        let status = if st.online { "Online" } else { "Offline" };
                                        let user_txt = if st.logged_user.is_empty() {
                                            "-"
                                        } else {
                                            &st.logged_user
                                        };
                                        let ip_txt = if st.ip_address.is_empty() {
                                            "-"
                                        } else {
                                            &st.ip_address
                                        };
                                        let label = format!(
                                            "[{}] {} | IP: {} | Usuário: {} | OU: {}",
                                            status, st.hostname, ip_txt, user_txt, st.ou_name
                                        );
                                        if ui.checkbox(&mut checked, label).changed() {
                                            if checked {
                                                self.selected_hosts.insert(st.hostname.clone());
                                            } else {
                                                self.selected_hosts.remove(&st.hostname);
                                            }
                                        }
                                    }
                                }
                            });
                    }
                });
            });
        });
    }

    fn render_teams_tab(&mut self, ui: &mut egui::Ui) {
        ui.columns(2, |cols| {
            // Coluna Esquerda: Criar / Editar Equipe
            office_card_frame().show(&mut cols[0], |ui| {
                ui.set_min_width(ui.available_width());
                let title = if self.team_edit_id.is_some() {
                    "Editar Equipe"
                } else {
                    "Montar Nova Equipe"
                };
                ui.label(subheading_text(title, 16.0));
                ui.add_space(8.0);

                ui.label("Nome da Equipe:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.team_name_input)
                        .hint_text("Ex: Enfermagem UTI, Recepção, Plantão TI")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    ui.label("Buscar usuário AD ou máquina:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.team_member_search)
                            .hint_text("Nome, login ou setor...")
                            .desired_width(180.0),
                    );
                });
                ui.add_space(6.0);

                let q = self.team_member_search.to_lowercase();
                egui::ScrollArea::vertical()
                    .id_salt("team_members_picker")
                    .max_height(330.0)
                    .show(ui, |ui| {
                        for u in &self.ad_users {
                            if !q.is_empty()
                                && !u.username.to_lowercase().contains(&q)
                                && !u.display_name.to_lowercase().contains(&q)
                                && !u.department.to_lowercase().contains(&q)
                            {
                                continue;
                            }
                            let mut checked = self.team_members_selected.contains(&u.username);
                            let label = if u.display_name.is_empty() {
                                u.username.clone()
                            } else if u.department.is_empty() {
                                format!("{} ({})", u.display_name, u.username)
                            } else {
                                format!("{} ({}) • {}", u.display_name, u.username, u.department)
                            };
                            if ui.checkbox(&mut checked, label).changed() {
                                if checked {
                                    self.team_members_selected.insert(u.username.clone());
                                } else {
                                    self.team_members_selected.remove(&u.username);
                                }
                            }
                        }
                    });

                ui.add_space(10.0);
                ui.label(
                    RichText::new(format!(
                        "{} membro(s) selecionado(s)",
                        self.team_members_selected.len()
                    ))
                    .size(12.5)
                    .color(colors::TEXT_MUTED),
                );
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    let save_btn = egui::Button::new(
                        RichText::new("  Salvar Equipe  ").color(Color32::WHITE),
                    )
                    .fill(colors::ACCENT)
                    .rounding(Rounding::same(5.0));

                    if ui.add(save_btn).clicked() {
                        let name = self.team_name_input.trim().to_string();
                        if name.is_empty() {
                            self.set_banner("Informe o nome da equipe.", true);
                        } else if self.team_members_selected.is_empty() {
                            self.set_banner("Selecione pelo menos um usuário para a equipe.", true);
                        } else {
                            let id = self
                                .team_edit_id
                                .take()
                                .unwrap_or_else(|| format!("team-{}", Utc::now().timestamp_millis()));
                            let mut members: Vec<String> =
                                self.team_members_selected.iter().cloned().collect();
                            members.sort();
                            let team = TeamInfo {
                                id,
                                name: name.clone(),
                                members,
                                created_at: Utc::now(),
                            };
                            if let Ok(db) = self.state.db.lock() {
                                let _ = db.upsert_team(&team);
                            }
                            self.team_name_input.clear();
                            self.team_members_selected.clear();
                            self.set_banner(format!("Equipe '{}' salva!", name), false);
                            self.refresh_data();
                        }
                    }

                    if ui.button("Limpar").clicked() {
                        self.team_edit_id = None;
                        self.team_name_input.clear();
                        self.team_members_selected.clear();
                    }
                });
            });

            // Coluna Direita: Equipes Salvas
            office_card_frame().show(&mut cols[1], |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(subheading_text(
                    &format!("Equipes Cadastradas ({})", self.teams.len()),
                    16.0,
                ));
                ui.add_space(8.0);

                let mut edit_team: Option<TeamInfo> = None;
                let mut del_team_id: Option<String> = None;

                egui::ScrollArea::vertical()
                    .id_salt("saved_teams_scroll")
                    .max_height(460.0)
                    .show(ui, |ui| {
                        if self.teams.is_empty() {
                            ui.label(
                                RichText::new("Nenhuma equipe cadastrada ainda.")
                                    .color(colors::TEXT_MUTED),
                            );
                        }
                        for t in &self.teams {
                            egui::Frame::none()
                                .fill(colors::BG_SIDEBAR)
                                .stroke(egui::Stroke::new(1.0_f32, colors::BORDER))
                                .rounding(Rounding::same(6.0))
                                .inner_margin(egui::Margin::same(12.0))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.label(subheading_text(&t.name, 14.5));
                                    ui.label(
                                        RichText::new(format!(
                                            "{} membro(s): {}",
                                            t.members.len(),
                                            t.members.join(", ")
                                        ))
                                        .size(12.0)
                                        .color(colors::TEXT_MUTED),
                                    );
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        if ui.small_button("Editar").clicked() {
                                            edit_team = Some(t.clone());
                                        }
                                        if ui.small_button("Enviar Aviso").clicked() {
                                            self.target_choice = TargetChoice::Team;
                                            self.selected_team_id = Some(t.id.clone());
                                            self.active_tab = ActiveTab::Compose;
                                        }
                                        if ui
                                            .small_button(RichText::new("Excluir").color(colors::DANGER))
                                            .clicked()
                                        {
                                            del_team_id = Some(t.id.clone());
                                        }
                                    });
                                });
                            ui.add_space(6.0);
                        }
                    });

                if let Some(t) = edit_team {
                    self.team_edit_id = Some(t.id);
                    self.team_name_input = t.name;
                    self.team_members_selected = t.members.into_iter().collect();
                }
                if let Some(id) = del_team_id {
                    if let Ok(db) = self.state.db.lock() {
                        let _ = db.delete_team(&id);
                    }
                    self.refresh_data();
                }
            });
        });
    }

    fn render_stations_tab(&mut self, ui: &mut egui::Ui) {
        office_card_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height(ui.available_height());

            // Resumo de Usuários Ativos Online no topo
            let active_stations: Vec<&StationInfo> = self
                .stations
                .iter()
                .filter(|s| s.online || !s.logged_user.is_empty())
                .collect();

            ui.horizontal(|ui| {
                ui.label(subheading_text(
                    &format!("Usuários Ativos nas Estações ({})", active_stations.len()),
                    15.5,
                ));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.selectable_value(
                        &mut self.show_ad_users_list,
                        true,
                        format!("Usuários AD ({})", self.ad_users.len()),
                    );
                    ui.selectable_value(
                        &mut self.show_ad_users_list,
                        false,
                        format!("Estações ({})", self.stations.len()),
                    );
                });
            });
            ui.add_space(6.0);

            if !active_stations.is_empty() && !self.show_ad_users_list {
                egui::ScrollArea::horizontal()
                    .id_salt("active_users_strip")
                    .max_height(56.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for st in active_stations.iter().take(12) {
                                let user_display = if !st.user_full_name.is_empty() {
                                    format!("{} ({})", st.user_full_name, st.logged_user)
                                } else if !st.logged_user.is_empty() {
                                    st.logged_user.clone()
                                } else {
                                    "Sem sessão".to_string()
                                };
                                let badge_col = if st.online {
                                    colors::SUCCESS
                                } else {
                                    colors::TEXT_MUTED
                                };
                                egui::Frame::none()
                                    .fill(colors::ACCENT_SOFT)
                                    .stroke(egui::Stroke::new(1.0_f32, colors::BORDER))
                                    .rounding(Rounding::same(6.0))
                                    .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                                    .show(ui, |ui| {
                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new(format!("● {}", user_display))
                                                    .size(12.5)
                                                    .color(badge_col),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} • {} • {}",
                                                    st.hostname,
                                                    if st.ip_address.is_empty() { "-" } else { &st.ip_address },
                                                    st.ou_name
                                                ))
                                                .size(11.0)
                                                .color(colors::TEXT_MUTED),
                                            );
                                        });
                                    });
                            }
                        });
                    });
                ui.add_space(8.0);
            }

            ui.horizontal(|ui| {
                ui.label("Buscar:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.station_search)
                        .hint_text("Hostname, IP, nome, usuário ou OU...")
                        .desired_width(240.0),
                );
                if !self.show_ad_users_list {
                    ui.add_space(10.0);
                    ui.checkbox(&mut self.only_online, "Somente Online");
                    ui.checkbox(&mut self.only_with_user, "Com usuário ativo");
                    ui.add_space(10.0);

                    egui::ComboBox::from_label("OU")
                        .selected_text(if self.station_ou_filter.is_empty() {
                            "Todas as OUs".to_string()
                        } else {
                            self.station_ou_filter.clone()
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.station_ou_filter, String::new(), "Todas as OUs");
                            for ou in &self.ous {
                                ui.selectable_value(
                                    &mut self.station_ou_filter,
                                    ou.name.clone(),
                                    &ou.name,
                                );
                            }
                        });
                }
            });
            ui.add_space(10.0);

            let q = self.station_search.to_lowercase();

            if self.show_ad_users_list {
                let filtered_users: Vec<&AdUserInfo> = self
                    .ad_users
                    .iter()
                    .filter(|u| {
                        if q.is_empty() {
                            return true;
                        }
                        let hay = format!("{} {} {}", u.username, u.display_name, u.department)
                            .to_lowercase();
                        hay.contains(&q)
                    })
                    .collect();

                ui.label(
                    RichText::new(format!("Exibindo {} usuário(s) ativos do AD", filtered_users.len()))
                        .color(colors::TEXT_MUTED)
                        .size(12.5),
                );
                ui.add_space(6.0);

                egui::ScrollArea::both().show(ui, |ui| {
                    egui::Grid::new("ad_users_grid")
                        .striped(true)
                        .spacing([18.0, 8.0])
                        .show(ui, |ui| {
                            ui.label(subheading_text("Login (AD)", 13.5));
                            ui.label(subheading_text("Nome Completo", 13.5));
                            ui.label(subheading_text("Setor / Departamento", 13.5));
                            ui.label(subheading_text("DN", 13.5));
                            ui.end_row();

                            for u in filtered_users {
                                ui.label(&u.username);
                                ui.label(if u.display_name.is_empty() { "-" } else { &u.display_name });
                                ui.label(if u.department.is_empty() { "-" } else { &u.department });
                                ui.label(RichText::new(&u.distinguished_name).size(11.5).color(colors::TEXT_MUTED));
                                ui.end_row();
                            }
                        });
                });
                return;
            }

            let filtered: Vec<&StationInfo> = self
                .stations
                .iter()
                .filter(|st| {
                    if self.only_online && !st.online {
                        return false;
                    }
                    if self.only_with_user && st.logged_user.is_empty() {
                        return false;
                    }
                    if !self.station_ou_filter.is_empty() && st.ou_name != self.station_ou_filter {
                        return false;
                    }
                    if !q.is_empty() {
                        let hay = format!(
                            "{} {} {} {} {} {} {}",
                            st.hostname,
                            st.ip_address,
                            st.logged_user,
                            st.user_full_name,
                            st.user_department,
                            st.ou_name,
                            st.ou_dn
                        )
                        .to_lowercase();
                        if !hay.contains(&q) {
                            return false;
                        }
                    }
                    true
                })
                .collect();

            ui.label(
                RichText::new(format!("Exibindo {} estação(ões)", filtered.len()))
                    .color(colors::TEXT_MUTED)
                    .size(12.5),
            );
            ui.add_space(6.0);

            egui::ScrollArea::both().show(ui, |ui| {
                egui::Grid::new("stations_grid")
                    .striped(true)
                    .spacing([16.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(subheading_text("Status", 13.5));
                        ui.label(subheading_text("Hostname", 13.5));
                        ui.label(subheading_text("IP", 13.5));
                        ui.label(subheading_text("Usuário Conectado", 13.5));
                        ui.label(subheading_text("Setor (OU)", 13.5));
                        ui.label(subheading_text("Sistema", 13.5));
                        ui.label(subheading_text("Último Contato", 13.5));
                        ui.end_row();

                        for st in filtered {
                            let (st_label, st_color) = if st.online {
                                ("● Online", colors::SUCCESS)
                            } else {
                                ("○ Offline", colors::TEXT_MUTED)
                            };
                            let user_cell = if st.logged_user.is_empty() {
                                "-".to_string()
                            } else if !st.user_full_name.is_empty() {
                                format!("{} ({})", st.user_full_name, st.logged_user)
                            } else {
                                st.logged_user.clone()
                            };
                            ui.label(RichText::new(st_label).color(st_color));
                            ui.label(RichText::new(&st.hostname).color(colors::TEXT_PRIMARY));
                            ui.label(if st.ip_address.is_empty() { "-" } else { &st.ip_address });
                            ui.label(user_cell);
                            ui.label(&st.ou_name);
                            ui.label(&st.os);
                            ui.label(fmt_dt(st.last_seen));
                            ui.end_row();
                        }
                    });
            });
        });
    }

    fn render_history_tab(&mut self, ui: &mut egui::Ui) {
        let now = Utc::now();
        let mut ack_counts: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for a in &self.all_acks {
            *ack_counts.entry(a.notification_id.clone()).or_insert(0) += 1;
        }

        let mut col_scheduled: Vec<&NotificationPayload> = Vec::new();
        let mut col_sent: Vec<&NotificationPayload> = Vec::new();
        let mut col_done: Vec<&NotificationPayload> = Vec::new();
        let mut col_expired: Vec<&NotificationPayload> = Vec::new();

        for n in &self.notifications {
            let count = ack_counts.get(&n.id).copied().unwrap_or(0);
            if n.is_expired(now) {
                col_expired.push(n);
            } else if n.active && n.recurrence != Recurrence::Once {
                col_scheduled.push(n);
            } else if !n.active && count == 0 {
                col_sent.push(n);
            } else {
                col_done.push(n);
            }
        }

        let mut action_toggle: Option<(String, bool)> = None;
        let mut action_delete: Option<String> = None;
        let mut action_resend: Option<NotificationPayload> = None;

        let online_count = self.stations.iter().filter(|s| s.online).count();
        ui.columns(4, |kpis| {
            kpi_card(
                &mut kpis[0],
                "Estações Online",
                &online_count.to_string(),
                &format!("de {} cadastradas", self.stations.len()),
                colors::SUCCESS,
            );
            kpi_card(
                &mut kpis[1],
                "Agendados Ativos",
                &col_scheduled.len().to_string(),
                "Recorrentes em execução",
                colors::ACCENT,
            );
            kpi_card(
                &mut kpis[2],
                "Aguardando Leitura",
                &col_sent.len().to_string(),
                "Enviados sem confirmação",
                colors::WARNING,
            );
            kpi_card(
                &mut kpis[3],
                "Confirmados",
                &col_done.len().to_string(),
                &format!("{} expirado(s)", col_expired.len()),
                colors::TEXT_SECONDARY,
            );
        });
        ui.add_space(12.0);

        ui.horizontal(|ui| {
            ui.label(subheading_text("Quadro Kanban de Avisos", 16.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(primary_button("+ Novo Aviso").min_size(Vec2::new(130.0, 32.0)))
                    .clicked()
                {
                    self.active_tab = ActiveTab::Compose;
                }
            });
        });
        ui.add_space(8.0);

        ui.columns(4, |cols| {
            Self::render_kanban_column(
                &mut cols[0],
                "Agendados",
                colors::ACCENT,
                false,
                &col_scheduled,
                &ack_counts,
                &mut self.selected_notif_for_acks,
                &mut action_resend,
                &mut action_toggle,
                &mut action_delete,
            );
            Self::render_kanban_column(
                &mut cols[1],
                "Enviados",
                colors::WARNING,
                false,
                &col_sent,
                &ack_counts,
                &mut self.selected_notif_for_acks,
                &mut action_resend,
                &mut action_toggle,
                &mut action_delete,
            );
            Self::render_kanban_column(
                &mut cols[2],
                "Confirmados",
                colors::SUCCESS,
                false,
                &col_done,
                &ack_counts,
                &mut self.selected_notif_for_acks,
                &mut action_resend,
                &mut action_toggle,
                &mut action_delete,
            );
            Self::render_kanban_column(
                &mut cols[3],
                "Expirados",
                colors::DANGER,
                true,
                &col_expired,
                &ack_counts,
                &mut self.selected_notif_for_acks,
                &mut action_resend,
                &mut action_toggle,
                &mut action_delete,
            );
        });

        if let Some(notif) = action_resend {
            let st = self.state.clone();
            let banner = self.status_banner.clone();
            self.rt.spawn(async move {
                admin_server::scheduler::send_notification_to_targets(&st, &notif).await;
                if let Ok(mut b) = banner.lock() {
                    *b = Some((format!("Notificação '{}' reenviada!", notif.title), false));
                }
            });
        }
        if let Some((id, active)) = action_toggle {
            if let Ok(db) = self.state.db.lock() {
                let _ = db.set_notification_active(&id, active);
            }
            self.refresh_data();
        }
        if let Some(id) = action_delete {
            if let Ok(db) = self.state.db.lock() {
                let _ = db.delete_notification(&id);
            }
            if self.selected_notif_for_acks.as_deref() == Some(&id) {
                self.selected_notif_for_acks = None;
            }
            self.refresh_data();
        }

        // Painel inferior com detalhes das confirmações de leitura quando selecionado
        if self.selected_notif_for_acks.is_some() {
            ui.add_space(10.0);
            office_card_frame().show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(subheading_text("Confirmações de Leitura (Ciente)", 15.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Fechar Detalhes").clicked() {
                            self.selected_notif_for_acks = None;
                            self.refresh_data();
                        }
                    });
                });
                ui.add_space(6.0);
                if self.acks.is_empty() {
                    ui.label(
                        RichText::new("Nenhuma confirmação registrada para este aviso ainda.")
                            .color(colors::TEXT_MUTED),
                    );
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("kanban_acks_scroll")
                        .max_height(130.0)
                        .show(ui, |ui| {
                            egui::Grid::new("acks_grid")
                                .striped(true)
                                .spacing([16.0, 5.0])
                                .show(ui, |ui| {
                                    ui.label(subheading_text("Hostname", 12.5));
                                    ui.label(subheading_text("Usuário", 12.5));
                                    ui.label(subheading_text("Confirmado em", 12.5));
                                    ui.end_row();
                                    for a in &self.acks {
                                        ui.label(&a.hostname);
                                        ui.label(&a.logged_user);
                                        ui.label(fmt_dt(Some(a.ack_at)));
                                        ui.end_row();
                                    }
                                });
                        });
                }
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_kanban_column(
        ui: &mut egui::Ui,
        col_title: &str,
        accent_color: Color32,
        is_expired_col: bool,
        items: &[&NotificationPayload],
        ack_counts: &std::collections::HashMap<String, usize>,
        selected_notif_for_acks: &mut Option<String>,
        action_resend: &mut Option<NotificationPayload>,
        action_toggle: &mut Option<(String, bool)>,
        action_delete: &mut Option<String>,
    ) {
        office_card_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(4.0, 20.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, Rounding::same(2.0), accent_color);
                ui.add_space(6.0);
                ui.label(subheading_text(&format!("{} ({})", col_title, items.len()), 14.0));
            });
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(8.0);

            egui::ScrollArea::vertical()
                .id_salt(format!("kanban_col_{}", col_title))
                .max_height(440.0)
                .show(ui, |ui| {
                    if items.is_empty() {
                        ui.label(
                            RichText::new("Nenhum item nesta coluna.")
                                .size(12.5)
                                .color(colors::TEXT_MUTED),
                        );
                    }
                    for n in items {
                        let acks = ack_counts.get(&n.id).copied().unwrap_or(0);
                        subtle_card_frame().show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(subheading_text(&n.title, 13.5));
                            ui.label(
                                RichText::new(&n.message)
                                    .size(12.0)
                                    .color(colors::TEXT_MUTED),
                            );
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                let (pill_bg, pill_fg) = if is_expired_col {
                                    (colors::DANGER_SOFT, colors::DANGER)
                                } else if n.active {
                                    (colors::ACCENT_SOFT, colors::ACCENT_TEXT)
                                } else if acks > 0 {
                                    (colors::SUCCESS_SOFT, colors::SUCCESS)
                                } else {
                                    (colors::WARNING_SOFT, colors::WARNING)
                                };
                                status_pill(ui, &n.recurrence.label(), pill_bg, pill_fg);
                                status_pill(
                                    ui,
                                    &format!("{} leitura(s)", acks),
                                    colors::NEUTRAL_SOFT,
                                    colors::TEXT_SECONDARY,
                                );
                            });
                            ui.add_space(4.0);
                            let exp_info = match n.expires_at {
                                Some(e) if is_expired_col => {
                                    format!("Expirou em: {}", fmt_dt(Some(e)))
                                }
                                Some(e) => format!("Válido até: {}", fmt_dt(Some(e))),
                                None => "Sem expiração".to_string(),
                            };
                            ui.label(
                                RichText::new(format!(
                                    "{}  •  Enviado: {}  •  {}",
                                    n.target_scope.label(),
                                    fmt_dt(n.last_sent_at),
                                    exp_info
                                ))
                                .size(11.0)
                                .color(colors::TEXT_MUTED),
                            );
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                if !is_expired_col && ui.small_button("Reenviar").clicked() {
                                    *action_resend = Some((*n).clone());
                                }
                                if ui.small_button("Leituras").clicked() {
                                    *selected_notif_for_acks = Some(n.id.clone());
                                }
                                if !is_expired_col && n.recurrence != Recurrence::Once {
                                    let lbl = if n.active { "Pausar" } else { "Retomar" };
                                    if ui.small_button(lbl).clicked() {
                                        *action_toggle = Some((n.id.clone(), !n.active));
                                    }
                                }
                                if ui
                                    .small_button(RichText::new("Excluir").color(colors::DANGER))
                                    .clicked()
                                {
                                    *action_delete = Some(n.id.clone());
                                }
                            });
                        });
                        ui.add_space(8.0);
                    }
                });
        });
    }

    fn render_settings_tab(&mut self, ui: &mut egui::Ui) {
        office_card_frame().show(ui, |ui| {
            ui.set_max_width(640.0);
            ui.label(subheading_text("Configurações do Active Directory (LDAP)", 16.0));
            ui.add_space(8.0);

            ui.label("URL do Servidor LDAP:");
            ui.add(
                egui::TextEdit::singleline(&mut self.cfg_ldap_url)
                    .hint_text("ldap://HRMJSER004.hrmj.pa.org:389")
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(6.0);

            ui.label("Base DN:");
            ui.add(
                egui::TextEdit::singleline(&mut self.cfg_base_dn)
                    .hint_text("DC=hrmj,DC=pa,DC=org")
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(6.0);

            ui.label("Usuário AD (ex: glpi.server@hrmj.pa.org):");
            ui.add(
                egui::TextEdit::singleline(&mut self.cfg_username)
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(6.0);

            ui.label("Senha AD:");
            ui.add(
                egui::TextEdit::singleline(&mut self.cfg_password)
                    .password(true)
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(6.0);

            ui.label("Intervalo de sincronização (segundos):");
            ui.add(
                egui::TextEdit::singleline(&mut self.cfg_sync_interval)
                    .desired_width(120.0),
            );
            ui.add_space(12.0);

            let save_btn = egui::Button::new(
                RichText::new("  Salvar e Sincronizar AD  ")
                    .size(14.5)
                    .color(Color32::WHITE),
            )
            .fill(colors::ACCENT)
            .rounding(Rounding::same(6.0));

            if ui.add(save_btn).clicked() {
                let interval = self.cfg_sync_interval.trim().parse::<u64>().unwrap_or(300).max(30);
                let mut updated = self.rt.block_on(async { self.state.config.read().await.clone() });
                updated.active_directory.ldap_url = self.cfg_ldap_url.trim().to_string();
                updated.active_directory.base_dn = self.cfg_base_dn.trim().to_string();
                updated.active_directory.username = self.cfg_username.trim().to_string();
                updated.active_directory.password = self.cfg_password.clone();
                updated.active_directory.sync_interval_secs = interval;

                let save_path = app_data_dir().join("config.toml");
                if let Err(e) = updated.save_to_file(&save_path) {
                    self.set_banner(format!("Erro ao salvar config.toml: {}", e), true);
                } else {
                    self.rt.block_on(async {
                        *self.state.config.write().await = updated;
                    });
                    self.trigger_ad_sync();
                }
            }
        });
    }
}

fn resolve_config_path() -> PathBuf {
    if let Some(arg) = std::env::args().nth(1) {
        return PathBuf::from(arg);
    }
    let user_cfg = app_data_dir().join("config.toml");
    if user_cfg.exists() {
        return user_cfg;
    }
    let cwd = PathBuf::from("config.toml");
    if cwd.exists() {
        return cwd;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let beside_exe = parent.join("config.toml");
            if beside_exe.exists() {
                return beside_exe;
            }
        }
    }
    user_cfg
}

fn load_tray_icon() -> Option<Icon> {
    let (rgba, w, h) = load_tray_rgba()?;
    Icon::from_rgba(rgba, w, h).ok()
}

#[cfg(windows)]
fn show_window_win32(hwnd_val: isize) {
    if hwnd_val == 0 {
        return;
    }
    unsafe {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
        };
        let hwnd = hwnd_val as HWND;
        ShowWindow(hwnd, SW_SHOW);
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
}

#[cfg(not(windows))]
fn show_window_win32(_hwnd_val: isize) {}

fn run_app() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let config_path = resolve_config_path();
    let config = AppConfig::load_or_default(&config_path);

    let rt = Arc::new(Runtime::new()?);
    let state = rt.block_on(start_server(config))?;

    let egui_ctx_slot: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
    let hwnd_slot = Arc::new(AtomicIsize::new(0));
    let show_requested = Arc::new(Mutex::new(false));
    let allow_exit = Arc::new(Mutex::new(false));

    // Ícone na bandeja do Windows para manter o servidor em 2º plano ao fechar a janela
    let tray_menu = Menu::new();
    let item_open = MenuItem::new("Abrir Painel", true, None);
    let item_exit = MenuItem::new("Sair (Encerrar Servidor)", true, None);
    let open_id = item_open.id().clone();
    let exit_id = item_exit.id().clone();
    let _ = tray_menu.append(&item_open);
    let _ = tray_menu.append(&item_exit);

    let _tray_icon = load_tray_icon().and_then(|icon| {
        TrayIconBuilder::new()
            .with_menu(Box::new(tray_menu))
            .with_tooltip("HRMJ / IMS - Central de Notificações (Admin)")
            .with_icon(icon)
            .build()
            .ok()
    });

    // Thread para menu da bandeja
    let tray_ctx = egui_ctx_slot.clone();
    let tray_hwnd = hwnd_slot.clone();
    let tray_show = show_requested.clone();
    let tray_exit = allow_exit.clone();
    std::thread::spawn(move || {
        while let Ok(event) = MenuEvent::receiver().recv() {
            if event.id == open_id {
                if let Ok(mut s) = tray_show.lock() {
                    *s = true;
                }
                show_window_win32(tray_hwnd.load(Ordering::Relaxed));
                if let Ok(slot) = tray_ctx.lock() {
                    if let Some(ctx) = slot.as_ref() {
                        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(ViewportCommand::Focus);
                        ctx.request_repaint();
                    }
                }
            } else if event.id == exit_id {
                if let Ok(mut e) = tray_exit.lock() {
                    *e = true;
                }
                std::process::exit(0);
            }
        }
    });

    // Thread para clique esquerdo / duplo clique no ícone da bandeja
    let click_ctx = egui_ctx_slot.clone();
    let click_hwnd = hwnd_slot.clone();
    let click_show = show_requested.clone();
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
                if let Ok(mut s) = click_show.lock() {
                    *s = true;
                }
                show_window_win32(click_hwnd.load(Ordering::Relaxed));
                if let Ok(slot) = click_ctx.lock() {
                    if let Some(ctx) = slot.as_ref() {
                        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(ViewportCommand::Focus);
                        ctx.request_repaint();
                    }
                }
            }
        }
    });

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1180.0, 760.0])
        .with_min_inner_size([920.0, 600.0])
        .with_title("HRMJ / IMS - Central de Notificações Corporativas");
    if let Some(icon) = load_eframe_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "HRMJ Notificações Admin",
        options,
        Box::new(move |cc| {
            setup_outfit_theme(&cc.egui_ctx);
            Ok(Box::new(AdminPanelApp::new(
                rt,
                state,
                egui_ctx_slot,
                hwnd_slot,
                show_requested,
                allow_exit,
            )))
        }),
    )
    .map_err(|e| anyhow::anyhow!("Erro na interface nativa: {}", e))?;

    Ok(())
}

fn main() {
    if let Err(err) = run_app() {
        let msg = format!("Falha ao iniciar Central de Notificações Admin:\n\n{:#}", err);
        let log_path = app_data_dir().join("error.log");
        let _ = std::fs::write(&log_path, &msg);
        rfd::MessageDialog::new()
            .set_title("Erro - Central de Notificações HRMJ")
            .set_level(rfd::MessageLevel::Error)
            .set_description(&msg)
            .show();
        std::process::exit(1);
    }
}
