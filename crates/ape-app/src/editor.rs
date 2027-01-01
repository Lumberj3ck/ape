//! The Markdown editor: styled source text in a readable column.

use crate::addons::Addons;
use crate::commands::Command;
use crate::fold;
use crate::formula;
use crate::obsidian::Obsidian;
use crate::icon;
use crate::kit::{self, Behind};
use crate::reader::{self, Click, Env, Memory, Pointer};
use crate::tables::{self, Table};
use crate::theme::{LINE, Look};
use crate::vim::{Effect, Mode, Vim, view::View};
use crate::workspace::{Tab, list_marker, plain_spans};
use crate::write;
use eframe::egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use eframe::egui::{self, Color32, FontFamily, FontId, Key, Sense, Stroke, Ui};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use ape_core::{Block, Index, Inline, Section, Span, Style, analyse, fuzzy, sections};
use ape_core::Links;

#[derive(Default)]
pub struct Editor {
    /// The note and version of the last frame.
    typed: Option<(egui::Id, u64)>,
    styled: Option<Styled>,
    /// The parts of a version of a note that live preview can draw.
    parts: Option<(Version, Rc<Vec<Part>>)>,
    /// How high they are, by `Part::key`.
    heights: HashMap<u64, f32>,
    memory: Memory,
    suggestions: Option<Suggestions>,
    /// What a search in this note found, in order, and the match it is at.
    pub found: Vec<Range<usize>>,
    pub current: Option<Range<usize>>,
    /// Set to scroll to the current match.
    pub reveal: bool,
    /// Whether lines have their numbers next to them, and if so, whether these are counted from
    /// the cursor.
    pub numbers: Option<bool>,
    view: View,
    /// What Vim's keys want from the app.
    pub effects: Vec<Effect>,
    /// What the last search with these keys found, for a version of the note.
    lit: Option<(Version, String, Vec<Range<usize>>)>,
    /// Where the buttons for the selected text were in the last frame.
    bar: Option<egui::Rect>,
    /// A line that was copied without selecting it.
    copied: Option<String>,
}

#[cfg(test)]
impl Editor {
    pub fn laid(&self) -> Option<std::sync::Arc<egui::Galley>> {
        Some(self.styled.as_ref()?.galley.as_ref()?.galley.clone())
    }
}

/// The styled text from the last frame, so that an unchanged note is not styled again.
struct Styled {
    key: Key4,
    /// Parts drawn as blocks, in room that the text leaves for them.
    drawn: Vec<(Part, f32)>,
    marks: Vec<Mark>,
    formulas: Vec<Formula>,
    job: LayoutJob,
    galley: Option<Laid>,
}

/// A layout that can be shown again, as long as nothing it depends on changed.
struct Laid {
    galley: Arc<egui::Galley>,
    wrap: f32,
    scale: f32,
    /// How full the font texture was.
    fill: f32,
    /// The last frame that used it.
    pass: u64,
}

type Version = (egui::Id, u64);

/// The note, its version, the lines with the cursor, and how it looks.
type Key4 = (egui::Id, u64, Range<usize>, Option<usize>, Look);

/// Something that looks better drawn than as Markdown, such as a table.
#[derive(Clone)]
struct Part {
    range: Range<usize>,
    blocks: Rc<Vec<Block>>,
    /// Made from the source, so that an edit elsewhere does not change it.
    key: u64,
}

/// A formula drawn where it is written.
struct Formula {
    at: usize,
    tex: String,
}

/// A bullet, or a checkbox with the place of its `[ ]`.
#[derive(Clone, Debug, PartialEq)]
struct Mark {
    at: usize,
    task: Option<(char, usize)>,
    quote: bool,
}

/// Offered while a link or tag is typed.
struct Suggestions {
    /// Where the text to replace starts.
    start: usize,
    query: String,
    /// The text to insert, and more about it.
    items: Vec<(String, String)>,
    /// What comes after the inserted text.
    end: &'static str,
    /// Where the link begins, if it is to be written in Markdown's way in the end.
    link: Option<(usize, Links)>,
    /// None where what is written is complete already, so that Enter starts a new line.
    selected: Option<usize>,
    dismissed: bool,
}

pub enum Outcome {
    /// The link under the cursor was Ctrl-clicked.
    Follow,
    Click(Click),
    Run(Command),
    /// Goes on in the text.
    Write,
}

pub fn show(ui: &mut Ui, tab: &mut Tab, state: &mut Editor, env: &mut Env, active: bool, focus: bool, mut vim: Option<&mut Vim>) -> Option<Outcome> {
    let Editor { typed, styled, parts, heights, memory, suggestions, found, current, reveal, numbers, view, effects, lit, bar, copied } = state;
    let look = env.look;
    let id = egui::Id::new(("editor", &tab.path));
    let focused = ui.memory(|m| m.has_focus(id));
    if focused && let Some(vim) = &mut vim {
        let hidden = fold::hidden(&tab.text, &tab.note.headings, &tab.folds);
        let laid = styled.as_ref().filter(|s| s.key.0 == id).and_then(|s| Some((&*s.galley.as_ref()?.galley, s.job.text.as_str())));
        effects.extend(view.feed(ui, id, vim, tab, laid, &hidden));
        if vim.mode != Mode::Insert {
            *suggestions = None;
        }
        let regex = vim.lit();
        let source = regex.as_ref().map_or("", |r| r.as_str());
        if lit.as_ref().is_none_or(|l| l.0 != (id, tab.version) || l.1 != source) {
            let all = regex.iter().flat_map(|r| r.find_iter(&tab.text)).filter(|m| !m.is_empty()).map(|m| m.range()).collect();
            *lit = Some(((id, tab.version), source.to_owned(), all));
        }
    }
    let writing = vim.as_ref().is_none_or(|v| v.mode == Mode::Insert);
    if let Some(old) = styled.as_ref().filter(|s| s.key.0 == id && s.key.1 != tab.version && s.job.text != tab.text) {
        fold::shift(&mut tab.folds, &old.job.text, &tab.text);
    }
    if typed.is_none_or(|t| t.0 != id) {
        // Notes have a better memory of what was changed.
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        state.set_undoer(egui::util::undoer::Undoer::with_settings(egui::util::undoer::Settings { max_undos: 0, ..Default::default() }));
        state.store(ui.ctx(), id);
    }
    // A command moved the cursor after the last frame was drawn, and the next letters go there.
    let placed = tab.select.clone().filter(|_| focused && writing && tab.jump.is_none());
    if let Some(range) = &placed {
        let cursor = |at: usize| CCursor::new(tab.text[..tab.text.floor_char_boundary(at)].chars().count());
        let range = CCursorRange::two(cursor(range.start), cursor(range.end));
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        state.cursor.set_char_range(Some(range));
        state.store(ui.ctx(), id);
    }
    let go = if focused && writing { keys(ui, tab, suggestions, copied, &env.vault.indent) } else { Go::default() };
    // The lines being edited show their Markdown.
    let shown = if focused || !look.live {
        tab.line(tab.selection.start.min(tab.text.len())).start..tab.line(tab.selection.end.min(tab.text.len())).end
    } else if let Some(m) = current.as_ref().filter(|m| tab.text.is_char_boundary(m.start) && tab.text.is_char_boundary(m.end)) {
        tab.line(m.start).start..tab.line(m.end).end
    } else {
        usize::MAX..usize::MAX
    };
    // Bullets and boxes are drawn on the line with the cursor too, unless it is in them.
    let line = tab.line(tab.cursor.min(tab.text.len()));
    let raw = mark(&tab.text[line.clone()]).filter(|(r, _)| {
        let at = tab.cursor.saturating_sub(line.start);
        focused && if writing { r.start < at && at < r.end } else { r.start <= at && at <= r.end }
    });
    let raw = raw.map(|_| line.start);
    // Nothing moves under the mouse between pressing and letting go, which would then be elsewhere.
    let held = styled.as_ref().filter(|s| s.key.0 == id && s.key.1 == tab.version && ui.input(|i| i.pointer.primary_down() || i.pointer.primary_released()));
    let (shown, raw) = match held {
        Some(s) => {
            ui.ctx().request_repaint();
            (s.key.2.clone(), s.key.3)
        }
        None => (shown, raw),
    };
    // What is looked for must not stay hidden.
    if !tab.folds.is_empty() {
        let match_ = current.as_ref().filter(|_| *reveal).map(|m| m.start);
        for at in [tab.jump, tab.select.as_ref().map(|s| s.end), match_, view.shows()].into_iter().flatten() {
            fold::open(&mut tab.folds, &tab.text, &tab.note.headings, at);
        }
    }
    let folded = fold::hidden(&tab.text, &tab.note.headings, &tab.folds);
    let version = (id, tab.version);
    let markdown = !tab.is_plain();
    let live = look.live && markdown;
    if live && parts.as_ref().is_none_or(|(v, _)| *v != version) {
        *parts = Some((version, Rc::new(find_parts(&tab.text, sections(&tab.text), env.addons))));
    }
    let known = parts.as_ref().filter(|_| live).map(|p| p.1.clone()).unwrap_or_default();

    egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| {
        let gutter = numbers.map_or(0.0, |_| look.size * 0.6 * (tab.text.matches('\n').count() + 1).to_string().len() as f32 + 26.0);
        let width = (ui.available_width() - if kit::phone(ui) { 44.0 } else { kit::margins(ui.available_width()) } - gutter * 2.0).clamp(120.0, look.width);
        let place = |parts: &[Part], shown: &Range<usize>| -> Vec<(Part, f32)> {
            let away = parts.iter().filter(|p| p.range.end < shown.start || shown.end < p.range.start);
            let line = (look.size * LINE).round();
            // A guess, until it is drawn for the first time.
            let height = |p: &Part| heights.get(&p.key).copied().unwrap_or_else(|| line * tab.text[p.range.clone()].lines().count().max(1) as f32);
            away.map(|p| (p.clone(), height(p))).collect()
        };
        let key = (id, tab.version, shown.clone(), raw, *look);
        let drawn = with_folds(place(&known, &shown), &folded);
        let same = |s: &Styled| s.key == key && s.drawn.len() == drawn.len() && s.drawn.iter().zip(&drawn).all(|(a, b)| a.1 == b.1 && a.0.range == b.0.range);
        if !styled.as_ref().is_some_and(same) {
            let (job, marks, formulas) = style(&tab.text, &tab.spans, (&shown, raw), &drawn, look, &|t| formula_size(ui, t, look));
            *styled = Some(Styled { key, drawn, marks, formulas, job, galley: None });
        }
        let styled = styled.as_mut().unwrap();
        ui.add_space(16.0);
        ui.vertical_centered(|ui| {
            let top = ui.cursor().top();
            if reader::titled(tab, look) {
                if reader::title(ui, tab, look, width) {
                    return Some(Outcome::Write);
                }
                ui.add_space((look.size * 0.75).round());
            }
            let above = ui.cursor().top() - top;
            let before = tab.selection.clone();
            let heights_known = &*heights;
            let addons = &*env.addons;
            let folds = &mut tab.folds;
            // What an edit made in this frame leads to, which the next one needs as well.
            let mut fresh = None;
            let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, wrap: f32| {
                let text = text.as_str();
                // The text differs while an edit made this frame is being applied.
                if styled.job.text != text {
                    let (note, spans, sections) = if markdown { analyse(text) } else { (Default::default(), plain_spans(text), Vec::new()) };
                    let new = Rc::new(if live { find_parts(text, sections, addons) } else { Vec::new() });
                    let line = (look.size * LINE).round();
                    let away = new.iter().filter(|p| p.range.end < shown.start || shown.end < p.range.start);
                    let away = away.map(|p| (p.clone(), heights_known.get(&p.key).copied().unwrap_or(line))).collect();
                    fold::shift(folds, &styled.job.text, text);
                    styled.drawn = with_folds(away, &fold::hidden(text, &note.headings, folds));
                    (styled.job, styled.marks, styled.formulas) = style(text, &spans, (&shown, raw), &styled.drawn, look, &|t| formula_size(ui, t, look));
                    styled.galley = None;
                    fresh = Some((note, spans, new));
                }
                // Glyphs move when the font texture is made anew, which empties it.
                let pass = ui.ctx().cumulative_pass_nr();
                let (scale, fill) = (ui.ctx().pixels_per_point(), ui.fonts(|f| f.font_atlas_fill_ratio()));
                let valid = |g: &&Laid| pass <= g.pass + 1 && g.wrap == wrap && g.scale == scale && g.fill <= fill;
                let galley = match styled.galley.as_ref().filter(valid) {
                    Some(g) => g.galley.clone(),
                    None => {
                        let mut job = styled.job.clone();
                        job.wrap.max_width = wrap;
                        ui.fonts_mut(|f| f.layout_job(job))
                    }
                };
                let fill = ui.fonts(|f| f.font_atlas_fill_ratio());
                styled.galley = Some(Laid { galley: galley.clone(), wrap, scale, fill, pass });
                galley
            };
            let under = ui.painter().add(egui::Shape::Noop);
            let block = ui.painter().add(egui::Shape::Noop);
            if !writing {
                // A block is drawn instead.
                ui.visuals_mut().text_cursor.stroke.color = Color32::TRANSPARENT;
            }
            ui.visuals_mut().selection.stroke.color = look.colors.bright;
            let line_height = ui.fonts_mut(|f| f.row_height(&egui::FontSelection::Default.resolve(ui.style())));
            let mut output = egui::TextEdit::multiline(&mut tab.text)
                .id(id)
                .frame(egui::Frame::NONE)
                .desired_width(width)
                // A click anywhere below the text goes to its end.
                .desired_rows(((ui.clip_rect().height() - 48.0 - above) / line_height).max(4.0) as usize)
                .lock_focus(true)
                .hint_text("Start writing…")
                .layouter(&mut layouter)
                .show(ui);
            if go.page.is_some() || go.home {
                travel(ui, tab, &go, &before, &mut output);
            }
            // A bullet or box that is drawn is no place to write in.
            if output.response.clicked() && let Some(range) = output.cursor_range.filter(|r| r.is_empty()) {
                let at = byte_offset(&tab.text, range.primary.index.0);
                let line = tab.line(at);
                let (marker, start) = (list_marker(&tab.text[line.clone()]), line.start + write::content(&tab.text[line.clone()]));
                if live && !marker.is_empty() && raw != Some(line.start) && (line.start + marker.start..start).contains(&at) {
                    tab.select = Some(start..start);
                }
            }
            // The toolkit leaves the cursor where it was when a finger is what gives it the focus.
            if !focused && let Some(p) = output.response.interact_pointer_pos().filter(|_| output.response.clicked() && !output.response.double_clicked()) {
                let range = CCursorRange::one(output.galley.cursor_from_pos(p - output.galley_pos));
                output.state.cursor.set_char_range(Some(range));
                output.state.clone().store(ui.ctx(), id);
                output.cursor_range = Some(range);
            }
            ui.painter().set(under, kit::boxes(ui, &output.galley, output.galley_pos, width, &look.colors));
            if output.response.changed() {
                match fresh {
                    Some((note, spans, new)) => {
                        tab.edited_with(Some((note, spans)));
                        *parts = Some(((id, tab.version), new));
                    }
                    None => tab.edited(),
                }
            }
            if placed.is_some() && placed == tab.select && output.response.changed() {
                // It was there, and what was typed has moved it on.
                tab.select = None;
            }
            if let Some(mut range) = output.cursor_range {
                let place = |c: CCursor| byte_offset(&tab.text, c.index.0);
                let at = place(range.primary);
                if output.response.changed() {
                    fold::open(&mut tab.folds, &tab.text, &tab.note.headings, at);
                } else if let Some(hidden) = folded.iter().find(|r| tab.select.is_none() && tab.jump.is_none() && fold::hides(r, at, &tab.text)) {
                    // Moving the cursor goes past what is folded.
                    let to = if tab.cursor < hidden.start && hidden.end < tab.text.len() { hidden.end } else { hidden.start - 1 };
                    let to = CCursor::new(tab.text[..to].chars().count());
                    range = CCursorRange { primary: to, secondary: if range.is_empty() { to } else { range.secondary }, ..range };
                    output.state.cursor.set_char_range(Some(range));
                    output.state.clone().store(ui.ctx(), id);
                    ui.ctx().request_repaint();
                }
                let (a, b) = (place(range.primary), place(range.secondary));
                if tab.select.is_none() {
                    if a != tab.cursor && focused && !ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
                        // With some room, rather than at the very edge.
                        let line = output.galley.pos_from_cursor(range.primary).translate(output.galley_pos.to_vec2());
                        let room = (line.height() * 3.0).min(ui.clip_rect().height() * 0.15);
                        ui.scroll_to_rect(line.expand2(egui::vec2(0.0, room)), None);
                    }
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
                output.state.clone().store(ui.ctx(), id);
                (tab.cursor, tab.selection) = (end, start..end);
                let line = output.galley.pos_from_cursor(cursor(end)).translate(output.galley_pos.to_vec2());
                ui.scroll_to_rect(line, centre.then_some(egui::Align::Center));
                // The other note of a split may be drawn for the first time, and must not take over.
                // On a phone, that would open the keyboard for someone who only reads.
                if active && !tab.name_now && tab.naming.is_none() && (focus || !kit::phone(ui)) {
                    output.response.request_focus();
                }
                ui.ctx().request_repaint();
            } else if active && focus {
                output.response.request_focus();
            }
            // Escape closes things and ends modes, but writing goes on.
            let filter = egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
            ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
            if let Some(vim) = &vim {
                view.draw(ui, vim, tab, &output.galley, output.galley_pos, block, look, focused);
            }
            match lit.as_ref().filter(|l| found.is_empty() && vim.is_some() && l.0 == (id, tab.version)) {
                Some((_, _, all)) => mark_found(ui, tab, all, all.iter().find(|m| m.contains(&tab.cursor)), &output, look),
                None => mark_found(ui, tab, found, current.as_ref(), &output, look),
            }
            if let Some(relative) = *numbers {
                count_lines(ui, tab, relative, &output, look);
            }
            if std::mem::take(reveal) && let Some(m) = current {
                let at = CCursor::new(tab.text[..tab.text.floor_char_boundary(m.start)].chars().count());
                ui.scroll_to_rect(output.galley.pos_from_cursor(at).translate(output.galley_pos.to_vec2()), Some(egui::Align::Center));
            }
            // As in other text, but with a key held, since the mouse is often over the text by chance.
            if output.response.hovered() && ui.input(|i| i.modifiers.command) && let Some(p) = output.response.hover_pos() {
                let place = byte_offset(&tab.text, output.galley.cursor_from_pos(p - output.galley_pos).index.0) as u32;
                if let Some(link) = tab.note.links.iter().find(|l| (l.offset..l.end).contains(&place)) {
                    let target = format!("{}{}", link.target, link.subpath.as_ref().map_or(String::new(), |s| format!("#{s}")));
                    let from = env.index.find(&tab.path);
                    reader::preview(&output.response, &target, env, memory, from);
                }
            }
            let pointer = Pointer { at: output.response.hover_pos(), clicked: output.response.clicked() };
            arrows(ui, tab, focused, &output, width, look);
            if active && numbers.is_none() && !kit::phone(ui) {
                level(ui, tab, focused, &output, look);
            }
            let chosen = if markdown && writing && !kit::phone(ui) { format_bar(ui, tab, bar, &output, look) } else { None };
            if chosen.is_some() {
                return chosen.map(Outcome::Run);
            }
            let (mut click, land) = draw(ui, tab, styled, heights, memory, env, &output, width, pointer);
            if let Some(at) = land.filter(|_| click.is_none() && !output.response.double_clicked()) {
                tab.select = Some(at..at);
                ui.ctx().request_repaint();
            }
            let phone = kit::phone(ui);
            if phone && live && click.is_none() && output.response.clicked() && let Some(p) = output.response.interact_pointer_pos() {
                // There is no key to hold, so links that look like some are followed, and those in
                // the lines being written are not.
                let cursor = output.galley.cursor_from_pos(p - output.galley_pos);
                let near = output.galley.pos_from_cursor(cursor).translate(output.galley_pos.to_vec2());
                let at = byte_offset(&tab.text, cursor.index.0);
                if (near.center().x - p.x).abs() < 14.0 && near.y_range().expand(4.0).contains(p.y) && !(shown.start..=shown.end).contains(&at) {
                    click = leads_to(tab, at);
                }
            }
            if let Some(click) = click {
                if phone && !focused {
                    // Nor does it open the keyboard.
                    output.response.surrender_focus();
                }
                // The cursor went to what was clicked, which was not to edit it.
                if !matches!(click, Click::Task(_)) {
                    tab.select = Some(before);
                }
                return Some(Outcome::Click(click));
            }
            // Pressing a suggestion takes the focus away before it is known what was pressed.
            let now = (id, tab.version);
            let changed = typed.replace(now).is_some_and(|last| last.0 == id && last != now);
            if (output.response.has_focus() || focused) && writing {
                update(suggestions, tab, env.index, env.vault, changed);
                let at = CCursor::new(tab.text[..tab.cursor].chars().count());
                let line = output.galley.pos_from_cursor(at).translate(output.galley_pos.to_vec2());
                crate::ui::keep_in_sight(ui, id, line);
                if popup(ui, tab, suggestions, line) {
                    output.response.request_focus();
                }
            }
            // The end of a long note does not stick to the end of the window.
            let space = ui.clip_rect().height();
            if output.galley.size().y + above > space - 48.0 {
                let under = ui.allocate_response(egui::vec2(width, (space * 0.4).round()), Sense::click());
                if under.on_hover_cursor(egui::CursorIcon::Text).clicked() {
                    tab.select = Some(tab.text.len()..tab.text.len());
                    output.response.request_focus();
                }
            }
            (output.response.clicked() && ui.input(|i| i.modifiers.command)).then_some(Outcome::Follow)
        })
        .inner
    })
    .inner
}

/// Colours what a search found.
fn mark_found(ui: &Ui, tab: &Tab, found: &[Range<usize>], current: Option<&Range<usize>>, output: &egui::text_edit::TextEditOutput, look: &Look) {
    if found.is_empty() {
        return;
    }
    let mut left = found.iter().peekable();
    let mut start = 0;
    for row in &output.galley.rows {
        let rest = &tab.text[start..];
        let end = start + rest.char_indices().nth(row.char_count_including_newline().0).map_or(rest.len(), |(i, _)| i);
        let rect = row.rect().translate(output.galley_pos.to_vec2());
        while let Some(m) = left.peek().filter(|m| m.start < end) {
            if ui.is_rect_visible(rect) && let Some(before) = tab.text.get(start..m.start.max(start)) && let Some(inside) = tab.text.get(m.start.max(start)..m.end.min(end)) {
                let from = before.chars().count();
                let x = |chars: usize| rect.left() + row.x_offset(chars.into());
                let area = egui::Rect::from_x_y_ranges(x(from)..=x(from + inside.trim_end_matches('\n').chars().count()), rect.y_range());
                let strength = if current == Some(*m) { 0.55 } else { 0.25 };
                // Nothing to see in what live preview hides. Letters are above the middle of their line.
                if area.width() > 1.0 {
                    let area = area.shrink2(egui::vec2(-1.0, area.height() * 0.13)).translate(egui::vec2(0.0, -area.height() * 0.05));
                    ui.painter().rect_filled(area, 3.0, look.colors.accent.gamma_multiply(strength));
                }
            }
            if m.end > end {
                break;
            }
            left.next();
        }
        start = end;
    }
}

/// Writes the numbers of lines next to them.
fn count_lines(ui: &Ui, tab: &Tab, relative: bool, output: &egui::text_edit::TextEditOutput, look: &Look) {
    let here = tab.text[..tab.text.floor_char_boundary(tab.cursor)].matches('\n').count();
    let (mut n, mut new) = (0, true);
    let mut start = 0;
    for row in &output.galley.rows {
        let rest = &tab.text[start..];
        let end = start + rest.char_indices().nth(row.char_count_including_newline().0).map_or(rest.len(), |(i, _)| i);
        let rect = row.rect().translate(output.galley_pos.to_vec2());
        // Lines in what is drawn as one block, or folded, have no height.
        if new && rect.height() > 4.0 && ui.is_rect_visible(rect.expand2(egui::vec2(4000.0, 0.0))) {
            let number = if relative && n != here { n.abs_diff(here) } else { n + 1 };
            let color = if n == here { look.colors.text } else { look.colors.dim };
            let at = egui::pos2(output.galley_pos.x - 24.0, rect.top() + (look.size * 0.775).min(rect.height() / 2.0));
            ui.painter().text(at, egui::Align2::RIGHT_CENTER, number, FontId::monospace(look.size * 0.8), color);
        }
        new = row.ends_with_newline;
        n += usize::from(new);
        start = end;
    }
}

/// How wide a formula in a line is, and how high its line has to be.
fn formula_size(ui: &Ui, tex: &str, look: &Look) -> Option<(f32, f32)> {
    formula::get(ui.ctx(), tex, false).map(|f| (f.width * look.size, formula::line_height(&f, look.size)))
}

/// Adds folded sections to the parts, as parts of no height with nothing in them.
fn with_folds(mut drawn: Vec<(Part, f32)>, folded: &[Range<usize>]) -> Vec<(Part, f32)> {
    if !folded.is_empty() {
        drawn.retain(|(p, _)| !folded.iter().any(|r| r.start < p.range.end && p.range.start < r.end));
        drawn.extend(folded.iter().map(|r| (Part { range: r.clone(), blocks: Rc::default(), key: 0 }, 0.0)));
        drawn.sort_by_key(|(p, _)| p.range.start);
    }
    drawn
}

/// Lets sections be folded with an arrow next to their heading.
fn arrows(ui: &Ui, tab: &mut Tab, focused: bool, output: &egui::text_edit::TextEditOutput, width: f32, look: &Look) {
    let mut headings = tab.note.headings.iter().map(|h| h.offset as usize).peekable();
    let (mut start, mut toggle) = (0, None);
    for row in &output.galley.rows {
        let Some(next) = headings.peek() else { break };
        let rest = &tab.text[start..];
        let end = start + rest.char_indices().nth(row.char_count_including_newline().0).map_or(rest.len(), |(i, _)| i);
        if *next < end {
            let at = *next;
            while headings.next_if(|h| *h < end).is_some() {}
            let rect = row.rect().translate(output.galley_pos.to_vec2());
            let line = egui::Rect::from_x_y_ranges(output.galley_pos.x..=output.galley_pos.x + width, rect.y_range());
            if rect.height() > 0.0 && ui.is_rect_visible(line) && fold::section(&tab.text, &tab.note.headings, at).is_some() {
                let folded = tab.folds.contains(&at);
                // Nothing is near to a finger, so there it is the heading that is being written.
                let here = focused && kit::phone(ui) && (start..end).contains(&tab.cursor);
                if fold::arrow(ui, line, folded, here, output.response.id.with(("fold", at)), look) {
                    toggle = Some(at);
                }
                if folded {
                    ui.painter().text(rect.right_center() + egui::vec2(6.0, 0.0), egui::Align2::LEFT_CENTER, "…", look.text(look.size, false), look.colors.dim);
                }
            }
        }
        start = end;
    }
    if let Some(at) = toggle {
        tab.fold(at);
        ui.ctx().request_repaint();
    }
}

/// Shows the level of the heading with the cursor next to it, which leads to the others.
fn level(ui: &Ui, tab: &mut Tab, focused: bool, output: &egui::text_edit::TextEditOutput, look: &Look) {
    let line = tab.line(tab.cursor.min(tab.text.len()));
    let Some(level) = tab.note.headings.iter().find(|h| line.contains(&(h.offset as usize))).map(|h| h.level) else { return };
    let row = output.galley.pos_from_cursor(CCursor::new(tab.text[..line.start].chars().count())).translate(output.galley_pos.to_vec2());
    let area = egui::Rect::from_min_size(egui::pos2(row.left() - 48.0, row.center().y - 12.0), egui::vec2(28.0, 24.0));
    if area.left() < ui.clip_rect().left() || !ui.is_rect_visible(row) {
        return;
    }
    // Pressing it takes the focus from the text.
    let id = output.response.id.with("level");
    let used = ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| area.contains(p)) || egui::Popup::is_id_open(ui.ctx(), id.with("popup"));
    if !focused && !used {
        return;
    }
    let response = ui.interact(area, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Level of the heading"));
    let color = if kit::over(&response) { look.colors.text } else { look.colors.dim };
    let h = ui.painter().text(area.left_center() + egui::vec2(3.0, -1.0), egui::Align2::LEFT_CENTER, "H", FontId::proportional(16.0), color);
    ui.painter().text(egui::pos2(h.right() + 1.0, h.bottom() - 2.0), egui::Align2::LEFT_BOTTOM, level, FontId::proportional(10.0), color);
    let mut new = None;
    egui::Popup::menu(&response).show(|ui| {
        ui.set_min_width(130.0);
        for n in 1..=6 {
            if ui.selectable_label(n == usize::from(level), format!("Heading {n}")).clicked() {
                new = Some(n);
            }
        }
        if ui.button("Text").clicked() {
            new = Some(0);
        }
    });
    if let Some(new) = new {
        tab.set_heading(new);
        output.response.request_focus();
    }
}

/// Buttons above selected text, for what is often done with it.
fn format_bar(ui: &Ui, tab: &Tab, bar: &mut Option<egui::Rect>, output: &egui::text_edit::TextEditOutput, look: &Look) -> Option<Command> {
    let selected = tab.selection.clone();
    let text = tab.text.get(selected.clone()).filter(|t| !t.trim().is_empty() && !t.contains('\n'));
    // Pressing a button takes the focus from the text for a moment.
    let over = bar.is_some_and(|b| ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| b.contains(p)));
    let selecting = ui.input(|i| i.pointer.any_down()) && !over;
    if text.is_none() || selecting || !(output.response.has_focus() || over) {
        *bar = None;
        return None;
    }
    let place = |at: usize| output.galley.pos_from_cursor(CCursor::new(tab.text[..at].chars().count())).translate(output.galley_pos.to_vec2());
    let (start, end) = (place(selected.start), place(selected.end));
    let space = ui.clip_rect();
    if start.bottom() < space.top() || start.top() > space.bottom() {
        *bar = None;
        return None;
    }
    let middle = if start.top() == end.top() { (start.left() + end.left()) / 2.0 } else { start.left() + 90.0 };
    // It may be in front of what is above the note.
    let window = ui.ctx().content_rect();
    let above = start.top() - 44.0 > window.top() + kit::STRIP;
    let (at, corner) = if above { (egui::pos2(middle, start.top() - 6.0), egui::Align2::CENTER_BOTTOM) } else { (egui::pos2(middle, end.bottom() + 6.0), egui::Align2::CENTER_TOP) };
    let style = tab.spans.iter().find(|s| s.range.start <= selected.start && selected.end <= s.range.end).map(|s| s.style).unwrap_or_default();
    let mut chosen = None;
    let area = egui::Area::new(output.response.id.with("format")).order(egui::Order::Middle).pivot(corner).fixed_pos(at).constrain_to(window.intersect(space.expand2(egui::vec2(0.0, 60.0))));
    let shown = area.show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).inner_margin(4).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for (icon, name, on, command) in [
                    (icon::BOLD, "Bold (Ctrl+B)", style.strong, Command::Bold), (icon::ITALIC, "Italic (Ctrl+I)", style.emphasis, Command::Italic),
                    (icon::STRIKE, "Strikethrough", style.strike, Command::Strike), (icon::HIGHLIGHTER, "Highlight", style.highlight, Command::Highlight),
                    (icon::CODE, "Code", style.code, Command::Code), (icon::LINK, "Link (Ctrl+K)", style.link, Command::InsertLink), (icon::ERASER, "Clear formatting", false, Command::Plain),
                ] {
                    if command == Command::Plain {
                        let (line, _) = ui.allocate_exact_size(egui::vec2(5.0, 18.0), Sense::hover());
                        ui.painter().vline(line.center().x, line.y_range(), Stroke::new(1.0, look.colors.line));
                    }
                    if kit::button(ui, icon, name, on).clicked() {
                        chosen = Some(command);
                    }
                }
            });
        });
    });
    *bar = Some(shown.response.rect);
    if over && ui.input(|i| i.pointer.any_pressed()) || chosen.is_some() {
        output.response.request_focus();
    }
    chosen
}

impl Styled {
    /// Gives parts as much room as they turned out to need, and moves what is below them, which
    /// takes a moment where a new layout of a long note takes many. `rows` has where the parts are.
    fn make_room(&mut self, heights: &HashMap<u64, f32>, rows: &[usize]) {
        let Some(laid) = &mut self.galley else { return };
        let scale = laid.scale;
        let round = |y: f32| (y * scale).round() / scale;
        let galley = Arc::make_mut(&mut laid.galley);
        let mut parts = self.drawn.iter_mut().zip(rows).filter(|((p, _), _)| !p.blocks.is_empty()).peekable();
        let mut y = 0.0;
        for (i, placed) in galley.rows.iter_mut().enumerate() {
            while let Some(((part, height), _)) = parts.next_if(|p| *p.1 == i) {
                let Some(new) = heights.get(&part.key).copied().filter(|h| h != height) else { continue };
                let row = Arc::make_mut(&mut placed.row);
                if let Some(first) = row.glyphs.iter_mut().find(|g| g.line_height == *height) {
                    first.line_height = new;
                }
                row.size.y = round(row.glyphs.iter().map(|g| g.line_height).fold(0.0, f32::max));
                let section = self.job.sections.partition_point(|s| s.byte_range.start.0 < part.range.start);
                if let Some(s) = self.job.sections.get_mut(section) {
                    s.format.line_height = Some(new);
                }
                *height = new;
            }
            placed.pos.y = y;
            y = round(y + placed.row.size.y);
        }
        galley.rect.max.y = y;
        galley.mesh_bounds = galley.mesh_bounds.union(galley.rect);
    }
}

/// Draws parts, bullets and checkboxes in the room left for them.
#[allow(clippy::too_many_arguments)]
fn draw(
    ui: &mut Ui, tab: &Tab, styled: &mut Styled, heights: &mut HashMap<u64, f32>, memory: &mut Memory, env: &mut Env, output: &egui::text_edit::TextEditOutput, width: f32,
    pointer: Pointer,
) -> (Option<Click>, Option<usize>) {
    let (look, origin) = (env.look, output.galley_pos.to_vec2());
    let from = env.index.find(&tab.path);
    // What was clicked, and otherwise where in the text a click on a block belongs.
    let (mut click, mut land) = (None, None);
    let (mut drawn, mut marks) = (styled.drawn.iter().enumerate().peekable(), styled.marks.iter().peekable());
    let mut formulas = styled.formulas.iter().peekable();
    // Letters sit a little above the middle of their line.
    let lift = egui::vec2(0.0, look.size * 0.07);
    let mut quoted = false;
    let mut start = 0;
    // The rows that the parts are in, and whether one needs another height.
    let (mut rows, mut other) = (Vec::with_capacity(styled.drawn.len()), false);
    for (n, row) in output.galley.rows.iter().enumerate() {
        let rest = &tab.text[start..];
        let end = start + rest.char_indices().nth(row.char_count_including_newline().0).map_or(rest.len(), |(i, _)| i);
        let rect = row.rect().translate(origin);
        let visible = ui.is_rect_visible(rect.expand2(egui::vec2(width, 1.0)));
        while let Some((i, (part, height))) = drawn.next_if(|(_, (p, _))| p.range.start < end || end == tab.text.len()) {
            rows.push(n);
            if !visible || part.blocks.is_empty() {
                continue;
            }
            let space = egui::Rect::from_min_size(egui::pos2(origin.x, rect.top()), egui::vec2(width, *height));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(space).id_salt((part.key, i)).layout(egui::Layout::top_down(egui::Align::Min)));
            child.set_width(width);
            child.add_space(3.0);
            let clicked = reader::blocks(&mut child, &part.blocks, env, memory, from, pointer);
            click = click.or(clicked);
            let shown = child.min_rect();
            if let Some(p) = pointer.at.filter(|p| pointer.clicked && shown.contains(*p)) {
                let part_of = (p - shown.min) / shown.size();
                land = Some(part.range.start + tables::place(&tab.text[part.range.clone()], part_of.x, part_of.y));
            }
            let height = (child.min_rect().height() + 3.0).ceil();
            other |= heights.insert(part.key, height) != Some(height) && height != styled.drawn[i].1;
        }
        while let Some(f) = formulas.next_if(|f| f.at < end) {
            if visible {
                // Its room comes after the first letter.
                let left = rect.left() + row.x_offset(tab.text[start..f.at].chars().count().into());
                formula::paint(ui, &f.tex, false, egui::pos2(left, formula::baseline(row, origin.y, look.size)), look.size, look.colors.text);
            }
        }
        while let Some(mark) = marks.next_if(|m| m.at < end) {
            quoted |= mark.quote;
            if !visible || mark.quote {
                continue;
            }
            let x = |at: usize| rect.left() + row.x_offset(tab.text[start..at].chars().count().into());
            match mark.task {
                Some((done, offset)) => {
                    let square = egui::Rect::from_center_size(egui::pos2(x(mark.at) + look.size * 0.56, rect.center().y) - lift, egui::Vec2::splat(look.size * 0.95));
                    reader::task_box(ui.painter(), square, done, &look.colors);
                    // Fingers get the whole height of the line, and the margin.
                    let area = if kit::phone(ui) { egui::Rect::from_x_y_ranges(square.left() - 20.0..=square.right() + 5.0, rect.y_range()) } else { square.expand(2.0) };
                    let response = ui.interact(area, output.response.id.with(offset), Sense::click());
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        click = Some(Click::Task(offset));
                    }
                }
                None => {
                    let middle = egui::pos2(x(mark.at) + look.size * 0.56, rect.center().y);
                    ui.painter().circle_filled(middle - lift, look.size * 0.16, look.colors.dim);
                }
            }
        }
        if quoted && visible {
            ui.painter().vline(origin.x + 2.0, rect.y_range(), Stroke::new(2.0, look.colors.accent));
        }
        quoted &= !row.ends_with_newline;
        start = end;
    }
    if other {
        styled.make_room(heights, &rows);
        ui.ctx().request_discard("a block has another height than expected");
    }
    (click, land)
}

fn find_parts(text: &str, sections: Vec<Section>, addons: &Addons) -> Vec<Part> {
    let wanted = |b: &Block| match b {
        Block::Table { .. } | Block::Callout { .. } | Block::Math(_) | Block::Properties(_) | Block::Rule => true,
        Block::Code { language, .. } => matches!(language.as_str(), "base" | "tasks" | "dataview" | "mermaid" | "query") || addons.draws(language),
        Block::Paragraph(text) => text.iter().any(|t| matches!(t, Inline::Embed { .. })),
        _ => false,
    };
    // A line with more than HTML in it is a paragraph, and changed where it is.
    let html = |r: &Range<usize>, blocks: &[Block]| text[r.clone()].starts_with('<') && !matches!(blocks, [Block::Paragraph(_)]);
    let mut sections = sections;
    // A picture at a side and the text next to it are drawn as one.
    for i in (1..sections.len()).rev() {
        if let ([Block::Paragraph(a)], [Block::Paragraph(b)]) = (&sections[i - 1].1[..], &sections[i].1[..])
            && let Some(both) = reader::beside(a, b)
        {
            sections[i - 1] = (sections[i - 1].0.start..sections[i].0.end, vec![Block::Paragraph(both)]);
            sections.remove(i);
        }
    }
    let all = sections.into_iter().filter(|(range, blocks)| !range.is_empty() && (html(range, blocks) || blocks.iter().any(wanted)));
    all.map(|(range, blocks)| {
        let mut hasher = DefaultHasher::new();
        text[range.clone()].hash(&mut hasher);
        Part { range, blocks: Rc::new(blocks), key: hasher.finish() }
    })
    .collect()
}

/// Where keys move the cursor that are about what is on the screen.
#[derive(Default)]
struct Go {
    /// A screen down, or up.
    page: Option<bool>,
    home: bool,
    shift: bool,
}

/// Handles keys that do something else than usual in Markdown. There is no more than one of these in
/// a frame, see `queue`.
fn keys(ui: &Ui, tab: &mut Tab, state: &mut Option<Suggestions>, copied: &mut Option<String>, indent: &str) -> Go {
    let mut go = Go::default();
    if tab.cursor > tab.text.len() {
        return go;
    }
    let mut events = ui.input_mut(|i| std::mem::take(&mut i.events));
    events.retain(|event| !key(ui, tab, state, copied, indent, event, &mut go));
    ui.input_mut(|i| {
        // What came in the meantime is after them.
        events.append(&mut i.events);
        i.events = events;
    });
    go
}

/// Returns whether that was all there is to do for a key.
fn key(ui: &Ui, tab: &mut Tab, state: &mut Option<Suggestions>, copied: &mut Option<String>, indent: &str, event: &egui::Event, go: &mut Go) -> bool {
    use egui::Event;
    let (key, modifiers) = match event {
        Event::Key { key, modifiers, pressed: true, .. } => (*key, *modifiers),
        Event::Text(text) => return !tab.is_plain() && (write::surround(tab, text) || write::pass(tab, text) || write::fence(tab, text)),
        Event::Paste(text) => return write::paste(tab, text, copied.as_deref()),
        Event::Copy | Event::Cut => {
            *copied = None;
            let line = tab.line(tab.cursor);
            if !tab.selection.is_empty() || tab.text[line.clone()].trim().is_empty() {
                return false;
            }
            // Without a selection, it is about the line.
            let text = format!("{}\n", &tab.text[line]);
            ui.ctx().copy_text(text.clone());
            *copied = Some(text);
            if *event == Event::Cut {
                write::delete_lines(tab);
            }
            return true;
        }
        _ => return false,
    };
    let (none, shift) = (modifiers.is_none(), modifiers.shift_only());
    if modifiers.command && !modifiers.alt && (key == Key::Z || key == Key::Y && !modifiers.shift) {
        tab.undo(key == Key::Y || modifiers.shift);
        return true;
    }
    if none && let Some(s) = state.as_mut().filter(|s| !s.dismissed && !s.items.is_empty()) {
        let last = s.items.len() - 1;
        match key {
            Key::ArrowUp => s.selected = Some(s.selected.and_then(|i| i.checked_sub(1)).unwrap_or(last)),
            Key::ArrowDown => s.selected = Some(s.selected.map_or(0, |i| if i == last { 0 } else { i + 1 })),
            Key::Escape => s.dismissed = true,
            Key::Tab => {
                let chosen = s.selected.unwrap_or(0);
                complete(tab, state, chosen);
            }
            Key::Enter if s.selected.is_some() => {
                let chosen = s.selected.unwrap();
                complete(tab, state, chosen);
            }
            _ => {}
        }
        if matches!(key, Key::ArrowUp | Key::ArrowDown | Key::Escape | Key::Tab) || key == Key::Enter && state.is_none() {
            return true;
        }
    }
    if !none && !shift {
        return false;
    }
    if matches!(key, Key::Enter | Key::Tab) && !(shift && key == Key::Enter) && !tab.is_plain() && tab.text[tab.line(tab.cursor)].trim_start().starts_with('|') {
        let to = match key {
            Key::Enter => tables::Move::Down,
            _ if shift => tables::Move::Previous,
            _ => tables::Move::Next,
        };
        if let Some(table) = Table::at(tab) {
            table.go(tab, to);
            return true;
        }
    }
    match key {
        Key::Enter => none && write::leave_link(tab) || write::enter(tab, shift, indent),
        Key::Backspace if none => write::backspace(tab, indent),
        Key::Tab => {
            if !write::indent(tab, indent, shift) {
                if indent == "\t" {
                    return false;
                }
                let at = tab.cursor;
                tab.replace(at..at, indent, at + indent.len()..at + indent.len());
            }
            true
        }
        Key::PageUp | Key::PageDown => {
            (go.page, go.shift) = (Some(key == Key::PageDown), shift);
            true
        }
        Key::Home => {
            (go.home, go.shift) = (true, shift);
            false
        }
        _ => false,
    }
}

/// Moves the cursor by a screen, or to where the text of its line starts. `before` is where it was.
fn travel(ui: &Ui, tab: &mut Tab, go: &Go, before: &Range<usize>, output: &mut egui::text_edit::TextEditOutput) {
    let Some(range) = output.cursor_range else { return };
    let to = if let Some(down) = go.page {
        let row = output.galley.pos_from_cursor(range.primary);
        let screen = (ui.clip_rect().height() - row.height() * 2.0).max(row.height());
        let by = if down { screen } else { -screen };
        ui.scroll_with_delta(egui::vec2(0.0, -by));
        output.galley.cursor_from_pos(egui::vec2(row.left(), row.center().y + by))
    } else {
        let at = byte_offset(&tab.text, range.primary.index.0);
        let line = tab.line(at);
        let start = line.start + write::content(&tab.text[line.clone()]);
        // Once more goes to the start of the line.
        if at != line.start || tab.cursor == start && before.is_empty() || tab.is_plain() {
            return;
        }
        CCursor::new(tab.text[..start].chars().count())
    };
    let new = CCursorRange { primary: to, secondary: if go.shift { range.secondary } else { to }, h_pos: None };
    output.state.cursor.set_char_range(Some(new));
    output.state.clone().store(ui.ctx(), output.response.id);
    output.cursor_range = Some(new);
}

/// What the text at a place leads to.
fn leads_to(tab: &Tab, at: usize) -> Option<Click> {
    static WEB: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r#"\[[^\]\n]*\]\(<?([a-zA-Z][a-zA-Z0-9+.-]*:[^)\s>]+)[^)\n]*\)|(https?://[^\s<>"]*[^\s<>".,;:!?)'])"#).unwrap());
    if let Some(link) = tab.note.links.iter().find(|l| (l.offset as usize..l.end as usize).contains(&at)) {
        return Some(Click::Vault(format!("{}{}", link.target, link.subpath.as_ref().map_or(String::new(), |s| format!("#{s}")))));
    }
    let here = |wanted: fn(&ape_core::Style) -> bool| tab.spans.iter().find(|s| s.range.contains(&at) && wanted(&s.style));
    if here(|s| s.code || s.math).is_some() {
        return None;
    }
    if let Some(tag) = here(|s| s.tag) {
        return Some(Click::Tag(tab.text[tag.range.clone()].trim_start_matches('#').to_owned()));
    }
    let line = tab.line(at);
    let found = WEB.captures_iter(&tab.text[line.clone()]).find(|c| c.get(0).unwrap().range().contains(&(at - line.start)))?;
    Some(Click::Web(found.get(1).or(found.get(2))?.as_str().to_owned()))
}

/// `typed` is whether the text changed. Going into a link that is there suggests nothing.
fn update(state: &mut Option<Suggestions>, tab: &Tab, index: &Index, vault: &Obsidian, typed: bool) {
    let before = &tab.text[tab.line(tab.cursor).start..tab.cursor];
    let after = |n: usize| (tab.cursor - n, &before[before.len() - n..]);
    let link = before.rfind("[[").map(|i| &before[i + 2..]).filter(|q| !q.contains([']', '|']));
    let word = before.len() - before.rfind(char::is_whitespace).map_or(0, |i| i + 1);
    // One at the start of a line may become a heading.
    let tag = after(word).1.strip_prefix('#').filter(|q| (!q.is_empty() || before.len() > word) && q.chars().all(|c| c.is_alphanumeric() || "_-/".contains(c)));
    let in_code = || tab.spans.iter().any(|s| s.style.code && s.range.contains(&(tab.cursor - 1)));
    let (start, query) = match (link, tag) {
        _ if !tab.selection.is_empty() => return *state = None,
        (Some(q), _) => after(q.len() - q.find('#').map_or(0, |i| i + 1)),
        (None, Some(q)) if !in_code() => after(q.len()),
        _ => return *state = None,
    };
    let old = state.as_ref().filter(|s| s.start == start);
    if old.is_some_and(|s| s.query == query) {
        return;
    }
    if old.is_none() && !typed {
        return *state = None;
    }
    let dismissed = old.is_some_and(|s| s.dismissed);
    let items = match link {
        Some(link) if link.contains('#') => {
            let name = link.split('#').next().unwrap();
            let other = index.resolve_at(name, &tab.path).and_then(|i| index.entries[i].note.as_ref());
            let note = if name.is_empty() { Some(&tab.note) } else { other };
            let wanted = query.to_lowercase();
            if let Some(id) = wanted.strip_prefix('^') {
                let ids = note.into_iter().flat_map(|n| &n.blocks).filter(|b| b.to_lowercase().contains(id));
                ids.take(8).map(|b| (format!("^{b}"), "Block".into())).collect()
            } else {
            let headings = note.into_iter().flat_map(|n| &n.headings).filter(|h| h.text.to_lowercase().contains(&wanted));
            headings.take(8).map(|h| (h.text.replace(['#', '|', '^', '[', ']'], " ").trim().to_owned(), format!("H{}", h.level))).collect()
            }
        }
        Some(_) => {
            let names = vault.ignored.last(index, fuzzy(index, query, 8)).into_iter().map(|i| {
                let folder = index.entries[i].path.rsplit_once('/').map_or(String::new(), |(d, _)| d.to_owned());
                let (link, wanted) = (vault.links.path(index, i, &tab.path), query.to_lowercase());
                let alias = index.entries[i].note.iter().flat_map(|n| &n.aliases).find(|a| a.to_lowercase().contains(&wanted));
                match alias.filter(|a| !wanted.is_empty() && !index.entries[i].path.to_lowercase().contains(&wanted) && !a.contains(['|', '[', ']'])) {
                    Some(alias) => (format!("{link}|{alias}"), folder),
                    None => (link, folder),
                }
            });
            let mut names: Vec<(String, String)> = names.collect();
            let name = query.trim();
            if !name.is_empty() && !name.starts_with('^') && index.resolve_at(name, &tab.path).is_none() && !names.iter().any(|n| n.0.eq_ignore_ascii_case(name)) {
                // Links can lead to what is written later.
                names.truncate(7);
                names.push((name.to_owned(), "New note".into()));
            }
            names
        }
        None => tags(index, query),
    };
    let markdown = link.filter(|_| vault.links.markdown).map(|q| (tab.cursor - q.len() - 2, vault.links));
    *state = Some(Suggestions { link: markdown, start, query: query.to_owned(), items, end: if link.is_some() { "]]" } else { "" }, selected: (link.is_some() || !is_tag(index, query)).then_some(0), dismissed });
}

/// Whether notes have this tag.
fn is_tag(index: &Index, tag: &str) -> bool {
    index.entries.iter().filter_map(|e| e.note.as_ref()).flat_map(|n| &n.tags).any(|t| t.to_lowercase() == tag.to_lowercase())
}

/// Tags with this text in them: those that start with it first, then the ones used most.
fn tags(index: &Index, query: &str) -> Vec<(String, String)> {
    let query = query.to_lowercase();
    let mut found: HashMap<String, (&str, usize)> = HashMap::new();
    for tag in index.entries.iter().filter_map(|e| e.note.as_ref()).flat_map(|n| &n.tags) {
        let lower = tag.to_lowercase();
        if lower.contains(&query) {
            found.entry(lower).or_insert((tag, 0)).1 += 1;
        }
    }
    // Nothing is left to complete, so that Enter starts a new line.
    found.remove(&query);
    let mut found: Vec<_> = found.into_iter().collect();
    found.sort_by_key(|(lower, (_, count))| (!lower.starts_with(&query), std::cmp::Reverse(*count), lower.clone()));
    found.into_iter().take(8).map(|(_, (tag, count))| (tag.to_owned(), count.to_string())).collect()
}

fn complete(tab: &mut Tab, state: &mut Option<Suggestions>, chosen: usize) {
    let Some(s) = state.take() else { return };
    let end = tab.cursor + if tab.text[tab.cursor..].starts_with(s.end) { s.end.len() } else { 0 };
    let (mut start, mut text) = (s.start, format!("{}{}", s.items[chosen].0, s.end));
    if let Some((from, links)) = s.link {
        let whole = format!("{}{}", &tab.text[from + 2..s.start], s.items[chosen].0);
        let (target, label) = whole.split_once('|').map_or((whole.as_str(), None), |(t, l)| (t, Some(l)));
        let (path, part) = target.split_once('#').unwrap_or((target, ""));
        (start, text) = (from, links.write(path, part, label));
    }
    tab.replace(start..end, &text, start + text.len()..start + text.len());
}

/// Shows what could be written here. Returns whether one was chosen.
fn popup(ui: &Ui, tab: &mut Tab, state: &mut Option<Suggestions>, line: egui::Rect) -> bool {
    let Some(s) = state.as_ref().filter(|s| !s.dismissed && !s.items.is_empty()) else { return false };
    let mut chosen = None;
    // On a phone, they are next to the keyboard, where the fingers are, unless that is where one
    // is writing.
    let (phone, space) = (kit::phone(ui), ui.clip_rect());
    // Half of the last one shows that there are more below it.
    let rows = |n: usize| (kit::row(ui) + 1.0) * if n > 4 { 3.5 } else { n as f32 };
    let mut area = egui::Area::new(egui::Id::new("suggestions")).order(egui::Order::Foreground);
    if phone {
        let high = rows(s.items.len()) + 12.0;
        let below = line.bottom() + 8.0 < space.bottom() - high;
        area = area.constrain(false).fixed_pos(if below { egui::pos2(space.left(), space.bottom() - high) } else { space.left_top() });
    } else {
        area = area.fixed_pos(line.left_bottom() + egui::vec2(0.0, 4.0));
    }
    area.show(ui.ctx(), |ui| {
        let frame = if phone { egui::Frame::new().fill(kit::colors(ui).side).inner_margin(6).shadow(ui.visuals().popup_shadow) } else { egui::Frame::popup(ui.style()) };
        frame.show(ui, |ui| {
            ui.set_width(if phone { space.width() - 12.0 } else { 340.0 });
            ui.spacing_mut().item_spacing.y = 1.0;
            let high = if phone { rows(s.items.len()) } else { f32::INFINITY };
            // It starts at the top for every letter that is typed.
            egui::ScrollArea::vertical().id_salt((s.start, &s.query)).max_height(high).show(ui, |ui| {
                for (i, (name, folder)) in s.items.iter().enumerate() {
                    let row = kit::Row { title: name, right: folder, selected: Some(i) == s.selected, ..Default::default() };
                    if row.show(ui).clicked() {
                        chosen = Some(i);
                    }
                }
            });
        });
    });
    if let Some(i) = chosen {
        complete(tab, state, i);
    }
    chosen.is_some()
}

/// How far the text of a list item is from its bullet's left side, in parts of the text size.
const INDENT: f32 = 1.45;

fn byte_offset(text: &str, chars: usize) -> usize {
    text.char_indices().nth(chars).map_or(text.len(), |(i, _)| i)
}

/// Styles Markdown. `active` is what shows its punctuation, and the start of the line that does so
/// even for its bullet. `drawn` has the parts to leave room for, in order, with their heights.
fn style(text: &str, spans: &[Span], (active, raw): (&Range<usize>, Option<usize>), drawn: &[(Part, f32)], look: &Look, size: &dyn Fn(&str) -> Option<(f32, f32)>) -> (LayoutJob, Vec<Mark>, Vec<Formula>) {
    let mut job = LayoutJob::default();
    // Empty sections would only take time.
    let chip = std::cell::Cell::new(false);
    let add = |job: &mut LayoutJob, text: &str, format: TextFormat| {
        if !text.is_empty() {
            // The box behind code needs room before and after it.
            let code = format.expand_bg == Behind::Code as u32 as f32;
            let space = if chip.replace(code) != code { kit::CHIP } else { 0.0 };
            job.append(text, space, format);
        }
    };
    let mut marks = Vec::new();
    let mut formulas = Vec::new();
    // The characters stay, because the cursor's place is counted in them, but take up next to
    // no room.
    let tiny = TextFormat { font_id: FontId::new(0.1, FontFamily::Proportional), color: Color32::TRANSPARENT, ..Default::default() };
    // Embeds that are not drawn keep their brackets.
    let mut embed = false;
    // Whether the last span was in a block of code, and what it is written in.
    let (mut fenced, mut language) = (false, "");
    let mut drawn = drawn.iter().peekable();
    // Where the line of a finished task ends.
    let mut done = 0;
    for span in spans {
        let mut normal = format(&span.style, look);
        // Columns only line up if every letter is as wide as the others.
        let row = !span.style.code && text[text[..span.range.start].rfind('\n').map_or(0, |i| i + 1)..].trim_start_matches([' ', '\t']).starts_with('|');
        if row {
            normal.font_id = look.code(look.size - 1.5);
        }
        let source = &text[span.range.clone()];
        // The closing fence can be the end of the text.
        let block = span.style.code && (source.contains('\n') || (fenced && span.style.markup));
        if block {
            kit::behind(&mut normal, Behind::Block);
            if span.style.markup {
                let name = source.trim_start_matches(['`', '~', ' ', '\t', '\n']);
                language = name.split([' ', '\n', '{', ',']).next().unwrap_or("").trim();
            }
        }
        fenced = block;
        let mut at = span.range.start;
        while at < span.range.end {
            while drawn.next_if(|(p, _)| p.range.end <= at).is_some() {}
            let end = match drawn.peek() {
                Some((p, height)) if p.range.start <= at => {
                    let end = p.range.end.min(span.range.end);
                    // The first character makes the room, and the others none.
                    let first = if at == p.range.start { at + text[at..].chars().next().map_or(0, char::len_utf8) } else { at };
                    add(&mut job, &text[at..first], TextFormat { line_height: Some(*height), ..tiny.clone() });
                    add(&mut job, &text[first..end], TextFormat { line_height: Some(0.0), ..tiny.clone() });
                    at = end;
                    continue;
                }
                Some((p, _)) => p.range.start.min(span.range.end),
                None => span.range.end,
            };
            let away = end < active.start || active.end < at;
            if look.live && span.style.math && away && end == span.range.end && at == span.range.start && !text[at..end].contains('\n') {
                let tex = text[at..end].trim_matches('$');
                if let Some((width, height)) = size(tex) {
                    formula::placeholder(&mut job, &text[at..end], width, height);
                    formulas.push(Formula { at, tex: tex.to_owned() });
                    at = end;
                    continue;
                }
            }
            if block && !span.style.markup {
                let colored = reader::highlight(language, &text[at..end], look);
                for s in &colored.sections {
                    let part = &colored.text[s.byte_range.start.0..s.byte_range.end.0];
                    add(&mut job, part, TextFormat { color: s.format.color, ..normal.clone() });
                }
                at = end;
                continue;
            }
            if block && look.live {
                // The fences are the space around the code, and only its language is shown.
                for piece in text[at..end].split_inclusive('\n') {
                    let content = piece.trim_end_matches(['\n', '\r']);
                    if active.start <= at + content.len() && at <= active.end {
                        add(&mut job, piece, normal.clone());
                    } else {
                        let fence = content.len() - content.trim_start_matches([' ', '\t', '`', '~']).len();
                        let line_height = if fence > 0 && fence == content.len() { Some((look.size * 0.8).round()) } else { normal.line_height };
                        add(&mut job, &piece[..fence], TextFormat { font_id: tiny.font_id.clone(), color: Color32::TRANSPARENT, line_height, ..normal.clone() });
                        add(&mut job, &piece[fence..], TextFormat { font_id: look.code(look.size * 0.75), line_height, ..normal.clone() });
                    }
                    at += piece.len();
                }
                continue;
            }
            if look.live && span.style.hide && away && !text[at..end].contains('\n') {
                add(&mut job, &text[at..end], TextFormat { line_height: normal.line_height, ..tiny.clone() });
                at = end;
                continue;
            }
            if !look.live || !span.style.markup || span.style.quiet {
                if at < done && !span.style.markup {
                    let end = end.min(done);
                    let struck = TextFormat { color: look.colors.dim, strikethrough: Stroke::new(1.0, look.colors.dim), ..normal.clone() };
                    add(&mut job, &text[at..end], struck);
                    at = end;
                    continue;
                }
                add(&mut job, &text[at..end], normal.clone());
                at = end;
                continue;
            }
            let keep = embed && text[at..end].starts_with(']');
            embed = text[at..end].contains("![");
            for piece in text[at..end].split_inclusive('\n') {
                let content = piece.trim_end_matches(['\n', '\r']);
                let new_line = at == 0 || text.as_bytes()[at - 1] == b'\n';
                let whole_line = new_line && text[at + content.len()..].chars().next().is_none_or(|c| matches!(c, '\n' | '\r'));
                let plain = active.start <= at && at <= active.end;
                let hidden = if whole_line || keep || plain { content.len() } else { hidden_from(content, new_line) };
                let mark = if new_line { mark(content) } else { None };
                if let Some((_, Some(('x' | 'X' | '-', _)))) = mark {
                    done = at + text[at..].find('\n').unwrap_or(text.len() - at);
                }
                let mark = mark.filter(|_| raw != Some(at));
                if new_line && !plain && content.trim_start().starts_with('>') {
                    // A line is drawn here instead.
                    marks.push(Mark { at, task: None, quote: true });
                    add(&mut job, &piece[..content.len()], TextFormat { color: Color32::TRANSPARENT, ..normal.clone() });
                    add(&mut job, &piece[content.len()..], normal.clone());
                    at += piece.len();
                    continue;
                }
                let from = mark.as_ref().map_or(0, |(r, _)| {
                    let indent = TextFormat { extra_letter_spacing: if piece.starts_with(' ') { look.size * 0.2 } else { 0.0 }, ..normal.clone() };
                    add(&mut job, &piece[..r.start], indent);
                    // A bullet or box is drawn here instead, with the same room for all of them.
                    // It cannot come before the first letter of a line.
                    let end = r.end + usize::from(piece[r.end..].starts_with(' '));
                    let none = TextFormat { line_height: normal.line_height, ..tiny.clone() };
                    add(&mut job, &piece[r.start..end - 1], none.clone());
                    job.append(&piece[end - 1..end], look.size * INDENT, none);
                    end
                });
                let hidden = hidden.max(from);
                marks.extend(mark.map(|(r, task)| Mark { at: at + r.start, task: task.map(|(done, offset)| (done, at + offset)), quote: false }));
                add(&mut job, &piece[from..hidden], normal.clone());
                add(&mut job, &piece[hidden..content.len()], TextFormat { line_height: normal.line_height, ..tiny.clone() });
                add(&mut job, &piece[content.len()..], normal.clone());
                at += piece.len();
            }
        }
    }
    (job, marks, formulas)
}

/// A bullet at the start of a line, together with a checkbox if there is one: where it is, and
/// what is in the box and where its `[ ]` starts.
#[allow(clippy::type_complexity)]
fn mark(line: &str) -> Option<(Range<usize>, Option<(char, usize)>)> {
    let marker = list_marker(line);
    let bullet = !marker.is_empty() && matches!(line.as_bytes()[marker.start], b'-' | b'*' | b'+') && !line[..marker.start].contains('>');
    if !bullet {
        return None;
    }
    let state = line[marker.end..].strip_prefix('[').and_then(|r| r.chars().next()).filter(|c| {
        let after = &line[marker.end + 1 + c.len_utf8()..];
        !matches!(c, '[' | ']') && (after == "]" || after.starts_with("] "))
    });
    match state {
        Some(state) => Some((marker.start..marker.end + 2 + state.len_utf8(), Some((state, marker.end)))),
        None => Some((marker.start..marker.start + 1, None)),
    }
}

/// Where the punctuation that live preview hides begins.
fn hidden_from(piece: &str, new_line: bool) -> usize {
    let mut start = 0;
    if new_line {
        start = list_marker(piece).end;
        if let Some(c) = piece[start..].strip_prefix('[').and_then(|r| r.chars().next()) && piece[start + 1 + c.len_utf8()..].starts_with(']') {
            start += 2 + c.len_utf8();
        }
    }
    let rest = &piece[start..];
    let marks = !rest.trim().is_empty() && rest.chars().all(|c| "*_~#=` ".contains(c));
    let link = (rest.starts_with('[') && !rest.starts_with("[^")) || rest.starts_with(']');
    if marks || link { start } else { piece.len() }
}

fn format(s: &Style, look: &Look) -> TextFormat {
    let c = &look.colors;
    let size = if s.heading > 0 { look.heading(s.heading) } else { look.size };
    let color = if s.markup {
        c.dim
    } else if s.highlight && s.color.is_none() && !s.link {
        c.bright
    } else if let Some([r, g, b]) = s.color {
        Color32::from_rgb(r, g, b)
    } else if s.link || s.tag {
        c.accent
    } else if s.heading > 0 {
        c.heads[usize::from(s.heading.min(6) - 1)]
    } else if s.strong {
        c.bright
    } else {
        c.text
    };
    let font_id = if s.code {
        look.code(size - 1.5)
    } else {
        look.text(size, s.strong || s.heading > 0)
    };
    let mut format = TextFormat {
        line_height: Some((size * LINE).round()),
        font_id,
        color,
        italics: s.emphasis,
        strikethrough: if s.strike { Stroke::new(1.0, color) } else { Stroke::NONE },
        ..Default::default()
    };
    if s.raised || s.lowered {
        format.font_id.size *= 0.75;
        format.line_height = Some((size * 1.2).round());
        format.valign = if s.raised { egui::Align::TOP } else { egui::Align::BOTTOM };
    }
    if s.key {
        format.font_id = look.code(size - 2.5);
    }
    if s.highlight && !s.markup {
        kit::behind(&mut format, Behind::Highlight);
    } else if (s.underline || s.link) && !s.markup {
        kit::behind(&mut format, Behind::Under);
    } else if (s.code || s.key) && !s.markup {
        kit::behind(&mut format, Behind::Code);
    }
    format
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::DARK;
    use ape_core::spans;

    #[test]
    fn live_preview_hides_only_punctuation_elsewhere() {
        let look = Look { colors: DARK.colors, size: 15.0, width: 700.0, live: true, title: true, web: false, strict: false, font: Default::default() };
        let shown = |text: &str, active: Range<usize>| -> String {
            let (job, ..) = style(text, &spans(text), (&active, None), &[], &look, &|_| Some((5.0, 23.0)));
            assert_eq!(job.text, text);
            job.sections.iter().filter(|s| s.format.font_id.size > 1.0).map(|s| &text[s.byte_range.start.0..s.byte_range.end.0]).collect()
        };
        let away = usize::MAX..usize::MAX;
        for (text, want) in [
            ("# Big **b**\n", "Big b\n"),
            ("- **a** [[N|shown]] [w](u)\n- [ ] ~~x~~", "a shown w\nx"),
            ("---\n\n***\n\n> q\n", "---\n\n***\n\n> q\n"),
            ("---\na: b\n---\n\n| a | *b* |\n|--|--|\n", "---\na: b\n---\n\n| a | b |\n|--|--|\n"),
            ("```rs\nx\n```\n", "rs\nx\n\n"),
            ("a ==b== `c` ``d`e``\n\nT\n===\n", "a b c d`e\n\nT\n===\n"),
            ("![[p.png]] [^1]\n\n[^1]: *n*", "![[p.png]] 1\n\n[^1]: n"),
            ("- [/] a <u>b</u><br>c", "a b<br>c"),
        ] {
            assert_eq!(shown(text, away.clone()), want, "{text:?}");
        }
        assert_eq!(shown("**a**\n**b**\n", 6..11), "a\n**b**\n");
        assert_eq!(shown("a $x^2$ b\n$y$ $ $", 11..12), "a  b\n$y$ $ $");
        let (_, _, formulas) = style("a $x^2$ b", &spans("a $x^2$ b"), (&away, None), &[], &look, &|_| Some((5.0, 23.0)));
        assert_eq!(formulas.iter().map(|f| (f.at, f.tex.as_str())).collect::<Vec<_>>(), [(2, "x^2")]);
    }

    #[test]
    fn parts_and_marks() {
        let look = Look { colors: DARK.colors, size: 15.0, width: 700.0, live: true, title: true, web: false, strict: false, font: Default::default() };
        let text = "---\na: é\n---\n- [x] t\n  * b\n1. n\n\n| a |\n|--|\n| **b** |\n\n![[p.png]]\n\nsee ![[p.png]]\n\n```x\ny\n```\n***";
        let parts = find_parts(text, sections(text), &Addons::default());
        let found: Vec<&str> = parts.iter().map(|p| &text[p.range.clone()]).collect();
        assert_eq!(found, ["---\na: é\n---", "| a |\n|--|\n| **b** |", "![[p.png]]", "see ![[p.png]]", "***"]);
        let drawn: Vec<_> = parts.into_iter().map(|p| (p, 50.0)).collect();
        let (job, marks, _) = style(text, &spans(text), (&(usize::MAX..usize::MAX), None), &drawn, &look, &|_| Some((5.0, 23.0)));
        assert_eq!(job.text, text);
        assert_eq!(job.sections.iter().filter(|s| s.format.line_height == Some(50.0)).count(), 5);
        let at = |t: &str| text.find(t).unwrap();
        assert_eq!(marks, [Mark { at: at("- [x]"), task: Some(('x', at("[x]"))), quote: false }, Mark { at: at("* b"), task: None, quote: false }]);
        // A picture at a side is drawn together with the text next to it.
        let text = "![[p.png#right]]\n\nb *c*\n\nd";
        let parts = find_parts(text, sections(text), &Addons::default());
        assert_eq!(parts.iter().map(|p| text[p.range.clone()].trim_end()).collect::<Vec<_>>(), ["![[p.png#right]]\n\nb *c*"]);
    }

    /// `cargo test --release steps -- --ignored --nocapture`
    #[test]
    #[ignore = "measures time"]
    fn steps() {
        let part = "## Part\n\nSome **bold** text with a [[Welcome]] link, #tag and `code`, long enough to wrap around once or maybe even twice in the window.\n\n- [ ] task\n- item\n\n| a | b |\n|--|--:|\n| 1 | 2 |\n\n> [!tip] Tip\n> body\n\n";
        let mut text = part.repeat(100 * 1024 / part.len());
        let look = Look { colors: DARK.colors, size: 15.0, width: 700.0, live: true, title: true, web: false, strict: false, font: Default::default() };
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        for _ in 0..4 {
            text.insert(0, 'x');
            let _ = ctx.run_ui(Default::default(), |ui| {
                let mut last = std::time::Instant::now();
                let mut lap = |name: &str| {
                    println!("{name}: {:.2?}", last.elapsed());
                    last = std::time::Instant::now();
                };
                ape_core::parse(&text);
                lap("parse");
                let spans = spans(&text);
                lap("spans");
                let parts = find_parts(&text, sections(&text), &Addons::default());
                lap("parts");
                let drawn: Vec<_> = parts.into_iter().map(|p| (p, 50.0)).collect();
                let (mut job, ..) = style(&text, &spans, (&(0..10), None), &drawn, &look, &|_| Some((5.0, 23.0)));
                println!("{} spans, {} sections", spans.len(), job.sections.len());
                lap("style");
                job.wrap.max_width = 700.0;
                let copy = job.clone();
                lap("clone");
                let galley = ui.fonts_mut(|f| f.layout_job(copy));
                lap("layout");
                ui.fonts_mut(|f| f.layout_job(job));
                lap("layout again");
                println!("{} rows", galley.rows.len());
            });
        }
    }

    #[test]
    fn room_is_made_as_by_a_new_layout() {
        let look = Look { colors: DARK.colors, size: 15.0, width: 700.0, live: true, title: true, web: false, strict: false, font: Default::default() };
        let text = "# One\n\n| a |\n|--|\n| b |\n\nSome text\n\n> [!tip] Two\n> c\n\n![[p.png]]\nEnd\n\n| a |\n|--|\n| b |\n";
        let (parts, (_, spans, _)) = (find_parts(text, sections(text), &Addons::default()), analyse(text));
        assert_eq!(parts.len(), 4);
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let _ = ctx.run_ui(Default::default(), |ui| {
            let laid = |height: &dyn Fn(&Part) -> f32| {
                let drawn: Vec<_> = parts.iter().map(|p| (p.clone(), height(p))).collect();
                let (job, marks, formulas) = style(text, &spans, (&(usize::MAX..usize::MAX), None), &drawn, &look, &|_| None);
                let galley = ui.fonts_mut(|f| f.layout_job(job.clone()));
                let laid = Laid { galley, wrap: 0.0, scale: ui.ctx().pixels_per_point(), fill: 0.0, pass: 0 };
                Styled { key: (egui::Id::NULL, 0, 0..0, None, look), drawn, marks, formulas, job, galley: Some(laid) }
            };
            let heights: HashMap<_, _> = parts.iter().map(|p| (p.key, 30.0 + (p.key % 90) as f32)).collect();
            let (mut a, b) = (laid(&|_| 24.0), laid(&|p| heights[&p.key]));
            let rows: Vec<_> = parts.iter().map(|p| text[..p.range.start].matches('\n').count()).collect();
            a.make_room(&heights, &rows);
            let places = |s: &Styled| s.galley.as_ref().unwrap().galley.rows.iter().map(|r| r.rect()).collect::<Vec<_>>();
            assert_eq!(places(&a), places(&b));
            assert_eq!(a.job, b.job);
            assert_eq!(a.galley.unwrap().galley.rect, b.galley.unwrap().galley.rect);
            assert!(a.drawn.iter().zip(&b.drawn).all(|(a, b)| a.1 == b.1));
        });
    }
}
