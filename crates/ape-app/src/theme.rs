//! Colours and fonts.

use crate::palettes::ALL;
use crate::settings::{Font, Settings, Theme};
use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, Shadow, Stroke, TextStyle, vec2};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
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
    /// Between the cells of tables.
    pub grid: Color32,
    /// Headings, from the first level on.
    pub heads: [Color32; 6],
    /// What is in blocks of code.
    pub written: Color32,
    pub comment: Color32,
    pub word: Color32,
    pub string: Color32,
    pub number: Color32,
    pub call: Color32,
}

pub const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// A theme, whose colors are in `palettes.rs`.
#[derive(Debug, PartialEq)]
pub struct Palette {
    pub id: &'static str,
    pub name: &'static str,
    pub dark: bool,
    pub colors: Colors,
}

/// The themes in use unless others are chosen.
pub const LIGHT: &Palette = &ALL[0];
pub const DARK: &Palette = &ALL[11];

/// The theme with this id. One that is not known, such as from a later version, is the usual one.
pub fn palette(id: &str, dark: bool) -> &'static Palette {
    // Two had another name before.
    let id = match id {
        "vellum-light" => "ape-light",
        "vellum-dark" => "ape-dark",
        id => id,
    };
    ALL.iter().find(|p| p.id == id && p.dark == dark).unwrap_or(if dark { DARK } else { LIGHT })
}

/// The colors of a theme as the settings want them.
pub fn colors(palette: &Palette, settings: &Settings) -> Colors {
    let mut c = with_accent(palette, settings.accent());
    if !settings.colorful {
        c.heads = [c.bright; 6];
    }
    c
}

/// The colors of a theme with another accent, made light or dark enough to be read. It is given
/// as six hexadecimal digits.
pub fn with_accent(palette: &Palette, accent: Option<&str>) -> Colors {
    let usual = palette.colors;
    let Some(wanted) = accent.and_then(|a| u32::from_str_radix(a, 16).ok()).map(rgb) else { return usual };
    let mix = |a: Color32, b: Color32, part: f32| a.lerp_to_gamma(b, part);
    let mut accent = wanted;
    for step in 1..=20 {
        if contrast(accent, usual.panel) >= 4.0 {
            break;
        }
        accent = mix(wanted, if palette.dark { Color32::WHITE } else { Color32::BLACK }, step as f32 / 20.0);
    }
    Colors { accent, selection: mix(usual.panel, accent, if palette.dark { 0.36 } else { 0.26 }), ..usual }
}

/// How well one color can be read on another, from 1 to 21.
pub fn contrast(a: Color32, b: Color32) -> f32 {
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
    ctx.data(|d| d.get_temp::<[Colors; 2]>(egui::Id::new("colors"))).map_or(if dark { DARK.colors } else { LIGHT.colors }, |c| c[usize::from(dark)])
}

/// How notes are drawn.
#[derive(Clone, Copy, PartialEq)]
pub struct Look {
    pub colors: Colors,
    pub size: f32,
    pub width: f32,
    pub live: bool,
    /// Whether notes have their name above them.
    pub title: bool,
    /// Whether pictures from the web are loaded.
    pub web: bool,
    /// Whether lines only end where the text says so.
    pub strict: bool,
    pub font: Font,
}

pub const INTER: &[u8] = include_bytes!("../fonts/Inter-Regular.otf");
pub const INTER_BOLD: &[u8] = include_bytes!("../fonts/Inter-SemiBold.otf");

impl Look {
    pub fn new(ctx: &egui::Context, settings: &Settings) -> Look {
        let width = if settings.vault.narrow { settings.line_width } else { f32::INFINITY };
        Look { colors: now(ctx), size: settings.text_size, width, live: settings.live(), title: settings.title(), web: settings.web_pictures, strict: settings.vault.strict, font: settings.font }
    }

    pub fn heading(&self, level: u8) -> f32 {
        self.size * [1.0, 1.875, 1.5, 1.375, 1.25, 1.125, 1.0][usize::from(level.min(6))]
    }

    /// What code in a note is written with, on the same line as the text around it.
    pub fn code(&self, size: f32) -> FontId {
        match self.font {
            Font::Inter => FontId::monospace(size),
            Font::OpenSans => FontId::new(size, FontFamily::Name("open-code".into())),
        }
    }

    /// What text of a note is written with.
    pub fn text(&self, size: f32, strong: bool) -> FontId {
        match (self.font, strong) {
            (Font::Inter, true) => bold(size),
            (Font::Inter, false) => FontId::proportional(size),
            (Font::OpenSans, true) => FontId::new(size, FontFamily::Name("open-bold".into())),
            (Font::OpenSans, false) => FontId::new(size, FontFamily::Name("open".into())),
        }
    }
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// How high a line is, in parts of the size of its text.
pub const LINE: f32 = 1.6;

/// Gives everything its colors.
pub fn paint(ctx: &egui::Context, settings: &Settings) {
    let [light, dark] = [(&settings.light, false), (&settings.dark, true)].map(|(id, dark)| colors(palette(id, dark), settings));
    for (theme, c) in [(egui::Theme::Dark, dark), (egui::Theme::Light, light)] {
        ctx.style_mut_of(theme, |s| {
            let phone = crate::kit::phone_style(s);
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
            if phone {
                v.widgets.hovered = v.widgets.inactive;
            }
        });
    }
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("colors"), [light, dark]));
}

/// What everything is written with.
pub fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    };
    add("inter", INTER);
    add("inter-bold", INTER_BOLD);
    add("open", include_bytes!("../fonts/OpenSans-Regular.ttf"));
    add("open-bold", include_bytes!("../fonts/OpenSans-Bold.ttf"));
    add("icons", include_bytes!("../fonts/Lucide-subset.ttf"));
    // Brings code to the same line as the text around it.
    if let Some(code) = fonts.font_data.get_mut("Hack") {
        Arc::make_mut(code).tweak.y_offset_factor += 0.1;
    }
    let mut code = fonts.families[&FontFamily::Monospace].clone();
    if let Some(mut lower) = fonts.font_data.get("Hack").cloned() {
        Arc::make_mut(&mut lower).tweak.y_offset_factor += 0.07;
        fonts.font_data.insert("hack-lower".into(), lower);
        code.insert(0, "hack-lower".into());
    }
    code.push("inter".into());
    fonts.families.insert(FontFamily::Name("open-code".into()), code);
    let mut normal = fonts.families[&FontFamily::Proportional].clone();
    // The fonts that were there stay as a fallback, mostly for symbols.
    let mut strong = normal.clone();
    normal.insert(0, "inter".into());
    strong.insert(0, "inter-bold".into());
    for (name, others) in [("open", &normal), ("open-bold", &strong)] {
        let mut all = others.clone();
        all.insert(0, name.into());
        fonts.families.insert(FontFamily::Name(name.into()), all);
    }
    fonts.families.insert(FontFamily::Proportional, normal);
    fonts.families.insert(FontFamily::Name("bold".into()), strong);
    fonts.families.insert(FontFamily::Name("icons".into()), vec!["icons".into(), "inter".into()]);
    fonts.families.get_mut(&FontFamily::Monospace).unwrap().push("inter".into());
    fonts
}

/// Call once, before anything is drawn.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    paint(ctx, &Settings::default());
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
        // A finger that scrolls is not above anything.
        s.visuals.widgets.hovered = s.visuals.widgets.inactive;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_can_be_read() {
        assert_eq!((LIGHT.id, DARK.id), ("cadmium", "material-dark"));
        for (i, p) in ALL.iter().enumerate() {
            assert!(ALL[..i].iter().all(|o| o.id != p.id && o.name != p.name));
            assert_eq!(palette(p.id, p.dark), p);
            let c = &p.colors;
            let least = |what: &str, color, on, least: f32| assert!(contrast(color, on) >= least - 0.05, "{} of {}: {}", what, p.name, contrast(color, on));
            for on in [c.panel, c.side, c.window] {
                least("text", c.text, on, 5.0);
                least("names", c.muted, on, 4.0);
                least("faint text", c.dim, on, 2.7);
            }
            least("accent", c.accent, c.panel, 3.8);
            least("code", c.written, c.code, 5.0);
            least("a mark", c.bright, c.highlight, 4.0);
            least("chosen text", c.bright, c.selection, 3.0);
            for color in [c.word, c.string, c.number, c.call].into_iter().chain(c.heads) {
                least("a color in text", color, c.code, 3.0);
            }
        }
        assert_eq!(palette("from the future", true), DARK);
        // A dark theme is none for the day.
        assert_eq!(palette("nord", false), LIGHT);
    }

    #[test]
    fn accents_and_headings_are_as_chosen() {
        let nord = palette("nord", true);
        let mut s = Settings::default();
        let plain = colors(nord, &s);
        assert_eq!((plain.accent, plain.heads), (nord.colors.accent, [plain.bright; 6]));
        s.colorful = true;
        assert_eq!(colors(nord, &s).heads, nord.colors.heads);
        s.accent = Some("101010".into());
        let c = colors(nord, &s);
        assert!(c.accent != nord.colors.accent && contrast(c.accent, c.panel) >= 4.0);
    }
}
