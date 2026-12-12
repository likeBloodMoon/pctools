//! The Windows 11 (Fluent) look.
//!
//! Colours follow WinUI's theme resources: a #202020 base with #2B2B2B cards
//! in dark mode, #F3F3F3 with near-white cards in light mode, and text at
//! the primary, secondary and tertiary steps. The accent is the user's own
//! Windows accent colour, and the light/dark choice follows Windows unless
//! the user picks one. Segoe UI is loaded from the Windows font folder at
//! start-up rather than bundled, so the app looks native and stays small.

use std::sync::{Arc, RwLock};

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, Theme, Vec2,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeChoice {
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub fn name(self) -> &'static str {
        match self {
            ThemeChoice::System => "system",
            ThemeChoice::Light => "light",
            ThemeChoice::Dark => "dark",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark]
            .into_iter()
            .find(|t| t.name().eq_ignore_ascii_case(name.trim()))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    /// Window and navigation background.
    pub base: Color32,
    /// Cards and settings rows.
    pub card: Color32,
    pub card_stroke: Color32,
    /// A subtle fill for hovered or selected list items.
    pub subtle: Color32,
    pub subtle_strong: Color32,
    pub divider: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub text3: Color32,
    /// The user's accent colour itself, used for focus and selection.
    pub accent: Color32,
    /// Accent fill for primary buttons (lighter in dark mode, as WinUI does).
    pub accent_fill: Color32,
    pub on_accent: Color32,
    /// Accent for text and icons on the base or card colour.
    pub accent_text: Color32,
    pub good: Color32,
    pub caution: Color32,
    pub bad: Color32,
    pub control: Color32,
    pub control_hover: Color32,
    pub control_stroke: Color32,
}

const DEFAULT_ACCENT: [u8; 3] = [0x00, 0x78, 0xD4];

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2]))
}

impl Palette {
    pub fn new(dark: bool, accent: [u8; 3]) -> Self {
        let rgb = Color32::from_rgb;
        if dark {
            Self {
                dark,
                base: rgb(0x20, 0x20, 0x20),
                card: rgb(0x2B, 0x2B, 0x2B),
                card_stroke: rgb(0x1C, 0x1C, 0x1C),
                subtle: Color32::from_white_alpha(10),
                subtle_strong: Color32::from_white_alpha(16),
                divider: rgb(0x36, 0x36, 0x36),
                text: rgb(0xFF, 0xFF, 0xFF),
                text2: rgb(0xC5, 0xC5, 0xC5),
                text3: rgb(0x9C, 0x9C, 0x9C),
                accent: Color32::from_rgb(accent[0], accent[1], accent[2]),
                accent_fill: mix(accent, [255, 255, 255], 0.45),
                on_accent: rgb(0x00, 0x00, 0x00),
                accent_text: mix(accent, [255, 255, 255], 0.55),
                good: rgb(0x6C, 0xCB, 0x5F),
                // Warmer and calmer than WinUI's #FCE100, which glares on
                // a large ring or meter.
                caution: rgb(0xF5, 0xC4, 0x51),
                bad: rgb(0xFF, 0x99, 0xA4),
                control: rgb(0x2D, 0x2D, 0x2D),
                control_hover: rgb(0x32, 0x32, 0x32),
                control_stroke: rgb(0x3A, 0x3A, 0x3A),
            }
        } else {
            Self {
                dark,
                base: rgb(0xF3, 0xF3, 0xF3),
                card: rgb(0xFB, 0xFB, 0xFB),
                card_stroke: rgb(0xE5, 0xE5, 0xE5),
                subtle: Color32::from_black_alpha(9),
                subtle_strong: Color32::from_black_alpha(15),
                divider: rgb(0xE5, 0xE5, 0xE5),
                text: rgb(0x1B, 0x1B, 0x1B),
                text2: rgb(0x61, 0x61, 0x61),
                text3: rgb(0x6E, 0x6E, 0x6E),
                accent: Color32::from_rgb(accent[0], accent[1], accent[2]),
                accent_fill: mix(accent, [0, 0, 0], 0.15),
                on_accent: rgb(0xFF, 0xFF, 0xFF),
                accent_text: mix(accent, [0, 0, 0], 0.25),
                good: rgb(0x0F, 0x74, 0x0F),
                caution: rgb(0x95, 0x58, 0x00),
                bad: rgb(0xC0, 0x2A, 0x1B),
                control: rgb(0xFB, 0xFB, 0xFB),
                control_hover: rgb(0xF5, 0xF5, 0xF5),
                control_stroke: rgb(0xE0, 0xE0, 0xE0),
            }
        }
    }

    /// The slightly recessed fill of a settings row's opened details.
    pub fn recessed(&self) -> Color32 {
        self.card.lerp_to_gamma(self.base, if self.dark { 0.45 } else { 0.55 })
    }

    /// The soft fill of a badge or count pill in `color`.
    pub fn tag_fill(&self, color: Color32) -> Color32 {
        color.gamma_multiply(if self.dark { 0.18 } else { 0.12 })
    }

    /// The tinted fill of an InfoBar in `color`.
    pub fn bar_fill(&self, color: Color32) -> Color32 {
        color.gamma_multiply(if self.dark { 0.12 } else { 0.10 })
    }
}

static PALETTE: RwLock<Option<Palette>> = RwLock::new(None);

/// The palette in use. Components read it rather than hard-coding colours.
pub fn p() -> Palette {
    PALETTE
        .read()
        .ok()
        .and_then(|p| *p)
        .unwrap_or_else(|| Palette::new(true, DEFAULT_ACCENT))
}

/// Corner radii, rounder than Windows 11's 8/4 for a softer look, and
/// nested so an inner shape never looks squarer than the one around it.
pub const HERO_RADIUS: u8 = 18;
pub const CARD_RADIUS: u8 = 14;
pub const ROW_RADIUS: u8 = 12;
pub const CONTROL_RADIUS: u8 = 8;
/// Checkboxes and other small squares.
pub const SMALL_RADIUS: u8 = 5;
pub const SEMIBOLD: &str = "semibold";

/// Applies the palette to egui's own widgets, so buttons, checkboxes and
/// text fields match without each page styling them.
pub fn apply(ctx: &egui::Context, choice: ThemeChoice) -> Palette {
    let system = pctools_win::appearance::system_appearance();
    let dark = match choice {
        ThemeChoice::Dark => true,
        ThemeChoice::Light => false,
        ThemeChoice::System => !system.light.unwrap_or(false),
    };
    let palette = Palette::new(dark, system.accent.unwrap_or(DEFAULT_ACCENT));
    if let Ok(mut slot) = PALETTE.write() {
        *slot = Some(palette);
    }

    let theme = if dark { Theme::Dark } else { Theme::Light };
    ctx.set_theme(theme);
    let pal = palette;
    ctx.style_mut_of(theme, |style| {
        let v = &mut style.visuals;
        *v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = pal.base;
        v.window_fill = pal.card;
        v.window_stroke = Stroke::new(1.0, pal.card_stroke);
        v.window_corner_radius = CornerRadius::same(CARD_RADIUS);
        v.menu_corner_radius = CornerRadius::same(CARD_RADIUS);
        v.window_shadow = Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(if dark { 90 } else { 40 }),
        };
        v.popup_shadow = Shadow {
            offset: [0, 4],
            blur: 16,
            spread: 0,
            color: Color32::from_black_alpha(if dark { 80 } else { 30 }),
        };
        v.faint_bg_color = pal.subtle;
        // egui's own transitions (menus, collapsing parts, scrolling).
        style.animation_time = if crate::motion::enabled() { 0.18 } else { 0.0 };
        v.extreme_bg_color = if dark {
            Color32::from_rgb(0x1C, 0x1C, 0x1C)
        } else {
            Color32::WHITE
        };
        v.hyperlink_color = pal.accent_text;
        v.selection.bg_fill = pal.accent_fill.gamma_multiply(if dark { 0.55 } else { 0.35 });
        v.selection.stroke = Stroke::new(1.0, pal.accent_text);
        v.widgets.hovered.fg_stroke = Stroke::new(1.0, pal.text);
        v.text_cursor.stroke = Stroke::new(2.0, pal.accent);
        v.warn_fg_color = pal.caution;
        v.error_fg_color = pal.bad;
        v.override_text_color = None;

        let r = CornerRadius::same(CONTROL_RADIUS);
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = pal.card;
        w.noninteractive.weak_bg_fill = pal.card;
        w.noninteractive.bg_stroke = Stroke::new(1.0, pal.divider);
        w.noninteractive.fg_stroke = Stroke::new(1.0, pal.text);
        w.noninteractive.corner_radius = r;
        for (state, fill) in [
            (&mut w.inactive, pal.control),
            (&mut w.hovered, pal.control_hover),
            (&mut w.active, pal.control),
            (&mut w.open, pal.control),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0, pal.control_stroke);
            state.fg_stroke = Stroke::new(1.0, pal.text);
            state.corner_radius = r;
            state.expansion = 0.0;
        }
        w.hovered.bg_stroke = Stroke::new(1.0, pal.control_stroke);
        // egui draws a focused widget in the active style: an accent edge
        // shows where focus is on controls that draw no ring of their own.
        w.active.bg_stroke = Stroke::new(1.0, pal.accent_text);

        let s = &mut style.spacing;
        s.item_spacing = Vec2::new(8.0, 8.0);
        s.button_padding = Vec2::new(12.0, 5.0);
        s.interact_size = Vec2::new(32.0, 32.0);
        s.icon_width = 18.0;
        s.icon_width_inner = 10.0;
        s.icon_spacing = 8.0;
        s.menu_margin = Margin::same(6);
        s.window_margin = Margin::same(16);

        style.text_styles = [
            (TextStyle::Heading, FontId::new(28.0, FontFamily::Name(SEMIBOLD.into()))),
            (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
        ]
        .into();
    });
    palette
}

/// Segoe UI (regular and semibold) and Cascadia Mono from the Windows font
/// folder when they exist, and Phosphor icons inside every family.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let dir = pctools_win::appearance::fonts_dir();
    let load = |file: &str| dir.as_ref().and_then(|d| std::fs::read(d.join(file)).ok());

    let regular = load("segoeui.ttf");
    let semibold = load("segoeuisb.ttf");
    let mono = load("CascadiaMono.ttf").or_else(|| load("consola.ttf"));

    if let Some(bytes) = regular {
        fonts.font_data.insert("segoe".into(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "segoe".into());
    }
    let semibold_name = if let Some(bytes) = semibold {
        fonts
            .font_data
            .insert("segoe-semibold".into(), Arc::new(FontData::from_owned(bytes)));
        "segoe-semibold"
    } else {
        // Off Windows (or without the file) headings use the default font.
        fonts
            .families
            .get(&FontFamily::Proportional)
            .and_then(|f| f.first())
            .map(|s| s.as_str())
            .unwrap_or("Ubuntu-Light")
    }
    .to_string();
    if let Some(bytes) = mono {
        fonts.font_data.insert("mono".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "mono".into());
    }

    let mut semibold_family = vec![semibold_name];
    semibold_family.extend(fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());
    fonts.families.insert(FontFamily::Name(SEMIBOLD.into()), semibold_family);

    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    // Filled icons as their own family, for the selected navigation item.
    fonts.font_data.insert(
        "phosphor-fill".into(),
        Arc::new(FontData::from_static(egui_phosphor::Variant::Fill.font_bytes())),
    );
    fonts
        .families
        .insert(FontFamily::Name("icons-fill".into()), vec!["phosphor-fill".into()]);
    // Icons also inside the semibold family, so a heading can start with one.
    if let Some(f) = fonts.families.get_mut(&FontFamily::Name(SEMIBOLD.into())) {
        f.push("phosphor".into());
    }
    ctx.set_fonts(fonts);
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

pub fn icon_fill(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons-fill".into()))
}

/// The app icon, 128 px, as raw RGBA so nothing has to decode it.
pub const ICON_RGBA: &[u8] = include_bytes!("../../../assets/pctools-128.rgba");

/// The window and taskbar icon.
pub fn window_icon() -> egui::IconData {
    egui::IconData {
        rgba: ICON_RGBA.to_vec(),
        width: 128,
        height: 128,
    }
}

/// The icon as a texture for the sidebar, made once.
pub fn logo(ctx: &egui::Context) -> egui::TextureHandle {
    static LOGO: std::sync::OnceLock<egui::TextureHandle> = std::sync::OnceLock::new();
    LOGO.get_or_init(|| {
        let image = egui::ColorImage::from_rgba_unmultiplied([128, 128], ICON_RGBA);
        ctx.load_texture("pctools-logo", image, egui::TextureOptions::LINEAR)
    })
    .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_and_light_palettes_differ_where_it_matters() {
        let d = Palette::new(true, DEFAULT_ACCENT);
        let l = Palette::new(false, DEFAULT_ACCENT);
        assert_eq!(d.base, Color32::from_rgb(0x20, 0x20, 0x20));
        assert_eq!(l.base, Color32::from_rgb(0xF3, 0xF3, 0xF3));
        assert!(d.text.r() > 200 && l.text.r() < 50);
        assert_eq!(d.accent, l.accent, "the accent itself is the user's colour in both");
    }

    #[test]
    fn accent_is_lightened_for_dark_mode_and_darkened_for_light() {
        let d = Palette::new(true, DEFAULT_ACCENT);
        let l = Palette::new(false, DEFAULT_ACCENT);
        let lum = |c: Color32| c.r() as u32 + c.g() as u32 + c.b() as u32;
        assert!(lum(d.accent_text) > lum(d.accent));
        assert!(lum(l.accent_text) < lum(l.accent));
    }

    /// WCAG 2 relative luminance of an sRGB colour.
    fn luminance(c: Color32) -> f64 {
        let channel = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// A premultiplied colour painted over an opaque one, as egui blends.
    fn over(top: Color32, under: Color32) -> Color32 {
        let keep = 1.0 - f32::from(top.a()) / 255.0;
        let mix = |t: u8, u: u8| (f32::from(t) + f32::from(u) * keep).round() as u8;
        Color32::from_rgb(mix(top.r(), under.r()), mix(top.g(), under.g()), mix(top.b(), under.b()))
    }

    #[test]
    fn every_text_colour_meets_wcag_aa_on_what_it_is_drawn_on() {
        // Most text in the app is 12 to 14 px, so everything is held to the
        // 4.5:1 that small text needs.
        for dark in [true, false] {
            let pal = Palette::new(dark, DEFAULT_ACCENT);
            let hovered_row = pal.card.lerp_to_gamma(pal.control_hover, 0.5);
            let striped = over(pal.subtle, pal.card);
            let surfaces = [
                ("base", pal.base),
                ("card", pal.card),
                ("hovered row", hovered_row),
                ("row details", pal.recessed()),
                ("table stripe", striped),
            ];
            let texts = [
                ("text", pal.text),
                ("text2", pal.text2),
                ("text3", pal.text3),
                ("accent_text", pal.accent_text),
                ("good", pal.good),
                ("caution", pal.caution),
                ("bad", pal.bad),
            ];
            let mut checks = Vec::new();
            for (t, color) in texts {
                for (s, surface) in surfaces {
                    checks.push((format!("{t} on {s}"), color, surface));
                }
            }
            // Badges, count pills and InfoBars, each on its own tint. A grey
            // badge writes in text2 (see ui::badge).
            for (t, color) in [
                ("accent_text", pal.accent_text),
                ("good", pal.good),
                ("caution", pal.caution),
                ("bad", pal.bad),
                ("text3", pal.text3),
            ] {
                let ink = if color == pal.text3 { pal.text2 } else { color };
                for (s, surface) in [("card", pal.card), ("hovered row", hovered_row), ("row details", pal.recessed())] {
                    checks.push((format!("{t} badge on {s}"), ink, over(pal.tag_fill(color), surface)));
                }
                for (s, surface) in [("base", pal.base), ("card", pal.card), ("row details", pal.recessed())] {
                    let bar = over(pal.bar_fill(color), surface);
                    checks.push((format!("text on a {t} InfoBar on {s}"), pal.text, bar));
                    checks.push((format!("text2 on a {t} InfoBar on {s}"), pal.text2, bar));
                }
            }
            for (name, ink, surface) in checks {
                let ratio = contrast(ink, surface);
                assert!(
                    ratio >= 4.5,
                    "{} theme: {name} is {ratio:.2}:1",
                    if dark { "dark" } else { "light" }
                );
            }
        }
    }

    #[test]
    fn contrast_matches_known_values() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 1e-9);
        assert!((contrast(Color32::WHITE, Color32::WHITE) - 1.0).abs() < 1e-9);
        // #767676 on white is the classic lightest grey that passes AA.
        let grey = Color32::from_rgb(0x76, 0x76, 0x76);
        assert!((contrast(grey, Color32::WHITE) - 4.54).abs() < 0.01);
    }
}
