//! Colours and fonts.

use crate::settings::{Settings, Theme};
use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, Shadow, Stroke, TextStyle, vec2};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Colors {
    pub text: Color32,
    pub bright: Color32,
    /// Names and icons around the notes.
    pub muted: Color32,
    pub dim: Color32,
    pub line: Color32,
    pub accent: Color32,
    pub code: Color32,
    pub highlight: Color32,
    /// Behind notes.
    pub panel: Color32,
    /// Behind what is next to them.
    pub side: Color32,
    /// Behind what is in front of them.
    pub window: Color32,
    pub hover: Color32,
    pub active: Color32,
    pub selection: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub const DARK: Colors = Colors {
    text: rgb(0xd9dbdd),
    bright: rgb(0xf3f4f5),
    muted: rgb(0xaeb2b6),
    dim: rgb(0x74797e),
    line: rgb(0x34373a),
    accent: rgb(0x6fc7ae),
    code: rgb(0x292b2e),
    highlight: rgb(0x5f5622),
    panel: rgb(0x1c1d1f),
    side: rgb(0x242628),
    window: rgb(0x26282a),
    hover: rgb(0x2e3134),
    active: rgb(0x393d40),
    selection: rgb(0x2d5a4e),
};

pub const LIGHT: Colors = Colors {
    text: rgb(0x26292c),
    bright: rgb(0x0f1113),
    muted: rgb(0x565b60),
    dim: rgb(0x92979c),
    line: rgb(0xe2e4e6),
    accent: rgb(0x1b7d66),
    code: rgb(0xf3f4f5),
    highlight: rgb(0xffefa0),
    panel: rgb(0xffffff),
    side: rgb(0xf5f6f7),
    window: rgb(0xffffff),
    hover: rgb(0xebedee),
    active: rgb(0xe0e3e5),
    selection: rgb(0xbfe3d9),
};

/// The usual colors with another accent, made light or dark enough to be read. It is given as
/// six hexadecimal digits.
pub fn colors(dark: bool, accent: Option<&str>) -> Colors {
    let usual = if dark { DARK } else { LIGHT };
    let Some(wanted) = accent.and_then(|a| u32::from_str_radix(a, 16).ok()).map(rgb) else { return usual };
    let mix = |a: Color32, b: Color32, part: f32| a.lerp_to_gamma(b, part);
    let mut accent = wanted;
    for step in 1..=20 {
        if contrast(accent, usual.panel) >= 4.0 {
            break;
        }
        accent = mix(wanted, if dark { Color32::WHITE } else { Color32::BLACK }, step as f32 / 20.0);
    }
    Colors { accent, selection: mix(usual.panel, accent, if dark { 0.38 } else { 0.28 }), ..usual }
}

/// How well one color can be read on another, from 1 to 21.
fn contrast(a: Color32, b: Color32) -> f32 {
    let light = |c: Color32| {
        let c = egui::Rgba::from(c);
        0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b() + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

/// The colors in use.
pub fn now(ctx: &egui::Context) -> Colors {
    let dark = ctx.theme() == egui::Theme::Dark;
    ctx.data(|d| d.get_temp::<[Colors; 2]>(egui::Id::new("colors"))).map_or(if dark { DARK } else { LIGHT }, |c| c[usize::from(dark)])
}

/// How notes are drawn.
#[derive(Clone, Copy)]
pub struct Look {
    pub colors: Colors,
    pub size: f32,
    pub width: f32,
    pub live: bool,
    /// Whether pictures from the web are loaded.
    pub web: bool,
    /// Whether lines only end where the text says so.
    pub strict: bool,
}

pub const INTER: &[u8] = include_bytes!("../fonts/Inter-Regular.otf");
pub const INTER_BOLD: &[u8] = include_bytes!("../fonts/Inter-SemiBold.otf");

impl Look {
    pub fn new(ctx: &egui::Context, settings: &Settings) -> Look {
        let width = if settings.vault.narrow { settings.line_width } else { f32::INFINITY };
        Look { colors: now(ctx), size: settings.text_size, width, live: settings.live(), web: settings.web_pictures, strict: settings.vault.strict }
    }

    pub fn heading(&self, level: u8) -> f32 {
        self.size * [1.0, 1.75, 1.48, 1.29, 1.13, 1.0, 1.0][usize::from(level.min(6))]
    }
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// Gives everything its colors.
pub fn paint(ctx: &egui::Context, accent: Option<&str>) {
    for (theme, c) in [(egui::Theme::Dark, colors(true, accent)), (egui::Theme::Light, colors(false, accent))] {
        ctx.style_mut_of(theme, |s| {
            let v = &mut s.visuals;
            v.panel_fill = c.panel;
            v.window_fill = c.window;
            v.window_stroke = Stroke::new(1.0, c.line);
            v.window_corner_radius = 10.into();
            v.menu_corner_radius = 8.into();
            v.window_shadow = Shadow { offset: [0, 10], blur: 32, spread: 0, color: Color32::from_black_alpha(if v.dark_mode { 110 } else { 40 }) };
            v.popup_shadow = Shadow { offset: [0, 5], blur: 16, spread: 0, color: Color32::from_black_alpha(if v.dark_mode { 90 } else { 30 }) };
            v.extreme_bg_color = c.code;
            v.text_edit_bg_color = Some(c.panel);
            v.faint_bg_color = c.hover;
            v.selection.bg_fill = c.selection;
            v.selection.stroke = Stroke::new(1.0, c.accent);
            v.hyperlink_color = c.accent;
            v.text_cursor.stroke = Stroke::new(1.5, c.accent);
            v.weak_text_color = Some(c.dim);
            v.error_fg_color = if v.dark_mode { rgb(0xf0807a) } else { rgb(0xc23b34) };
            v.warn_fg_color = if v.dark_mode { rgb(0xe5a95c) } else { rgb(0xa8640f) };
            v.widgets.noninteractive.fg_stroke.color = c.text;
            v.widgets.noninteractive.bg_stroke.color = c.line;
            for (w, fill, text, edge) in [(&mut v.widgets.inactive, c.active, c.text, c.line), (&mut v.widgets.hovered, c.active, c.bright, c.dim), (&mut v.widgets.active, c.hover, c.bright, c.accent), (&mut v.widgets.open, c.active, c.bright, c.line)] {
                (w.weak_bg_fill, w.bg_fill, w.fg_stroke.color) = (fill, fill, text);
                (w.expansion, w.corner_radius) = (0.0, 6.into());
                w.bg_stroke = Stroke::new(1.0, edge);
            }
        });
    }
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("colors"), [colors(false, accent), colors(true, accent)]));
}

/// Call once, before anything is drawn.
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    };
    add("inter", INTER);
    add("inter-bold", INTER_BOLD);
    add("icons", include_bytes!("../fonts/Lucide-subset.ttf"));
    // Brings code to the same line as the text around it.
    if let Some(code) = fonts.font_data.get_mut("Hack") {
        Arc::make_mut(code).tweak.y_offset_factor += 0.1;
    }
    let normal = fonts.families.get_mut(&FontFamily::Proportional).unwrap();
    // The fonts that were there stay as a fallback, mostly for symbols.
    let mut strong = normal.clone();
    normal.insert(0, "inter".into());
    strong.insert(0, "inter-bold".into());
    fonts.families.insert(FontFamily::Name("bold".into()), strong);
    fonts.families.insert(FontFamily::Name("icons".into()), vec!["icons".into(), "inter".into()]);
    fonts.families.get_mut(&FontFamily::Monospace).unwrap().push("inter".into());
    ctx.set_fonts(fonts);
    paint(ctx, None);
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        ctx.style_mut_of(theme, |s| {
            s.spacing.interact_size.y = 26.0;
            s.spacing.item_spacing.y = 4.0;
            s.spacing.button_padding = vec2(10.0, 5.0);
            s.spacing.menu_margin = 6.into();
            s.interaction.selectable_labels = false;
            s.interaction.tooltip_delay = 0.4;
            for (style, size) in [(TextStyle::Body, 13.5), (TextStyle::Button, 13.0), (TextStyle::Small, 11.5), (TextStyle::Heading, 20.0)] {
                s.text_styles.insert(style, FontId::proportional(size));
            }
        });
    }
}

/// Makes everything larger, and does without what only a mouse can do.
pub fn for_fingers(ctx: &egui::Context) {
    ctx.all_styles_mut(|s| {
        s.spacing.interact_size.y = 42.0;
        s.spacing.button_padding = vec2(14.0, 9.0);
        s.spacing.item_spacing.y = 6.0;
        s.interaction.tooltip_delay = 1e6;
        for (style, size) in [(TextStyle::Body, 15.0), (TextStyle::Button, 15.0), (TextStyle::Small, 13.0), (TextStyle::Heading, 21.0)] {
            s.text_styles.insert(style, FontId::proportional(size));
        }
    });
}

pub fn apply(ctx: &egui::Context, theme: Theme) {
    ctx.set_theme(match theme {
        Theme::System => egui::ThemePreference::System,
        Theme::Dark => egui::ThemePreference::Dark,
        Theme::Light => egui::ThemePreference::Light,
    });
}
