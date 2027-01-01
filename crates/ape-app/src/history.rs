//! What was changed in a note, so that it can be undone step by step.

use std::ops::Range;
use std::time::{Duration, Instant};

/// Typing goes on in the same step until there was a pause this long.
const PAUSE: Duration = Duration::from_millis(700);
/// Without a pause, a step ends with the word that makes it this long.
const LONG: usize = 30;
const STEPS: usize = 500;

/// A change of one place.
#[derive(Debug)]
struct Step {
    at: usize,
    old: String,
    new: String,
    /// What was selected before it.
    before: Range<usize>,
}

#[derive(Default)]
pub struct History {
    /// The text after the last step.
    text: Option<String>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// When something was typed last, if more of it belongs to the same step.
    open: Option<Instant>,
    /// Several changes are on their way that are one step.
    held: bool,
}

/// The part that differs: where it starts, and its length before and after.
pub fn difference(old: &str, new: &str) -> (usize, usize, usize) {
    let mut start = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = old[start..].bytes().rev().zip(new[start..].bytes().rev()).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(old.len() - end) || !new.is_char_boundary(new.len() - end) {
        end -= 1;
    }
    (start, old.len() - end - start, new.len() - end - start)
}

impl History {
    pub fn hold(&mut self, held: bool) {
        self.held = held;
    }

    /// Takes in how the text is now. `before` is what was selected until then, and `typed` whether
    /// it came from typing, which makes one step of many changes.
    pub fn saw(&mut self, text: &str, before: Range<usize>, typed: bool) {
        let Some(last) = &mut self.text else { return self.text = Some(text.to_owned()) };
        if self.held || last == text {
            return;
        }
        let (at, old, new) = difference(last, text);
        let step = Step { at, old: last[at..at + old].to_owned(), new: text[at..at + new].to_owned(), before };
        last.replace_range(at..at + old, &step.new);
        self.redo.clear();
        let now = Instant::now();
        let more = typed && self.open.replace(now).is_some_and(|t| now - t < PAUSE);
        if !typed {
            self.open = None;
        }
        if more && let Some(last) = self.undo.last_mut() {
            let end = last.at + last.new.len();
            if step.old.is_empty() && last.at < end && step.at == end {
                let word = !step.new.starts_with(char::is_whitespace) && last.new.ends_with(char::is_whitespace);
                if !(word && last.new.len() >= LONG || last.new.ends_with('\n')) {
                    last.new += &step.new;
                    return;
                }
            } else if step.new.is_empty() && last.new.is_empty() && step.at + step.old.len() == last.at {
                (last.at, last.old) = (step.at, step.old + &last.old);
                return;
            } else if step.new.is_empty() && last.new.is_empty() && step.at == last.at {
                last.old += &step.old;
                return;
            }
        }
        self.undo.push(step);
        if self.undo.len() > STEPS {
            self.undo.remove(0);
        }
    }

    /// Takes back the last step, or does it again. Returns the text then, and what to select.
    pub fn step(&mut self, redo: bool) -> Option<(String, Range<usize>)> {
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let step = from.pop()?;
        let text = self.text.as_mut()?;
        let (gone, back) = if redo { (&step.old, &step.new) } else { (&step.new, &step.old) };
        text.replace_range(step.at..step.at + gone.len(), back);
        let select = if redo { step.at + step.new.len()..step.at + step.new.len() } else { step.before.clone() };
        to.push(step);
        self.open = None;
        let fits = |at: usize| text.floor_char_boundary(at);
        Some((text.clone(), fits(select.start)..fits(select.end)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Types letter by letter at the end.
    fn typed(h: &mut History, text: &mut String, what: &str) {
        for c in what.chars() {
            let at = text.len();
            text.push(c);
            h.saw(text, at..at, true);
        }
    }

    #[test]
    fn a_step_is_a_few_words() {
        let (mut h, mut text) = (History::default(), String::new());
        h.saw("", 0..0, false);
        typed(&mut h, &mut text, "One sentence that is written. Another one right after it, ä.");
        let mut steps = Vec::new();
        while let Some((t, at)) = h.step(false) {
            assert_eq!(at, t.len()..t.len());
            steps.push(t);
        }
        assert_eq!(steps, ["One sentence that is written. ", ""]);
        assert_eq!(h.step(true).unwrap().0, "One sentence that is written. ");
        assert_eq!(h.step(true).unwrap(), (text.clone(), text.len()..text.len()));
        assert!(h.step(true).is_none());
    }

    #[test]
    fn nothing_typed_is_lost_when_all_is_deleted() {
        let (mut h, mut text) = (History::default(), String::new());
        h.saw("", 0..0, false);
        typed(&mut h, &mut text, "last words");
        h.saw("", 0..10, true);
        assert_eq!(h.step(false).unwrap(), ("last words".into(), 0..10));
        // Deleting letter by letter is one step, and what is typed after it another.
        text = "last words".into();
        for _ in 0..3 {
            let at = text.len();
            text.pop();
            h.saw(&text, at..at, true);
        }
        typed(&mut h, &mut text, "x");
        assert_eq!(h.step(false).unwrap().0, "last wo");
        assert_eq!(h.step(false).unwrap(), ("last words".into(), 10..10));
    }

    #[test]
    fn commands_are_steps_of_their_own() {
        let mut h = History::default();
        h.saw("a\nb", 0..0, false);
        h.saw("a!\nb", 1..1, true);
        h.saw("- a!\nb", 2..2, false);
        h.saw("- a!?\nb", 4..4, true);
        assert_eq!(h.step(false).unwrap().0, "- a!\nb");
        assert_eq!(h.step(false).unwrap().0, "a!\nb");
        // What comes instead leaves nothing to do again.
        h.saw("a!\nbc", 4..4, true);
        assert!(h.step(true).is_none());
    }

    #[test]
    fn differences_are_whole_letters() {
        for (a, b) in [("", "é"), ("é", "è"), ("aéa", "aèa"), ("aa", "aaa"), ("日本", "日木本"), ("x", "")] {
            let (at, old, new) = difference(a, b);
            assert_eq!(format!("{}{}{}", &a[..at], &b[at..at + new], &a[at + old..]), b);
        }
    }
}
