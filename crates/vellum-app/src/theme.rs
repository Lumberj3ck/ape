//! Colours and fonts.

use crate::settings::{Settings, Theme};
use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, Stroke};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Colors {
    pub text: Color32,
    pub bright: Color32,
    pub dim: Color32,
    pub line: Color32,
    pub accent: Color32,
    pub code: Color32,
    pub highlight: Color32,
    pub panel: Color32,
    pub window: Color32,
    pub selection: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub const DARK: Colors = Colors {
    text: rgb(0xd0d2d4),
    bright: rgb(0xf4f5f6),
    dim: rgb(0x70757a),
    line: rgb(0x3f4347),
    accent: rgb(0x78beaa),
    code: rgb(0x2c2f32),
    highlight: rgb(0x5c5320),
    panel: rgb(0x1e2022),
    window: rgb(0x26292b),
    selection: rgb(0x30544c),
};

pub const LIGHT: Colors = Colors {
    text: rgb(0x2b2f33),
    bright: rgb(0x0e1113),
    dim: rgb(0x8a9096),
    line: rgb(0xd8dbde),
    accent: rgb(0x1f7a64),
    code: rgb(0xeff1f2),
    highlight: rgb(0xfff0a3),
    panel: rgb(0xfbfbfa),
    window: rgb(0xffffff),
    selection: rgb(0xbfe3d9),
};

/// How notes are drawn.
#[derive(Clone, Copy)]
pub struct Look {
    pub colors: Colors,
    pub size: f32,
    pub width: f32,
    pub live: bool,
}

impl Look {
    pub fn new(ctx: &egui::Context, settings: &Settings) -> Look {
        let colors = if ctx.theme() == egui::Theme::Dark { DARK } else { LIGHT };
        Look { colors, size: settings.text_size, width: settings.line_width, live: settings.live_preview }
    }

    pub fn heading(&self, level: u8) -> f32 {
        self.size * [1.0, 1.75, 1.48, 1.29, 1.13, 1.0, 1.0][usize::from(level.min(6))]
    }
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// Call once, before anything is drawn.
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    };
    add("inter", include_bytes!("../fonts/Inter-Regular.otf"));
    add("inter-bold", include_bytes!("../fonts/Inter-SemiBold.otf"));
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
    fonts.families.get_mut(&FontFamily::Monospace).unwrap().push("inter".into());
    ctx.set_fonts(fonts);
    for (theme, c) in [(egui::Theme::Dark, DARK), (egui::Theme::Light, LIGHT)] {
        ctx.style_mut_of(theme, |s| {
            let v = &mut s.visuals;
            v.panel_fill = c.panel;
            v.window_fill = c.window;
            v.window_stroke = Stroke::new(1.0, c.line);
            v.extreme_bg_color = c.code;
            v.selection.bg_fill = c.selection;
            v.selection.stroke.color = c.bright;
            v.hyperlink_color = c.accent;
            v.widgets.noninteractive.fg_stroke.color = c.text;
            v.widgets.noninteractive.bg_stroke.color = c.line;
            v.widgets.inactive.fg_stroke.color = c.text;
            v.weak_text_color = Some(c.dim);
            s.spacing.item_spacing.y = 4.0;
            s.interaction.selectable_labels = false;
        });
    }
}

pub fn apply(ctx: &egui::Context, theme: Theme) {
    ctx.set_theme(match theme {
        Theme::System => egui::ThemePreference::System,
        Theme::Dark => egui::ThemePreference::Dark,
        Theme::Light => egui::ThemePreference::Light,
    });
}
