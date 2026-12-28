//! Editing Markdown tables with the keyboard: moving between cells keeps the columns in line.

use crate::workspace::Tab;
use std::ops::Range;

pub struct Table {
    /// The lines of the table in the note, without the last line end.
    range: Range<usize>,
    /// Without the line that divides the head from the rest.
    rows: Vec<Vec<String>>,
    /// From that line: whether there is a `:` on the left and right.
    align: Vec<(bool, bool)>,
    row: usize,
    column: usize,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Move {
    Next,
    Previous,
    Down,
}

/// The cells of a line, and in which of them `at` is.
fn cells(line: &str, at: usize) -> (Vec<String>, usize) {
    let start = line.len() - line.trim_start().len();
    let body = line[start..].strip_prefix('|').map_or(start, |_| start + 1);
    let (mut out, mut last, mut inside, mut place) = (Vec::new(), body, false, None);
    let mut escaped = false;
    for (i, c) in line[body..].char_indices().map(|(i, c)| (body + i, c)) {
        if c == '`' && !escaped {
            inside = !inside && line[i + 1..].contains('`');
        }
        if c == '|' && !escaped && !inside {
            if at <= i && place.is_none() {
                place = Some(out.len());
            }
            out.push(line[last..i].trim().to_owned());
            last = i + 1;
        }
        escaped = c == '\\' && !escaped;
    }
    if !line[last..].trim().is_empty() {
        out.push(line[last..].trim().to_owned());
    }
    let place = place.unwrap_or(out.len().saturating_sub(1));
    (out, place)
}

fn divides(line: &str) -> bool {
    let line = line.trim();
    line.contains('-') && line.contains('|') && line.chars().all(|c| "|-: \t".contains(c))
}

/// Where in the text of a table or another block something is that is this far to the right and
/// down in how it is drawn, from 0 to 1. The widths of columns are not known here.
pub fn place(text: &str, right: f32, down: f32) -> usize {
    let mut lines: Vec<&str> = text.trim_end_matches('\n').split('\n').collect();
    let table = lines.len() > 1 && divides(lines[1]);
    if table {
        lines.remove(1);
    }
    let nth = |part: f32, count: usize| ((part.clamp(0.0, 1.0) * count as f32) as usize).min(count - 1);
    let line = lines[nth(down, lines.len())];
    let start = line.as_ptr() as usize - text.as_ptr() as usize;
    if !table {
        return start + line.len();
    }
    // To the end of what is in the cell.
    let count = cells(line, 0).0.len();
    if count == 0 {
        return start + line.len();
    }
    let column = nth(right, count);
    let ends = line.char_indices().filter(|(_, c)| *c == '|').map(|(i, _)| i).chain([line.len()]);
    let end = ends.filter(|i| !line[..*i].trim().is_empty()).find(|i| cells(line, *i).1 == column).unwrap_or(line.len());
    start + line[..end].trim_end().len()
}

impl Table {
    /// The table that the cursor is in.
    pub fn at(tab: &Tab) -> Option<Table> {
        let is_row = |r: &Range<usize>| tab.text[r.clone()].trim_start().starts_with('|');
        let here = tab.line(tab.cursor.min(tab.text.len()));
        if !is_row(&here) || tab.spans.iter().any(|s| s.style.code && s.range.contains(&here.start) && tab.text[s.range.clone()].contains('\n')) {
            return None;
        }
        let mut lines = vec![here.clone()];
        while lines[0].start > 0 {
            let above = tab.line(lines[0].start - 1);
            if !is_row(&above) {
                break;
            }
            lines.insert(0, above);
        }
        while lines[lines.len() - 1].end < tab.text.len() {
            let below = tab.line(lines[lines.len() - 1].end + 1);
            if !is_row(&below) {
                break;
            }
            lines.push(below);
        }
        let divider = lines.get(1).filter(|l| divides(&tab.text[(*l).clone()])).cloned();
        // A line that begins with “|” is only the start of a table once there is more of it.
        let head = cells(&tab.text[lines[0].clone()], 0).0.len();
        if divider.is_none() && (lines.len() > 1 || head < 2) {
            return None;
        }
        let range = lines[0].start..lines[lines.len() - 1].end;
        let align = divider.as_ref().map_or(Vec::new(), |d| cells(&tab.text[d.clone()], 0).0.iter().map(|c| (c.starts_with(':'), c.len() > 1 && c.ends_with(':'))).collect());
        let at = lines.iter().position(|l| *l == here)?;
        let column = cells(&tab.text[here.clone()], tab.cursor - here.start).1;
        if divider.is_some() {
            lines.remove(1);
        }
        let rows = lines.iter().map(|l| cells(&tab.text[l.clone()], 0).0).collect();
        Some(Table { range, rows, align, row: at.saturating_sub(usize::from(at > 0 && divider.is_some())), column })
    }

    fn columns(&self) -> usize {
        self.rows.iter().map(Vec::len).max().unwrap_or(0).max(1)
    }

    /// Writes the table with its columns in line, and selects what is in the cell with the cursor.
    fn write(mut self, tab: &mut Tab) {
        let columns = self.columns();
        self.align.resize(columns, (false, false));
        self.rows.iter_mut().for_each(|r| r.resize(columns, String::new()));
        let wide: Vec<usize> = (0..columns).map(|c| self.rows.iter().map(|r| r[c].chars().count()).max().unwrap_or(0).max(3)).collect();
        let mut text = String::new();
        let mut select = 0..0;
        for (i, row) in self.rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                let room = wide[c] - cell.chars().count();
                let before = match self.align[c] {
                    (true, true) => room / 2,
                    (false, true) => room,
                    _ => 0,
                };
                text.push_str("| ");
                text.extend(std::iter::repeat_n(' ', before));
                if (i, c) == (self.row, self.column) {
                    select = text.len()..text.len() + cell.len();
                }
                text.push_str(cell);
                text.extend(std::iter::repeat_n(' ', room - before + 1));
            }
            text.push_str("|\n");
            if i == 0 {
                for (n, (left, right)) in wide.iter().zip(&self.align) {
                    let sign = |on: bool| if on { ':' } else { '-' };
                    text.push_str(&format!("| {}{}{} ", sign(*left), "-".repeat(n - 2), sign(*right)));
                }
                text.push_str("|\n");
            }
        }
        text.pop();
        let select = self.range.start + select.start..self.range.start + select.end;
        tab.replace(self.range, &text, select);
    }

    pub fn go(mut self, tab: &mut Tab, to: Move) {
        let columns = self.columns();
        match to {
            Move::Next if self.column + 1 < columns => self.column += 1,
            Move::Next => (self.row, self.column) = (self.row + 1, 0),
            Move::Previous if self.column > 0 => self.column -= 1,
            Move::Previous if self.row > 0 => (self.row, self.column) = (self.row - 1, columns - 1),
            Move::Previous => {}
            Move::Down if self.row + 1 == self.rows.len() && self.row > 0 && self.rows[self.row].iter().all(String::is_empty) => {
                // Enter in an empty last row ends the table, as in lists.
                self.rows.pop();
                self.row -= 1;
                let start = self.range.start;
                self.write(tab);
                let end = tab.text[start..].match_indices('\n').map(|(i, _)| start + i).find(|i| !tab.text[i + 1..].trim_start_matches([' ', '\t']).starts_with('|')).unwrap_or(tab.text.len());
                return tab.replace(end..end, "\n\n", end + 2..end + 2);
            }
            Move::Down => self.row += 1,
        }
        if self.row == self.rows.len() {
            self.rows.push(Vec::new());
        }
        self.write(tab);
    }

    pub fn add_column(mut self, tab: &mut Tab) {
        let columns = self.columns();
        self.align.resize(columns, (false, false));
        self.column = (self.column + 1).min(columns);
        self.align.insert(self.column, (false, false));
        for row in &mut self.rows {
            row.resize(columns, String::new());
            row.insert(self.column, String::new());
        }
        self.write(tab);
    }

    pub fn remove_column(mut self, tab: &mut Tab) {
        if self.columns() == 1 {
            return;
        }
        for row in self.rows.iter_mut().filter(|r| self.column < r.len()) {
            row.remove(self.column);
        }
        if self.column < self.align.len() {
            self.align.remove(self.column);
        }
        self.column = self.column.min(self.columns() - 1);
        self.write(tab);
    }

    pub fn remove_row(mut self, tab: &mut Tab) {
        // Without its head it would be no table.
        if self.row > 0 {
            self.rows.remove(self.row);
            self.row = self.row.min(self.rows.len() - 1);
            self.write(tab);
        }
    }

    /// Sorts by the column with the cursor, and the other way round if it is sorted already.
    pub fn sort(mut self, tab: &mut Tab) {
        let column = self.column;
        let key = |r: &Vec<String>| {
            let cell = r.get(column).map_or("", String::as_str).to_lowercase();
            let number = cell.trim_matches(|c: char| !c.is_ascii_digit() && c != '-').parse::<f64>().ok();
            (cell.is_empty(), number.is_none(), number, cell)
        };
        let order = |a: &Vec<String>, b: &Vec<String>| key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal);
        let rest = &mut self.rows[1..];
        if rest.is_sorted_by(|a, b| order(a, b).is_le()) { rest.reverse() } else { rest.sort_by(order) }
        self.write(tab);
    }
}

/// Puts a new table at the cursor.
pub fn insert(tab: &mut Tab) {
    let line = tab.line(tab.cursor);
    let empty = tab.text[line.clone()].trim().is_empty();
    let before = if empty { "" } else { "\n\n" };
    let at = if empty { line } else { line.end..line.end };
    let start = at.start + before.len() + 2;
    tab.replace(at, &format!("{before}|     |     |\n| --- | --- |\n|     |     |\n"), start..start);
}

#[cfg(test)]
mod tests {
    use super::place;

    #[test]
    fn a_click_finds_its_cell() {
        let text = "| Bed | Plant |\n|---|---|\n| 1 | Tomato |\n| 2 | Bäan |\n";
        let before = |x: f32, y: f32| &text[..place(text, x, y)];
        assert!(before(0.2, 0.1).ends_with("| Bed") && before(0.9, 0.1).ends_with("Plant"));
        assert!(before(0.2, 0.5).ends_with("| 1") && before(0.9, 0.5).ends_with("Tomato"));
        assert!(before(0.9, 1.0).ends_with("Bäan"));
        // Whatever else is there gives a line.
        assert_eq!(place("```\na\n```", 0.5, 0.5), 5);
        for odd in ["", "|", "|\n|-|", "||\n|-|-|\n||", "a|b\n-|-\nc"] {
            for y in [0.0, 0.5, 1.0] {
                assert!(odd.is_char_boundary(place(odd, 0.7, y)), "{odd}");
            }
        }
    }
}
