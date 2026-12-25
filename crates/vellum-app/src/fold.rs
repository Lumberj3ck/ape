//! Sections folded away under their heading. A fold is the byte offset of its heading.

use crate::theme::Look;
use eframe::egui::{self, Color32, Sense, Ui, pos2, vec2};
use std::ops::Range;
use vellum_core::Heading;

/// What is under the heading at `at`, up to the next one of its level.
pub fn section(text: &str, headings: &[Heading], at: usize) -> Option<Range<usize>> {
    let i = headings.binary_search_by_key(&(at as u32), |h| h.offset).ok()?;
    let line = |from: usize| text[from..].find('\n').map_or(text.len(), |n| from + n + 1);
    let mut start = line(text.get(at..).map(|_| at)?);
    if !text[at..].starts_with('#') {
        // Underlined.
        start = line(start);
    }
    let next = headings[i + 1..].iter().find(|h| h.level <= headings[i].level);
    let end = next.map_or(text.len(), |h| text[..h.offset as usize].rfind('\n').map_or(0, |n| n + 1));
    (start < end && !text[start..end].trim().is_empty()).then_some(start..end)
}

/// What the folds hide, in order. Folds inside others add nothing.
pub fn hidden(text: &str, headings: &[Heading], folds: &[usize]) -> Vec<Range<usize>> {
    let mut all: Vec<_> = folds.iter().filter_map(|at| section(text, headings, *at)).collect();
    all.sort_by_key(|r| r.start);
    let mut end = 0;
    all.retain(|r| r.start >= end && { end = r.end; true });
    all
}

pub fn hides(range: &Range<usize>, at: usize, text: &str) -> bool {
    range.start <= at && (at < range.end || range.end == text.len())
}

/// Opens everything that hides a place.
pub fn open(folds: &mut Vec<usize>, text: &str, headings: &[Heading], at: usize) {
    folds.retain(|f| section(text, headings, *f).is_some_and(|r| !hides(&r, at, text)));
}

/// Keeps folds at their headings after an edit.
pub fn shift(folds: &mut Vec<usize>, old: &str, new: &str) {
    if folds.is_empty() {
        return;
    }
    let same = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    let most = old.len().min(new.len()) - same;
    let after = old.bytes().rev().zip(new.bytes().rev()).take(most).take_while(|(a, b)| a == b).count();
    folds.retain_mut(|f| {
        if *f < same {
            return true;
        }
        let kept = *f >= old.len() - after;
        if kept {
            *f = *f + new.len() - old.len();
        }
        kept
    });
}

/// The arrow left of a heading, which shows when the mouse is near or the section is folded.
/// Returns whether it was clicked.
pub fn arrow(ui: &Ui, line: egui::Rect, folded: bool, id: egui::Id, look: &Look) -> bool {
    let area = egui::Rect::from_center_size(pos2(line.left() - 10.0, line.center().y), vec2(16.0, line.height().min(28.0)));
    let near = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| line.y_range().contains(p.y) && (area.left() - 8.0..line.right()).contains(&p.x));
    let near = near && ui.ui_contains_pointer();
    if !folded && !near {
        return false;
    }
    let response = ui.interact(area, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let color = if response.hovered() { look.colors.text } else { look.colors.dim };
    let (c, s) = (area.center(), 4.0);
    let points = if folded { vec![c + vec2(-0.6 * s, -s), c + vec2(0.8 * s, 0.0), c + vec2(-0.6 * s, s)] } else { vec![c + vec2(-s, -0.6 * s), c + vec2(s, -0.6 * s), c + vec2(0.0, 0.8 * s)] };
    ui.painter().add(egui::Shape::convex_polygon(points, color, egui::Stroke::new(0.0, Color32::TRANSPARENT)));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, if folded { "Unfold section" } else { "Fold section" }));
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use vellum_core::parse;

    #[test]
    fn sections_follow_levels_and_edits() {
        let text = "a\n# One\nx\n## Two\ny\n\nThree\n=====\nz é\n# Empty\n\n# End\nlast";
        let headings = parse(text).headings;
        let at = |t: &str| text.find(t).unwrap();
        let of = |t: &str| section(text, &headings, at(t)).map(|r| &text[r]);
        assert_eq!((of("# One"), of("## Two"), of("Three"), of("# Empty"), of("# End")), (Some("x\n## Two\ny\n\n"), Some("y\n\n"), Some("z é\n"), None, Some("last")));
        assert_eq!(section(text, &headings, 3), None);
        assert_eq!(hidden(text, &headings, &[at("Three"), at("## Two"), at("# One")]).len(), 2);

        let mut folds = vec![at("# One"), at("## Two"), at("Three")];
        open(&mut folds, text, &headings, at("y"));
        assert_eq!(folds, [at("Three")]);
        let mut folds = vec![at("# One"), at("Three"), at("# End")];
        let new = text.replace("Two\ny", "Two\nyyy");
        shift(&mut folds, text, &new);
        assert_eq!(folds, [new.find("# One").unwrap(), new.find("Three").unwrap(), new.find("# End").unwrap()]);
        // A new line before a heading moves it, and deleting it ends the fold.
        for (new, want) in [("\n# A\n# B\n", &[1, 5][..]), ("# A\n", &[0])] {
            let mut folds = vec![0, 4];
            shift(&mut folds, "# A\n# B\n", new);
            assert_eq!(folds, want);
        }
    }
}
