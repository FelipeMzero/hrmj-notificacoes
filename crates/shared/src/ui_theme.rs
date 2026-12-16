use base64::Engine;
use egui::{
    Color32, ColorImage, Context, FontData, FontDefinitions, FontFamily, RichText, Rounding,
    Stroke, TextureHandle, TextureOptions, Visuals,
};

pub const OUTFIT_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Outfit-Regular.ttf");
pub const OUTFIT_MEDIUM: &[u8] = include_bytes!("../../../assets/fonts/Outfit-Medium.ttf");
pub const OUTFIT_SEMIBOLD: &[u8] = include_bytes!("../../../assets/fonts/Outfit-SemiBold.ttf");
pub const OUTFIT_BOLD: &[u8] = include_bytes!("../../../assets/fonts/Outfit-Bold.ttf");

pub const LOGO_HRMJ: &[u8] = include_bytes!("../../../logo/hrmj.png");
pub const LOGO_IMS: &[u8] = include_bytes!("../../../logo/ims.png");

/// Paleta corporativa clara (estilo Microsoft Office / Fluent Light).
pub mod colors {
    use egui::Color32;

    pub const BG_PRIMARY: Color32 = Color32::from_rgb(243, 242, 241);   // #F3F2F1 (Canvas Office)
    pub const BG_SIDEBAR: Color32 = Color32::from_rgb(250, 249, 248);   // #FAF9F8 (Menu lateral)
    pub const BG_CARD: Color32 = Color32::from_rgb(255, 255, 255);      // #FFFFFF (Cards e cabeçalho)
    pub const BG_INPUT: Color32 = Color32::from_rgb(255, 255, 255);     // #FFFFFF (Campos de texto)
    pub const BORDER: Color32 = Color32::from_rgb(225, 223, 221);       // #E1DFDD (Divisores sutis)
    pub const BORDER_STRONG: Color32 = Color32::from_rgb(180, 178, 176);
    pub const ACCENT: Color32 = Color32::from_rgb(15, 108, 189);        // #0F6CBD (Azul corporativo Office)
    pub const ACCENT_HOVER: Color32 = Color32::from_rgb(17, 94, 163);   // #115EA3
    pub const ACCENT_SOFT: Color32 = Color32::from_rgb(235, 243, 252);  // #EBF3FC (Item ativo no menu)
    pub const SUCCESS: Color32 = Color32::from_rgb(16, 124, 16);        // #107C10
    pub const WARNING: Color32 = Color32::from_rgb(197, 118, 0);        // #C57600
    pub const DANGER: Color32 = Color32::from_rgb(197, 15, 31);         // #C50F1F
    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(36, 36, 36);    // #242424
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(97, 97, 97);      // #616161
}

/// Configura a fonte Outfit e o tema claro corporativo estilo Office no contexto egui.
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

    let mut visuals = Visuals::light();
    visuals.window_fill = colors::BG_PRIMARY;
    visuals.panel_fill = colors::BG_PRIMARY;
    visuals.faint_bg_color = Color32::from_rgb(248, 248, 248);
    visuals.extreme_bg_color = colors::BG_INPUT;

    visuals.widgets.noninteractive.bg_fill = colors::BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, colors::BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, colors::TEXT_PRIMARY);

    visuals.widgets.inactive.bg_fill = colors::BG_CARD;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, colors::BORDER_STRONG);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, colors::TEXT_PRIMARY);
    visuals.widgets.inactive.rounding = Rounding::same(5.0);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(237, 235, 233);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, colors::ACCENT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, colors::TEXT_PRIMARY);
    visuals.widgets.hovered.rounding = Rounding::same(5.0);

    visuals.widgets.active.bg_fill = colors::ACCENT_SOFT;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, colors::ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, colors::ACCENT);
    visuals.widgets.active.rounding = Rounding::same(5.0);

    visuals.selection.bg_fill = colors::ACCENT;
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.window_rounding = Rounding::same(8.0);

    ctx.set_visuals(visuals);
}

/// Frame de cartão branco estilo Office.
pub fn office_card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(colors::BG_CARD)
        .stroke(Stroke::new(1.0_f32, colors::BORDER))
        .rounding(Rounding::same(8.0))
        .inner_margin(egui::Margin::same(18.0))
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
