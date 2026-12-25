//! The Markdown editor: styled source text in a readable column.

use crate::theme::{Look, bold};
use crate::workspace::{Tab, list_marker};
use eframe::egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use eframe::egui::{self, Color32, FontFamily, FontId, Key, Modifiers, Stroke, Ui};
use std::ops::Range;
use vellum_core::{Index, Span, Style, fuzzy, link_to, spans};

/// The styled text from the last frame, so that an unchanged note is not styled again.
#[derive(Default)]
pub struct Editor {
    styled: Option<(Key4, LayoutJob)>,
    suggestions: Option<Suggestions>,
}

/// The note, its version, the lines with the cursor, and how it looks.
type Key4 = (egui::Id, u64, Range<usize>, (Color32, u32, bool));

/// Notes offered while a `[[link` is typed.
struct Suggestions {
    /// Where the link starts, after `[[`.
    start: usize,
    query: String,
    /// The text to insert, and the folder.
    items: Vec<(String, String)>,
    selected: usize,
    dismissed: bool,
}

/// Returns whether a link was Ctrl-clicked.
pub fn show(ui: &mut Ui, tab: &mut Tab, state: &mut Editor, index: &Index, look: &Look, active: bool, focus: bool) -> bool {
    let Editor { styled, suggestions } = state;
    let id = egui::Id::new(("editor", &tab.path));
    let focused = ui.memory(|m| m.has_focus(id));
    if focused {
        keys(ui, tab, suggestions);
    }
    // The lines being edited show their Markdown.
    let shown = if focused || !look.live { tab.line(tab.selection.start.min(tab.text.len())).start..tab.line(tab.selection.end.min(tab.text.len())).end } else { usize::MAX..usize::MAX };
    let key = (id, tab.version, shown.clone(), (look.colors.text, look.size.to_bits(), look.live));
    if styled.as_ref().is_none_or(|(k, _)| *k != key) {
        *styled = Some((key, style(&tab.text, &tab.spans, &shown, look)));
    }
    let job = &mut styled.as_mut().unwrap().1;
    let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, width: f32| {
        // The text differs while an edit made this frame is being applied.
        if job.text != text.as_str() {
            *job = style(text.as_str(), &spans(text.as_str()), &shown, look);
        }
        let mut job = job.clone();
        job.wrap.max_width = width;
        ui.fonts_mut(|f| f.layout_job(job))
    };

    egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| {
        let width = (ui.available_width() - 32.0).clamp(120.0, look.width);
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
                let place = |c: CCursor| byte_offset(&tab.text, c.index.0);
                let (a, b) = (place(range.primary), place(range.secondary));
                if tab.select.is_none() {
                    tab.cursor = a;
                    tab.selection = a.min(b)..a.max(b);
                }
            }
            let (target, centre) = match (tab.jump.take(), tab.select.take()) {
                (Some(at), _) => (Some(at..at), true),
                (None, select) => (select, false),
            };
            if let Some(range) = target {
                // Offsets come from the index, which can lag behind the text.
                let (start, end) = (tab.text.floor_char_boundary(range.start), tab.text.floor_char_boundary(range.end));
                let cursor = |at: usize| CCursor::new(tab.text[..at].chars().count());
                output.state.cursor.set_char_range(Some(CCursorRange::two(cursor(start), cursor(end))));
                output.state.store(ui.ctx(), id);
                (tab.cursor, tab.selection) = (end, start..end);
                let line = output.galley.pos_from_cursor(cursor(end)).translate(output.galley_pos.to_vec2());
                ui.scroll_to_rect(line, centre.then_some(egui::Align::Center));
                // The other note of a split may be drawn for the first time, and must not take over.
                if active {
                    output.response.request_focus();
                }
                ui.ctx().request_repaint();
            } else if active && focus {
                output.response.request_focus();
            }
            if output.response.has_focus() {
                update(suggestions, tab, index);
                let at = CCursor::new(tab.text[..tab.cursor].chars().count());
                let line = output.galley.pos_from_cursor(at).translate(output.galley_pos.to_vec2());
                popup(ui, tab, suggestions, line);
            }
            output.response.clicked() && ui.input(|i| i.modifiers.command)
        })
        .inner
    })
    .inner
}

/// Handles keys that do something else than usual in Markdown.
fn keys(ui: &Ui, tab: &mut Tab, state: &mut Option<Suggestions>) {
    if let Some(s) = state.as_mut().filter(|s| !s.dismissed && !s.items.is_empty()) {
        let last = s.items.len() - 1;
        let (up, down, accept, escape) = ui.input_mut(|i| {
            let mut key = |k| i.consume_key(Modifiers::NONE, k);
            (key(Key::ArrowUp), key(Key::ArrowDown), key(Key::Enter) || key(Key::Tab), key(Key::Escape))
        });
        if up {
            s.selected = s.selected.checked_sub(1).unwrap_or(last);
        }
        if down {
            s.selected = if s.selected == last { 0 } else { s.selected + 1 };
        }
        s.dismissed |= escape;
        if accept {
            let chosen = s.selected;
            complete(tab, state, chosen);
            return;
        }
    }
    if !tab.selection.is_empty() || tab.cursor > tab.text.len() {
        return;
    }
    let line = tab.line(tab.cursor);
    let text = tab.text[line.clone()].to_owned();
    let marker = list_marker(&text);
    if marker.is_empty() || tab.cursor < line.start + marker.end {
        return;
    }
    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
        let after = &text[marker.end..];
        let task = after.starts_with('[') && after.get(2..4) == Some("] ");
        let content = if task { &after[4..] } else { after };
        if content.trim().is_empty() {
            // Enter on an empty item ends the list.
            tab.replace(line.start + marker.start..line.end, "", line.start + marker.start..line.start + marker.start);
            return;
        }
        let bullet = &text[marker.clone()];
        let digits = bullet.bytes().take_while(u8::is_ascii_digit).count();
        let next = bullet[..digits].parse::<u64>().map_or(bullet.to_owned(), |n| format!("{}{}", n + 1, &bullet[digits..]));
        let new = format!("\n{}{next}{}", &text[..marker.start], if task { "[ ] " } else { "" });
        let at = tab.cursor;
        tab.replace(at..at, &new, at + new.len()..at + new.len());
    } else if ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Tab)) {
        let less = if text.starts_with('\t') { 1 } else { text.bytes().take(4).take_while(|b| *b == b' ').count() };
        let at = tab.cursor - less;
        tab.replace(line.start..line.start + less, "", at..at);
    } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab)) {
        let at = tab.cursor + 1;
        tab.replace(line.start..line.start, "\t", at..at);
    }
}

fn update(state: &mut Option<Suggestions>, tab: &Tab, index: &Index) {
    let line = tab.line(tab.cursor);
    let before = &tab.text[line.start..tab.cursor];
    let query = before.rfind("[[").map(|i| (line.start + i + 2, &before[i + 2..])).filter(|(_, q)| !q.contains([']', '|', '#']));
    let Some((start, query)) = query.filter(|_| tab.selection.is_empty()) else {
        *state = None;
        return;
    };
    let old = state.as_ref().filter(|s| s.start == start);
    if old.is_some_and(|s| s.query == query) {
        return;
    }
    let dismissed = old.is_some_and(|s| s.dismissed);
    let from = index.find(&tab.path).unwrap_or(0);
    let items = fuzzy(index, query, 8).into_iter().map(|i| {
        let folder = index.entries[i].path.rsplit_once('/').map_or(String::new(), |(d, _)| d.to_owned());
        (link_to(index, i, from), folder)
    });
    *state = Some(Suggestions { start, query: query.to_owned(), items: items.collect(), selected: 0, dismissed });
}

fn complete(tab: &mut Tab, state: &mut Option<Suggestions>, chosen: usize) {
    let Some(s) = state.take() else { return };
    let mut end = tab.cursor;
    if tab.text[end..].starts_with("]]") {
        end += 2;
    }
    let text = format!("{}]]", s.items[chosen].0);
    tab.replace(s.start..end, &text, s.start + text.len()..s.start + text.len());
}

fn popup(ui: &Ui, tab: &mut Tab, state: &mut Option<Suggestions>, line: egui::Rect) {
    let Some(s) = state.as_ref().filter(|s| !s.dismissed && !s.items.is_empty()) else { return };
    let mut chosen = None;
    egui::Area::new(egui::Id::new("suggestions")).order(egui::Order::Foreground).fixed_pos(line.left_bottom() + egui::vec2(0.0, 4.0)).show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_width(320.0);
            for (i, (name, folder)) in s.items.iter().enumerate() {
                let row = egui::Button::selectable(i == s.selected, name).right_text(egui::RichText::new(folder).weak()).truncate();
                if ui.add_sized([ui.available_width(), 22.0], row).clicked() {
                    chosen = Some(i);
                }
            }
        });
    });
    if let Some(i) = chosen {
        complete(tab, state, i);
    }
}

fn byte_offset(text: &str, chars: usize) -> usize {
    text.char_indices().nth(chars).map_or(text.len(), |(i, _)| i)
}

fn style(text: &str, spans: &[Span], active: &Range<usize>, look: &Look) -> LayoutJob {
    let mut job = LayoutJob::default();
    // Embeds are not drawn here, so their brackets stay.
    let mut embed = false;
    for span in spans {
        let normal = format(&span.style, look);
        if !look.live || !span.style.markup {
            job.append(&text[span.range.clone()], 0.0, normal);
            continue;
        }
        let keep = embed && text[span.range.clone()].starts_with(']');
        embed = text[span.range.clone()].contains("![");
        let mut at = span.range.start;
        for piece in text[span.range.clone()].split_inclusive('\n') {
            let content = piece.trim_end_matches(['\n', '\r']);
            let new_line = at == 0 || text.as_bytes()[at - 1] == b'\n';
            let whole_line = new_line && text[at + content.len()..].chars().next().is_none_or(|c| matches!(c, '\n' | '\r'));
            let hidden = if whole_line || keep || (active.start <= at && at <= active.end) { content.len() } else { hidden_from(content, new_line) };
            job.append(&piece[..hidden], 0.0, normal.clone());
            // The characters stay, because the cursor's place is counted in them, but take up
            // next to no room.
            let tiny = TextFormat { font_id: FontId::new(0.1, FontFamily::Proportional), color: Color32::TRANSPARENT, background: Color32::TRANSPARENT, ..normal.clone() };
            job.append(&piece[hidden..content.len()], 0.0, tiny);
            job.append(&piece[content.len()..], 0.0, normal.clone());
            at += piece.len();
        }
    }
    job
}

/// Where the punctuation that live preview hides begins.
fn hidden_from(piece: &str, new_line: bool) -> usize {
    let mut start = 0;
    if new_line {
        start = list_marker(piece).end;
        if piece[start..].starts_with('[') && piece.get(start + 2..start + 3) == Some("]") {
            start += 3;
        }
    }
    let rest = &piece[start..];
    let marks = !rest.trim().is_empty() && rest.chars().all(|c| "*_~#= ".contains(c));
    let link = (rest.starts_with('[') && !rest.starts_with("[^")) || rest.starts_with(']');
    if marks || link { start } else { piece.len() }
}

fn format(s: &Style, look: &Look) -> TextFormat {
    let c = &look.colors;
    let size = if s.heading > 0 { look.heading(s.heading) } else { look.size };
    let color = if s.markup {
        c.dim
    } else if s.link || s.tag {
        c.accent
    } else if s.heading > 0 || s.strong {
        c.bright
    } else {
        c.text
    };
    let font_id = if s.code {
        FontId::monospace(size - 1.5)
    } else if s.strong || s.heading > 0 {
        bold(size)
    } else {
        FontId::proportional(size)
    };
    TextFormat {
        line_height: Some((size * 1.55).round()),
        font_id,
        color,
        background: if s.highlight {
            c.highlight
        } else if s.code && !s.markup {
            c.code
        } else {
            Color32::TRANSPARENT
        },
        italics: s.emphasis,
        strikethrough: if s.strike { Stroke::new(1.0, color) } else { Stroke::NONE },
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::DARK;

    #[test]
    fn live_preview_hides_only_punctuation_elsewhere() {
        let look = Look { colors: DARK, size: 15.0, width: 700.0, live: true };
        let shown = |text: &str, active: Range<usize>| -> String {
            let job = style(text, &spans(text), &active, &look);
            assert_eq!(job.text, text);
            job.sections.iter().filter(|s| s.format.font_id.size > 1.0).map(|s| &text[s.byte_range.start.0..s.byte_range.end.0]).collect()
        };
        let away = usize::MAX..usize::MAX;
        for (text, want) in [
            ("# Big **b**\n", "Big b\n"),
            ("- **a** [[N|shown]] [w](u)\n- [ ] ~~x~~", "- a shown w\n- [ ] x"),
            ("---\n\n***\n\n> q\n", "---\n\n***\n\n> q\n"),
            ("---\na: b\n---\n\n| a | *b* |\n|--|--|\n", "---\na: b\n---\n\n| a | b |\n|--|--|\n"),
            ("```rs\nx\n```\n", "```rs\nx\n```\n"),
            ("a ==b== c\n\nT\n===\n", "a b c\n\nT\n===\n"),
            ("![[p.png]] [^1]\n\n[^1]: *n*", "![[p.png]] [^1]\n\n[^1]: n"),
        ] {
            assert_eq!(shown(text, away.clone()), want, "{text:?}");
        }
        assert_eq!(shown("**a**\n**b**\n", 6..11), "a\n**b**\n");
    }
}
