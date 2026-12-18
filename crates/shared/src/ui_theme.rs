use base64::Engine;
use egui::{
    epaint::Shadow, Color32, ColorImage, Context, FontData, FontDefinitions, FontFamily, RichText,
    Rounding, Stroke, TextureHandle, TextureOptions, Vec2, Visuals,
};

pub const OUTFIT_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Outfit-Regular.ttf");
pub const OUTFIT_MEDIUM: &[u8] = include_bytes!("../../../assets/fonts/Outfit-Medium.ttf");
pub const OUTFIT_SEMIBOLD: &[u8] = include_bytes!("../../../assets/fonts/Outfit-SemiBold.ttf");
pub const OUTFIT_BOLD: &[u8] = include_bytes!("../../../assets/fonts/Outfit-Bold.ttf");

pub const LOGO_HRMJ: &[u8] = include_bytes!("../../../logo/hrmj.png");
pub const LOGO_IMS: &[u8] = include_bytes!("../../../logo/ims.png");

/// Paleta corporativa refinada (Microsoft Fluent 2 Light).
pub mod colors {
    use egui::Color32;

    pub const BG_PRIMARY: Color32 = Color32::from_rgb(245, 246, 248);   // #F5F6F8 (Canvas suave)
    pub const BG_SIDEBAR: Color32 = Color32::from_rgb(255, 255, 255);   // #FFFFFF (Sidebar limpa)
    pub const BG_CARD: Color32 = Color32::from_rgb(255, 255, 255);      // #FFFFFF (Cartões)
    pub const BG_SUBTLE: Color32 = Color32::from_rgb(249, 250, 251);    // #F9FAFB (Sub-cards)
    pub const BG_INPUT: Color32 = Color32::from_rgb(249, 250, 251);     // #F9FAFB (Inputs)
    pub const BORDER: Color32 = Color32::from_rgb(229, 231, 235);       // #E5E7EB
    pub const BORDER_STRONG: Color32 = Color32::from_rgb(209, 213, 219);// #D1D5DB

    pub const ACCENT: Color32 = Color32::from_rgb(15, 108, 189);        // #0F6CBD (Azul corporativo)
    pub const ACCENT_HOVER: Color32 = Color32::from_rgb(17, 94, 163);   // #115EA3
    pub const ACCENT_SOFT: Color32 = Color32::from_rgb(239, 246, 255);  // #EFF6FF
    pub const ACCENT_TEXT: Color32 = Color32::from_rgb(29, 78, 216);    // #1D4ED8

    pub const SUCCESS: Color32 = Color32::from_rgb(21, 128, 61);        // #15803D
    pub const SUCCESS_SOFT: Color32 = Color32::from_rgb(220, 252, 231); // #DCFCE7
    pub const WARNING: Color32 = Color32::from_rgb(180, 83, 9);         // #B45309
    pub const WARNING_SOFT: Color32 = Color32::from_rgb(254, 243, 199); // #FEF3C7
    pub const DANGER: Color32 = Color32::from_rgb(185, 28, 28);         // #B91C1C
    pub const DANGER_SOFT: Color32 = Color32::from_rgb(254, 226, 226);  // #FEE2E2
    pub const NEUTRAL_SOFT: Color32 = Color32::from_rgb(243, 244, 246); // #F3F4F6

    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(17, 24, 39);    // #111827
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(55, 65, 81);  // #374151
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(107, 114, 128);   // #6B7280
}

/// Configura a fonte Outfit e o tema claro corporativo Fluent 2 no contexto egui.
pub fn setup_outfit_theme(ctx: &Context) {
    let mut fonts = FontDefinitions::default();

    fonts.font_data.insert(
        "outfit_regular".to_owned(),
        FontData::from_static(OUTFIT_REGULAR),
    );
    fonts.font_data.insert(
        "outfit_medium".to_owned(),
        FontData::from_static(OUTFIT_MEDIUM),
    );
    fonts.font_data.insert(
        "outfit_semibold".to_owned(),
        FontData::from_static(OUTFIT_SEMIBOLD),
    );
    fonts.font_data.insert(
        "outfit_bold".to_owned(),
        FontData::from_static(OUTFIT_BOLD),
    );

    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "outfit_regular".to_owned());

    fonts
        .families
        .entry(FontFamily::Name("OutfitMedium".into()))
        .or_default()
        .push("outfit_medium".to_owned());

    fonts
        .families
        .entry(FontFamily::Name("OutfitSemiBold".into()))
        .or_default()
        .push("outfit_semibold".to_owned());

    fonts
        .families
        .entry(FontFamily::Name("OutfitBold".into()))
        .or_default()
        .push("outfit_bold".to_owned());

    ctx.set_fonts(fonts);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(10.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.window_margin = egui::Margin::same(14.0);
    ctx.set_style(style);

    let mut visuals = Visuals::light();
    visuals.window_fill = colors::BG_PRIMARY;
    visuals.panel_fill = colors::BG_PRIMARY;
    visuals.faint_bg_color = colors::BG_SUBTLE;
    visuals.extreme_bg_color = colors::BG_INPUT;

    visuals.widgets.noninteractive.bg_fill = colors::BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, colors::BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, colors::TEXT_PRIMARY);
    visuals.widgets.noninteractive.rounding = Rounding::same(6.0);

    visuals.widgets.inactive.bg_fill = colors::BG_CARD;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, colors::BORDER_STRONG);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, colors::TEXT_PRIMARY);
    visuals.widgets.inactive.rounding = Rounding::same(6.0);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(243, 244, 246);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, colors::ACCENT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, colors::TEXT_PRIMARY);
    visuals.widgets.hovered.rounding = Rounding::same(6.0);

    visuals.widgets.active.bg_fill = colors::ACCENT_SOFT;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, colors::ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, colors::ACCENT);
    visuals.widgets.active.rounding = Rounding::same(6.0);

    visuals.selection.bg_fill = colors::ACCENT;
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.window_rounding = Rounding::same(8.0);

    ctx.set_visuals(visuals);
}

/// Frame de cartão branco corporativo com elevação sutil.
pub fn office_card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(colors::BG_CARD)
        .stroke(Stroke::new(1.0_f32, colors::BORDER))
        .rounding(Rounding::same(10.0))
        .shadow(Shadow {
            offset: Vec2::new(0.0, 2.0),
            blur: 8.0,
            spread: 0.0,
            color: Color32::from_black_alpha(12),
        })
        .inner_margin(egui::Margin::same(18.0))
}

/// Sub-cartão para itens internos (ex: cards Kanban / Equipes).
pub fn subtle_card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(colors::BG_SUBTLE)
        .stroke(Stroke::new(1.0_f32, colors::BORDER))
        .rounding(Rounding::same(8.0))
        .inner_margin(egui::Margin::same(12.0))
}

/// Pílula semântica arredondada para status, tags e contadores.
pub fn status_pill(ui: &mut egui::Ui, text: &str, bg: Color32, fg: Color32) {
    egui::Frame::none()
        .fill(bg)
        .rounding(Rounding::same(99.0))
        .inner_margin(egui::Margin::symmetric(9.0, 3.0))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .family(FontFamily::Name("OutfitMedium".into()))
                    .size(11.5)
                    .color(fg),
            );
        });
}

/// Cartão de indicador numérico (KPI) para o topo do painel Admin.
pub fn kpi_card(ui: &mut egui::Ui, title: &str, value: &str, subtitle: &str, accent: Color32) {
    office_card_frame()
        .inner_margin(egui::Margin::symmetric(16.0, 12.0))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(4.0, 38.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, Rounding::same(2.0), accent);
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(title)
                            .family(FontFamily::Name("OutfitMedium".into()))
                            .size(12.0)
                            .color(colors::TEXT_MUTED),
                    );
                    ui.label(
                        RichText::new(value)
                            .family(FontFamily::Name("OutfitBold".into()))
                            .size(22.0)
                            .color(colors::TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new(subtitle)
                            .size(11.5)
                            .color(colors::TEXT_MUTED),
                    );
                });
            });
        });
}

pub fn primary_button(text: &str) -> egui::Button<'_> {
    egui::Button::new(
        RichText::new(text)
            .family(FontFamily::Name("OutfitSemiBold".into()))
            .size(13.5)
            .color(Color32::WHITE),
    )
    .fill(colors::ACCENT)
    .stroke(Stroke::NONE)
    .rounding(Rounding::same(6.0))
}

pub fn secondary_button(text: &str) -> egui::Button<'_> {
    egui::Button::new(
        RichText::new(text)
            .family(FontFamily::Name("OutfitMedium".into()))
            .size(13.0)
            .color(colors::TEXT_PRIMARY),
    )
    .fill(colors::BG_CARD)
    .stroke(Stroke::new(1.0_f32, colors::BORDER_STRONG))
    .rounding(Rounding::same(6.0))
}

pub fn danger_button(text: &str) -> egui::Button<'_> {
    egui::Button::new(
        RichText::new(text)
            .family(FontFamily::Name("OutfitMedium".into()))
            .size(12.5)
            .color(colors::DANGER),
    )
    .fill(colors::DANGER_SOFT)
    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(252, 165, 165)))
    .rounding(Rounding::same(6.0))
}

/// Decodifica o logo HRMJ em IconData (64x64) para a barra de título e barra de tarefas.
pub fn load_eframe_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(LOGO_HRMJ).ok()?;
    let resized = img.resize_exact(64, 64, image::imageops::FilterType::Lanczos3);
    let rgba = resized.to_rgba8();
    Some(egui::IconData {
        rgba: rgba.into_raw(),
        width: 64,
        height: 64,
    })
}

/// Decodifica o logo HRMJ em RGBA 32x32 para o ícone da bandeja do sistema.
pub fn load_tray_rgba() -> Option<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(LOGO_HRMJ).ok()?;
    let resized = img.resize_exact(32, 32, image::imageops::FilterType::Lanczos3);
    let rgba = resized.to_rgba8();
    Some((rgba.into_raw(), 32, 32))
}

/// Decodifica bytes de imagem (PNG/JPEG/WebP) em uma textura egui.
pub fn load_texture_from_bytes(ctx: &Context, name: &str, bytes: &[u8]) -> Option<TextureHandle> {
    let img = image::load_from_memory(bytes).ok()?;
    let size = [img.width() as usize, img.height() as usize];
    let rgba = img.to_rgba8();
    let color_image = ColorImage::from_rgba_unmultiplied(size, rgba.as_flat_samples().as_slice());
    Some(ctx.load_texture(name, color_image, TextureOptions::LINEAR))
}

/// Decodifica uma string base64 em uma textura egui.
pub fn load_texture_from_base64(ctx: &Context, name: &str, b64: &str) -> Option<TextureHandle> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    load_texture_from_bytes(ctx, name, &bytes)
}

pub fn heading_text(text: &str, size: f32) -> RichText {
    RichText::new(text)
        .family(FontFamily::Name("OutfitBold".into()))
        .size(size)
        .color(colors::TEXT_PRIMARY)
}

pub fn subheading_text(text: &str, size: f32) -> RichText {
    RichText::new(text)
        .family(FontFamily::Name("OutfitSemiBold".into()))
        .size(size)
        .color(colors::TEXT_PRIMARY)
}
