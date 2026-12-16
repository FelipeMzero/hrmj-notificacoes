use base64::Engine;
use egui::{Color32, ColorImage, Context, FontData, FontDefinitions, FontFamily, RichText, Rounding, Stroke, TextureHandle, TextureOptions, Visuals};

pub const OUTFIT_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Outfit-Regular.ttf");
pub const OUTFIT_MEDIUM: &[u8] = include_bytes!("../../../assets/fonts/Outfit-Medium.ttf");
pub const OUTFIT_SEMIBOLD: &[u8] = include_bytes!("../../../assets/fonts/Outfit-SemiBold.ttf");
pub const OUTFIT_BOLD: &[u8] = include_bytes!("../../../assets/fonts/Outfit-Bold.ttf");

pub const LOGO_HRMJ: &[u8] = include_bytes!("../../../logo/hrmj.png");
pub const LOGO_IMS: &[u8] = include_bytes!("../../../logo/ims.png");

/// Paleta corporativa HRMJ / IMS.
pub mod colors {
    use egui::Color32;

    pub const BG_PRIMARY: Color32 = Color32::from_rgb(15, 23, 42);      // #0F172A
    pub const BG_CARD: Color32 = Color32::from_rgb(30, 41, 59);         // #1E293B
    pub const BG_INPUT: Color32 = Color32::from_rgb(15, 23, 42);        // #0F172A
    pub const BORDER: Color32 = Color32::from_rgb(51, 65, 85);          // #334155
    pub const ACCENT: Color32 = Color32::from_rgb(14, 165, 233);        // #0EA5E9 (Sky Blue)
    pub const ACCENT_HOVER: Color32 = Color32::from_rgb(56, 189, 248);  // #38BDF8
    pub const SUCCESS: Color32 = Color32::from_rgb(34, 197, 94);        // #22C55E
    pub const WARNING: Color32 = Color32::from_rgb(245, 158, 11);       // #F59E0B
    pub const DANGER: Color32 = Color32::from_rgb(239, 68, 68);         // #EF4444
    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(248, 250, 252); // #F8FAFC
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(148, 163, 184);   // #94A3B8
}

/// Configura a fonte Outfit e o tema visual corporativo no contexto egui.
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

    let mut visuals = Visuals::dark();
    visuals.window_fill = colors::BG_PRIMARY;
    visuals.panel_fill = colors::BG_PRIMARY;
    visuals.faint_bg_color = colors::BG_CARD;
    visuals.extreme_bg_color = colors::BG_INPUT;
    visuals.widgets.noninteractive.bg_fill = colors::BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, colors::BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, colors::TEXT_PRIMARY);
    visuals.widgets.inactive.bg_fill = colors::BG_CARD;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, colors::BORDER);
    visuals.widgets.inactive.rounding = Rounding::same(6.0);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(51, 65, 85);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, colors::ACCENT);
    visuals.widgets.hovered.rounding = Rounding::same(6.0);
    visuals.widgets.active.bg_fill = colors::ACCENT;
    visuals.widgets.active.rounding = Rounding::same(6.0);
    visuals.selection.bg_fill = colors::ACCENT;
    visuals.window_rounding = Rounding::same(10.0);

    ctx.set_visuals(visuals);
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
