//! What keys and pasting do in Markdown, where that is more than to put in a letter.

use crate::history::difference;
use crate::workspace::{Tab, list_marker};
use std::collections::HashMap;
use std::ops::Range;

/// A text while several places in it change, and what is selected.
struct Change {
    text: String,
    select: Range<usize>,
}

impl Change {
    fn of(tab: &Tab) -> Change {
        Change { text: tab.text.clone(), select: tab.selection.clone() }
    }

    fn splice(&mut self, range: Range<usize>, with: &str) {
        let place = |at: usize| if at >= range.end { at - range.len() + with.len() } else { at.min(range.start) };
        self.select = place(self.select.start)..place(self.select.end);
        self.text.replace_range(range, with);
    }

    /// As one step.
    fn apply(self, tab: &mut Tab) {
        let (at, old, new) = difference(&tab.text, &self.text);
        tab.replace(at..at + old, &self.text[at..at + new], self.select);
    }
}

fn line(text: &str, at: usize) -> Range<usize> {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    start..text[at..].find('\n').map_or(text.len(), |i| at + i)
}

fn blank(c: char) -> bool {
    c == ' ' || c == '\t'
}

fn lead(line: &str) -> &str {
    &line[..line.len() - line.trim_start_matches(blank).len()]
}

fn has_box(text: &str) -> bool {
    text.starts_with('[') && text.get(2..4) == Some("] ")
}

/// Where what a line says starts, after its `>`, bullet and box, or the `#` of a heading.
pub fn content(line: &str) -> usize {
    let marker = list_marker(line);
    if !marker.is_empty() {
        return marker.end + if has_box(&line[marker.end..]) { 4 } else { 0 };
    }
    let quote = if line[..marker.start].contains('>') { marker.start } else { 0 };
    let level = line[quote..].bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&level) && line[quote + level..].starts_with(' ') { quote + level + 1 } else { quote }
}

fn in_code(tab: &Tab, at: usize) -> bool {
    tab.is_plain() || tab.spans.iter().any(|s| s.style.code && s.range.start < at && at <= s.range.end && tab.text[s.range.clone()].contains('\n'))
}

/// How far in a line is.
fn depth(line: &str) -> usize {
    lead(line).chars().map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

/// The digits of a numbered item, and what they say.
fn number(line: &str) -> Option<(Range<usize>, u64)> {
    let marker = list_marker(line);
    let digits = marker.start..marker.end.saturating_sub(2).max(marker.start);
    if line[..marker.start].contains('>') { None } else { Some((digits.clone(), line[digits].parse().ok()?)) }
}

/// How far a list is indented, and where its numbers are.
type List = (usize, Vec<(Range<usize>, u64)>);

/// The numbered items around a place: those that belong together, with the depth, the place of the
/// digits and the number of each.
fn numbered(text: &str, at: usize) -> Vec<List> {
    // An empty line can be between items, but two or other text end the list.
    let part = |text: &str| !text.trim().is_empty() && (depth(text) > 0 || !list_marker(text).is_empty());
    let (mut start, mut end) = { let l = line(text, at); (l.start, l.end) };
    while start > 0 {
        let above = line(text, start - 1);
        let next = if text[above.clone()].trim().is_empty() && above.start > 0 { line(text, above.start - 1) } else { above };
        if !part(&text[next.clone()]) {
            break;
        }
        start = next.start;
    }
    while end < text.len() {
        let below = line(text, end + 1);
        let next = if text[below.clone()].trim().is_empty() && below.end < text.len() { line(text, below.end + 1) } else { below };
        if !part(&text[next.clone()]) {
            break;
        }
        end = next.end;
    }
    let mut all: Vec<List> = Vec::new();
    // For every depth, which of them goes on, or `None` for bullets.
    let mut open: Vec<(usize, Option<usize>)> = Vec::new();
    let mut from = start;
    for text in text[start..end].split_inclusive('\n') {
        let here = from;
        from += text.len();
        let text = text.trim_end_matches('\n');
        if text.trim().is_empty() || list_marker(text).is_empty() {
            continue;
        }
        let deep = depth(text);
        while open.last().is_some_and(|o| o.0 > deep) {
            open.pop();
        }
        let same = open.pop_if(|o| o.0 == deep).and_then(|o| o.1);
        let group = number(text).map(|(digits, n)| {
            let i = same.unwrap_or_else(|| {
                all.push((deep, Vec::new()));
                all.len() - 1
            });
            all[i].1.push((here + digits.start..here + digits.end, n));
            i
        });
        open.push((deep, group));
    }
    all
}

/// The first numbers at each depth of a list that counts up. There is nothing to keep right in others,
/// such as those that say `1.` everywhere.
fn counts(text: &str, at: usize) -> Option<HashMap<usize, u64>> {
    let all = numbered(text, at);
    let up = |items: &[(Range<usize>, u64)]| items.windows(2).all(|w| w[0].1.checked_add(1) == Some(w[1].1));
    (!all.is_empty() && all.iter().all(|a| up(&a.1))).then(|| all.iter().rev().map(|a| (a.0, a.1[0].1)).collect())
}

/// Counts the items around a place anew, after some came, went or moved.
fn recount(change: &mut Change, at: usize, was: &Option<HashMap<usize, u64>>) {
    let Some(was) = was else { return };
    let mut new = Vec::new();
    for (deep, items) in numbered(&change.text, at.min(change.text.len())) {
        let least = items.iter().map(|i| i.1).min().unwrap_or(1);
        let first = match was.get(&deep) {
            Some(first) => *first,
            // Items that just went in start a list of their own.
            None => least.min(1),
        };
        new.extend(items.into_iter().enumerate().map(|(i, (digits, n))| (digits, n, first + i as u64)));
    }
    new.sort_by_key(|n| std::cmp::Reverse(n.0.start));
    for (digits, old, n) in new {
        if old != n {
            change.splice(digits, &n.to_string());
        }
    }
}

/// Enter in a list, a quote or an indented line goes on with it. Returns whether there was one.
pub fn enter(tab: &mut Tab, shift: bool, unit: &str) -> bool {
    let mut change = Change::of(tab);
    if !change.select.is_empty() {
        change.splice(change.select.clone(), "");
    }
    let at = change.select.end;
    let here = line(&change.text, at);
    let text = change.text[here.clone()].to_owned();
    let (marker, start) = (list_marker(&text), content(&text));
    let quote = text[..marker.start].contains('>');
    let column = at - here.start;
    if in_code(tab, tab.cursor) || marker.is_empty() && !quote {
        let lead = lead(&text);
        if lead.is_empty() || column < lead.len() || text.trim().is_empty() {
            return false;
        }
        change.splice(at..at, &format!("\n{lead}"));
        change.apply(tab);
        return true;
    }
    if column < start {
        return false;
    }
    if text[start..].trim().is_empty() {
        // Enter in an empty item goes out of the list, one level at a time.
        if !quote && marker.start > 0 {
            return indent(tab, unit, true);
        }
        let keep = if quote && !marker.is_empty() { marker.start } else { 0 };
        change.splice(here.start + keep..here.end, "");
        (change.select.start, change.select.end) = (here.start + keep, here.start + keep);
        let was = counts(&tab.text, tab.cursor);
        if here.end < change.text.len() {
            recount(&mut change, here.start, &was);
        }
        change.apply(tab);
        return true;
    }
    let new = if marker.is_empty() {
        format!("\n{}", &text[..marker.start])
    } else if shift {
        // A line under the item.
        format!("\n{}{}", &text[..marker.start], " ".repeat(marker.len()))
    } else {
        let bullet = &text[marker.clone()];
        let next = match number(&text) {
            Some((digits, n)) => {
                let same = numbered(&change.text, at).iter().any(|a| a.1.len() > 1 && a.1.iter().all(|i| i.1 == n));
                format!("{}{}", if same { n } else { n + 1 }, &text[digits.end..marker.end])
            }
            None => bullet.to_owned(),
        };
        format!("\n{}{next}{}", &text[..marker.start], if has_box(&text[marker.end..]) { "[ ] " } else { "" })
    };
    let was = counts(&change.text, at);
    let spaces = change.text[at..here.end].len() - change.text[at..here.end].trim_start_matches(' ').len();
    change.splice(at..at + spaces, &new);
    change.select = at + new.len()..at + new.len();
    if !shift && !marker.is_empty() {
        recount(&mut change, at + 1, &was);
    }
    change.apply(tab);
    true
}

/// Backspace right after a bullet, a box, `>` or `#` takes all of it away, or the item one level out.
pub fn backspace(tab: &mut Tab, unit: &str) -> bool {
    let here = tab.line(tab.cursor);
    let text = &tab.text[here.clone()];
    if tab.selection.is_empty() && in_code(tab, tab.cursor) {
        // One level, where there is nothing else before the cursor.
        let lead = &text[..tab.cursor - here.start];
        let less = lead.len().checked_sub(1).map_or(0, |n| n % 4 + 1).min(lead.len());
        let level = less > 1 && lead.bytes().all(|b| b == b' ');
        if level {
            let at = tab.cursor - less;
            tab.replace(at..tab.cursor, "", at..at);
        }
        return level;
    }
    let start = content(text);
    if !tab.selection.is_empty() || start == 0 || tab.cursor != here.start + start || in_code(tab, tab.cursor) {
        return false;
    }
    let marker = list_marker(text);
    let quote = text[..marker.start].contains('>');
    if !marker.is_empty() && !quote && marker.start > 0 {
        return indent(tab, unit, true);
    }
    let from = if quote && start > marker.start { marker.start } else { 0 };
    let was = counts(&tab.text, tab.cursor);
    let mut change = Change::of(tab);
    change.splice(here.start + from..here.start + start, "");
    // The items after it go on counting only if they still belong to the same list.
    recount(&mut change, here.start, &was);
    change.apply(tab);
    true
}

/// Moves the selected lines, or an item with what belongs to it, one level in or out.
pub fn indent(tab: &mut Tab, unit: &str, out: bool) -> bool {
    let many = !tab.selection.is_empty();
    let first = tab.line(tab.selection.start);
    let mut end = tab.line(tab.selection.end).end;
    if many && end > first.end && tab.line(tab.selection.end).start == tab.selection.end {
        end = tab.selection.end - 1;
    }
    let list = !list_marker(&tab.text[first.clone()]).is_empty();
    if !many && (!list && !out || in_code(tab, tab.cursor)) {
        return false;
    }
    if list && let Some((item, _)) = tab.item(tab.line(end).start) {
        end = end.max(item.end);
    }
    let was = counts(&tab.text, first.start);
    let mut change = Change::of(tab);
    let mut starts: Vec<usize> = tab.text[first.start..end].match_indices('\n').map(|(i, _)| first.start + i + 1).collect();
    starts.insert(0, first.start);
    let several = starts.len() > 1;
    for at in starts.into_iter().rev() {
        let text = &change.text[line(&change.text, at)];
        if out {
            let less = if text.starts_with('\t') { 1 } else { text.bytes().take(if unit == "\t" { 4 } else { unit.len() }).take_while(|b| *b == b' ').count() };
            change.splice(at..at + less, "");
        } else if !several || !text.trim().is_empty() {
            change.splice(at..at, unit);
        }
    }
    if list {
        recount(&mut change, first.start, &was);
    }
    if change.text != tab.text {
        change.apply(tab);
    }
    true
}

/// Makes the selected lines items of a list, or plain text if they are some already.
pub fn list(tab: &mut Tab, numbers: bool) {
    let (start, end) = (tab.line(tab.selection.start).start, tab.line(tab.selection.end).end);
    let many = tab.text[start..end].contains('\n');
    let mut lines = Vec::new();
    let mut at = start;
    while at <= end {
        let here = tab.line(at);
        at = here.end + 1;
        if !many || !tab.text[here.clone()].trim().is_empty() {
            lines.push(here);
        }
    }
    let is_one = |l: &Range<usize>| {
        let text = &tab.text[l.clone()];
        let marker = list_marker(text);
        !marker.is_empty() && !has_box(&text[marker.end..]) && number(text).is_some() == numbers
    };
    let off = lines.iter().all(is_one);
    let mut change = Change::of(tab);
    for (i, here) in lines.iter().enumerate().rev() {
        let text = &tab.text[here.clone()];
        let from = list_marker(text).start;
        let new = if off { String::new() } else if numbers { format!("{}. ", i + 1) } else { "- ".into() };
        change.splice(here.start + from..here.start + content(text).max(from), &new);
    }
    change.apply(tab);
}

/// Takes the selected lines away, and counts the items after them anew.
pub fn delete_lines(tab: &mut Tab) {
    let lines = tab.line(tab.selection.start).start..tab.line(tab.selection.end).end;
    let was = counts(&tab.text, lines.start);
    // Together with one of the line breaks around it.
    let whole = if lines.end < tab.text.len() { lines.start..lines.end + 1 } else { lines.start.saturating_sub(1)..lines.end };
    let at = whole.start;
    let mut change = Change::of(tab);
    change.splice(whole, "");
    change.select = at..at;
    let next = at.min(change.text.len());
    if number(&change.text[line(&change.text, next)]).is_some() {
        recount(&mut change, next, &was);
    }
    change.apply(tab);
}

/// Swaps two items or lines, which count on where they are then.
pub fn swap(tab: &mut Tab, lines: Range<usize>, other: Range<usize>, up: bool) {
    let was = counts(&tab.text, lines.start);
    let whole = lines.start.min(other.start)..lines.end.max(other.end);
    let (moved, passed) = (&tab.text[lines.clone()], &tab.text[other.clone()]);
    let new = if up { format!("{moved}\n{passed}") } else { format!("{passed}\n{moved}") };
    let by = if up { -(other.len() as isize + 1) } else { other.len() as isize + 1 };
    let place = |at: usize| at.saturating_add_signed(by);
    let select = place(tab.selection.start)..place(tab.selection.end);
    let at = whole.start;
    let mut change = Change::of(tab);
    change.text.replace_range(whole, &new);
    change.select = select;
    recount(&mut change, at, &was);
    change.apply(tab);
}

/// Puts brackets, quotes or marks around what is selected, rather than in its place.
pub fn surround(tab: &mut Tab, typed: &str) -> bool {
    let selected = &tab.text[tab.selection.clone()];
    let end = match typed {
        "(" => ")",
        "[" => "]",
        "{" => "}",
        "\"" | "'" | "*" | "_" | "`" | "=" | "~" | "$" => typed,
        _ => return false,
    };
    if selected.trim().is_empty() || selected.contains('\n') {
        return false;
    }
    let at = tab.selection.clone();
    let new = format!("{typed}{selected}{end}");
    tab.replace(at.clone(), &new, at.start + 1..at.end + 1);
    true
}

/// Goes over the end of a link that is there already, instead of writing another one.
pub fn pass(tab: &mut Tab, typed: &str) -> bool {
    let at = tab.cursor;
    if typed != "]" || !tab.selection.is_empty() || !tab.text[at..].starts_with(']') || in_code(tab, at) {
        return false;
    }
    let before = &tab.text[tab.line(at).start..at];
    if before.rfind("[[").is_none_or(|i| before[i..].contains("]]")) {
        return false;
    }
    step_to(tab, at + 1);
    true
}

/// The end of a block of code is as far in as its start, not as the code.
pub fn fence(tab: &mut Tab, typed: &str) -> bool {
    let here = tab.line(tab.cursor);
    let text = &tab.text[here.clone()];
    let lead = lead(text);
    if typed != "`" || &text[lead.len()..] != "``" || tab.cursor != here.end || lead.is_empty() || !in_code(tab, tab.cursor) {
        return false;
    }
    let mut above = tab.text[..here.start].lines().rev();
    let Some(open) = above.find(|l| l.trim_start_matches(blank).starts_with("```")) else { return false };
    let new = format!("{}```", &open[..lead_len(open)]);
    let at = here.start + new.len();
    tab.replace(here, &new, at..at);
    true
}

/// Enter at the end of what a link says leaves the link.
pub fn leave_link(tab: &mut Tab) -> bool {
    let at = tab.cursor;
    let before = &tab.text[tab.line(at).start..at];
    let inside = before.rfind("[[").is_some_and(|i| before.len() > i + 2 && !before[i..].contains("]]"));
    let leaves = tab.selection.is_empty() && inside && tab.text[at..].starts_with("]]") && !in_code(tab, at);
    if leaves {
        step_to(tab, at + 2);
    }
    leaves
}

fn step_to(tab: &mut Tab, at: usize) {
    (tab.cursor, tab.selection, tab.select) = (at, at..at, Some(at..at));
}

fn is_address(text: &str) -> bool {
    let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty() && !text.contains(char::is_whitespace))
}

/// Pastes what does not simply go to the cursor. `copied` is what was copied as a whole line.
pub fn paste(tab: &mut Tab, pasted: &str, copied: Option<&str>) -> bool {
    let (at, selected) = (tab.selection.clone(), &tab.text[tab.selection.clone()]);
    let here = tab.line(at.start);
    if at.is_empty() && copied == Some(pasted) && pasted.ends_with('\n') {
        // A whole line goes above this one, and the cursor stays where it is in that.
        let to = at.start + pasted.len();
        tab.replace(here.start..here.start, pasted, to..to);
        return true;
    }
    if in_code(tab, at.start) {
        return false;
    }
    let url = pasted.trim();
    if is_address(url) && !selected.trim().is_empty() && !selected.contains('\n') && !is_address(selected.trim()) && !tab.text[..at.start].ends_with("](") {
        let url = if url.contains(['(', ')']) { format!("<{url}>") } else { url.to_owned() };
        let new = format!("[{selected}]({url})");
        let end = at.start + new.len();
        tab.replace(at, &new, end..end);
        return true;
    }
    // Items go in place of an empty one, and as far in.
    let text = &tab.text[here.clone()];
    let (marker, start) = (list_marker(text), content(text));
    let first = pasted.trim_start_matches(blank);
    if at.is_empty() && !marker.is_empty() && text[start..].trim().is_empty() && at.start >= here.start + start && !list_marker(first.lines().next().unwrap_or("")).is_empty() {
        let skip = pasted.len() - first.len();
        let lead = &text[..marker.start];
        let mut new = String::new();
        for (i, l) in pasted.trim_end_matches('\n').split('\n').enumerate() {
            let l = if lead_len(l) >= skip { &l[skip..] } else { l.trim_start_matches(blank) };
            new += if i > 0 { "\n" } else { "" };
            new += if l.is_empty() { "" } else { lead };
            new += l;
        }
        let end = here.start + new.len();
        tab.replace(here, &new, end..end);
        return true;
    }
    false
}

fn lead_len(line: &str) -> usize {
    lead(line).len()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tab from a text with `|` at the cursor, or around what is selected.
    fn tab(text: &str) -> Tab {
        let places: Vec<usize> = text.match_indices('|').map(|p| p.0).enumerate().map(|(i, p)| p - i).collect();
        let mut tab = Tab::with(&text.replace('|', ""));
        tab.selection = places[0]..places[places.len() - 1];
        tab.cursor = tab.selection.end;
        tab
    }

    fn says(tab: &Tab) -> String {
        let mut text = tab.text.clone();
        text.insert(tab.selection.end, '|');
        if !tab.selection.is_empty() {
            text.insert(tab.selection.start, '|');
        }
        text
    }

    #[track_caller]
    fn check(from: &str, to: &str, act: impl FnOnce(&mut Tab) -> bool) {
        let mut t = tab(from);
        assert!(act(&mut t), "nothing happened in {from:?}");
        assert_eq!(says(&t), to, "from {from:?}");
    }

    const TAB: &str = "\t";

    #[test]
    fn enter_goes_on_with_what_is_there() {
        let go = |t: &mut Tab| enter(t, false, TAB);
        check("- a|", "- a\n- |", go);
        check("- a|b c|d", "- a\n- |d", go);
        check("- one| two", "- one\n- |two", go);
        check("\t* [x] a|", "\t* [x] a\n\t* [ ] |", go);
        check("> said|", "> said\n> |", go);
        check("> - a|", "> - a\n> - |", go);
        check("> said\n> |", "> said\n|", go);
        check("    deep|", "    deep\n    |", go);
        check("```\n  - a|\n```", "```\n  - a\n  |\n```", go);
        // An empty item leads out.
        check("- a\n\t- |", "- a\n- |", go);
        check("- a\n- |", "- a\n|", go);
        check("- a\n- [ ] |\nb", "- a\n|\nb", go);
        for plain in ["text|", "|- a", "# a|", "", "  |"] {
            let plain = if plain.contains('|') { plain.to_owned() } else { "|".into() };
            assert!(!enter(&mut tab(&plain), false, TAB), "{plain}");
        }
        let under = |t: &mut Tab| enter(t, true, TAB);
        check("- [ ] a|", "- [ ] a\n  |", under);
        check("\t12. a|", "\t12. a\n\t    |", under);
    }

    #[test]
    fn numbers_go_on_counting() {
        let go = |t: &mut Tab| enter(t, false, TAB);
        check("1. a|\n2. b\n3. c", "1. a\n2. |\n3. b\n4. c", go);
        check("9. a|\n10. b", "9. a\n10. |\n11. b", go);
        check("1. a|\n\n2. b", "1. a\n2. |\n\n3. b", go);
        check("1. a\n\t1. x|\n\t2. y\n2. b", "1. a\n\t1. x\n\t2. |\n\t3. y\n2. b", go);
        // The same number everywhere is a way to write lists, and others are left alone.
        check("1. a|\n1. b", "1. a\n1. |\n1. b", go);
        check("3. a|\n7. b", "3. a\n4. |\n7. b", go);
        let deeper = |t: &mut Tab| indent(t, TAB, false);
        check("1. a\n2. b|\n3. c", "1. a\n\t1. b|\n2. c", deeper);
        check("1. a\n\t1. x\n2. b|\n3. c", "1. a\n\t1. x\n\t2. b|\n2. c", deeper);
        check("1. a\n\t1. b|\n2. c", "1. a\n2. b|\n3. c", |t| indent(t, TAB, true));
        check("5. a\n6. b|\n7. c", "5. a\n|6. c", |t| { delete_lines(t); true });
        check("1. a|\n2. b\n3. c", "|1. b\n2. c", |t| { delete_lines(t); true });
        check("1. a\n2. b|\n3. c", "1. b|\n2. a\n3. c", |t| { t.move_lines(true); true });
        check("1. a|\n2. b", "1. b\n2. a|", |t| { t.move_lines(false); true });
        check("1. a\n2. |b\n3. c", "1. a\n|b\n2. c", |t| backspace(t, TAB));
    }

    #[test]
    fn backspace_takes_a_bullet_at_once() {
        let go = |t: &mut Tab| backspace(t, TAB);
        check("- [ ] |", "|", go);
        check("- |beta", "|beta", go);
        check("\t- |beta", "- |beta", go);
        check("## |Head", "|Head", go);
        check("> |said", "|said", go);
        check("> - |said", "> |said", go);
        for plain in ["- b|", "-| b", "a|", "|", "|- |", "```\n# |\n```"] {
            assert!(!backspace(&mut tab(plain), TAB), "{plain}");
        }
    }

    #[test]
    fn tab_moves_what_is_selected() {
        let (deeper, out) = (|t: &mut Tab| indent(t, TAB, false), |t: &mut Tab| indent(t, TAB, true));
        check("- a\n- |b\n- c|\n- d", "- a\n\t- |b\n\t- c|\n- d", deeper);
        check("\t- |b\n\t- c|", "- |b\n- c|", out);
        check("one |two\n\nthree|", "\tone |two\n\n\tthree|", deeper);
        // A line that is only reached at its start is not part of it.
        check("|- a\n|- b", "\t|- a\n|- b", deeper);
        check("- |a|", "\t- |a|", deeper);
        check("|- a", "\t|- a", deeper);
        // What is below an item comes along.
        check("- a|\n\t- b\n- c", "\t- a|\n\t\t- b\n- c", deeper);
        check("    - a|", "  - a|", |t| indent(t, "  ", true));
        check("- a|", "- a|", out);
        assert!(!indent(&mut tab("text|"), TAB, false));
    }

    #[test]
    fn lines_become_a_list() {
        let (dots, numbers) = (|t: &mut Tab| { list(t, false); true }, |t: &mut Tab| { list(t, true); true });
        check("|", "- |", dots);
        check("a|", "- a|", dots);
        check("- a|", "a|", dots);
        check("- [ ] a|", "- a|", dots);
        check("# a|", "1. a|", numbers);
        check("|one\n\n\ttwo|\nb", "- |one\n\n\t- two|\nb", dots);
        check("|one\n- two|", "1. |one\n2. two|", numbers);
    }

    #[test]
    fn marks_go_around_what_is_selected() {
        check("a |word| b", "a [|word|] b", |t| surround(t, "["));
        check("a [|word|] b", "a [[|word|]] b", |t| surround(t, "["));
        check("|word|", "\"|word|\"", |t| surround(t, "\""));
        assert!(!surround(&mut tab("|a\nb|"), "*") && !surround(&mut tab("a|"), "*") && !surround(&mut tab("|a|"), "x"));
        check("[[Home|]]", "[[Home]|]", |t| pass(t, "]"));
        check("[[Home]|]", "[[Home]]|", |t| pass(t, "]"));
        assert!(!pass(&mut tab("a[1|]"), "]"));
        check("[[Home|]] x", "[[Home]]| x", leave_link);
        assert!(!leave_link(&mut tab("[[|]]")) && !leave_link(&mut tab("[[Ho|me]]")));
    }

    #[test]
    fn pasting_fits_in() {
        let put = |what: &'static str| move |t: &mut Tab| paste(t, what, None);
        check("see |this| now", "see [this](https://a.b/c)| now", put("https://a.b/c\n"));
        check("|this|", "[this](<https://a.b/(c)>)|", put("https://a.b/(c)"));
        check("\t- [ ] |", "\t- one\n\t\t- two|", put("  - one\n  \t- two\n"));
        check("a b|c\nd", "line\na b|c\nd", |t| paste(t, "line\n", Some("line\n")));
        for (text, what) in [("|https://a.b|", "https://c.d"), ("[x](|y|)", "https://c.d"), ("a|", "https://c.d"), ("- |", "text"), ("- a|", "- b")] {
            assert!(!paste(&mut tab(text), what, None), "{text}");
        }
    }

    #[test]
    fn code_keeps_its_shape() {
        check("```\n    a\n    ``|", "```\n    a\n```|", |t| fence(t, "`"));
        check("```\n      |\n```", "```\n    |\n```", |t| backspace(t, TAB));
        check("```\n    |b\n```", "```\n|b\n```", |t| backspace(t, TAB));
        assert!(!fence(&mut tab("  ``|"), "`") && !backspace(&mut tab("```\n\t|\n```"), TAB));
    }

    #[test]
    fn lines_say_where_their_text_starts() {
        for (line, at) in [("a", 0), ("- a", 2), ("  - [x] a", 8), ("12) a", 4), ("> a", 2), ("> - a", 4), ("### a", 4), ("#tag", 0), ("> # a", 4), ("   a", 0), ("-a", 0)] {
            assert_eq!(content(line), at, "{line}");
        }
    }
}
