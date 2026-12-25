//! The Markdown editor: styled source text in a readable column.

use crate::workspace::Tab;
use eframe::egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use eframe::egui::{self, Color32, FontFamily, FontId, Stroke, Ui};
use vellum_core::{Span, Style, spans};

const COLUMN: f32 = 720.0;
const SIZE: f32 = 15.5;

pub const ACCENT: Color32 = Color32::from_rgb(120, 190, 170);
const TEXT: Color32 = Color32::from_rgb(208, 210, 212);
const BRIGHT: Color32 = Color32::from_rgb(244, 245, 246);
const DIM: Color32 = Color32::from_rgb(112, 117, 122);
const CODE_BACKGROUND: Color32 = Color32::from_rgb(44, 47, 50);

/// The styled text from the last frame, so an unchanged note is not restyled.
#[derive(Default)]
pub struct Cache(Option<(egui::Id, u64, LayoutJob)>);

/// Returns whether a link was Ctrl-clicked.
pub fn show(ui: &mut Ui, tab: &mut Tab, cache: &mut Cache, focus: bool) -> bool {
    let id = egui::Id::new(("editor", &tab.path));
    let version = tab.version;
    if !matches!(&cache.0, Some((i, v, _)) if (*i, *v) == (id, version)) {
        cache.0 = Some((id, version, style(&tab.text, &tab.spans)));
    }
    let job = &mut cache.0.as_mut().unwrap().2;
    let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, width: f32| {
        // The text differs while an edit made this frame is being applied.
        if job.text != text.as_str() {
            *job = style(text.as_str(), &spans(text.as_str()));
        }
        let mut job = job.clone();
        job.wrap.max_width = width;
        ui.fonts_mut(|f| f.layout_job(job))
    };

    egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| {
        let width = (ui.available_width() - 32.0).clamp(120.0, COLUMN);
        ui.add_space(16.0);
        ui.vertical_centered(|ui| {
            let mut output = egui::TextEdit::multiline(&mut tab.text)
                .id(id)
                .frame(egui::Frame::NONE)
                .desired_width(width)
                .desired_rows(24)
                .lock_focus(true)
                .hint_text("Start writing…")
                .layouter(&mut layouter)
                .show(ui);
            if output.response.changed() {
                tab.edited();
            }
            if let Some(range) = output.cursor_range {
                tab.cursor = byte_offset(&tab.text, range.primary.index.0);
            }
            if let Some(at) = tab.jump.take() {
                // Offsets come from the index, which can lag behind the text.
                let at = tab.text.floor_char_boundary(at);
                let cursor = CCursor::new(tab.text[..at].chars().count());
                output.state.cursor.set_char_range(Some(CCursorRange::one(cursor)));
                output.state.store(ui.ctx(), id);
                tab.cursor = at;
                let line = output.galley.pos_from_cursor(cursor).translate(output.galley_pos.to_vec2());
                ui.scroll_to_rect(line, Some(egui::Align::Center));
                output.response.request_focus();
            } else if focus {
                output.response.request_focus();
            }
            output.response.clicked() && ui.input(|i| i.modifiers.command)
        })
        .inner
    })
    .inner
}

fn byte_offset(text: &str, chars: usize) -> usize {
    text.char_indices().nth(chars).map_or(text.len(), |(i, _)| i)
}

fn style(text: &str, spans: &[Span]) -> LayoutJob {
    let mut job = LayoutJob::default();
    for span in spans {
        job.append(&text[span.range.clone()], 0.0, format(&span.style));
    }
    job
}

fn format(s: &Style) -> TextFormat {
    let size = match s.heading {
        1 => 27.0,
        2 => 23.0,
        3 => 20.0,
        4 => 17.5,
        _ => SIZE,
    };
    let color = if s.markup {
        DIM
    } else if s.link || s.tag {
        ACCENT
    } else if s.heading > 0 || s.strong {
        BRIGHT
    } else {
        TEXT
    };
    let (size, family) = if s.code { (size - 1.5, FontFamily::Monospace) } else { (size, FontFamily::Proportional) };
    TextFormat {
        font_id: FontId::new(size, family),
        line_height: Some((size * 1.55).round()),
        color,
        background: if s.code && !s.markup { CODE_BACKGROUND } else { Color32::TRANSPARENT },
        italics: s.emphasis,
        strikethrough: if s.strike { Stroke::new(1.0, color) } else { Stroke::NONE },
        ..Default::default()
    }
}
