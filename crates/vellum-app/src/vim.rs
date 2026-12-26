//! Vim's keys for the editor. It reads keys and changes the text, and leaves everything else to
//! whoever calls it, as `Effect`s.
//!
//! In insert mode the text field of the toolkit does the writing, so that suggestions, lists and
//! input methods work as always; what was typed is found by comparing.

mod ex;
mod keys;
mod motion;
pub mod view;

pub use keys::{At, Key, Visual};
use crate::commands::Command;
use keys::{Act, Cmd, Insert, Motion, Op, Step, Target, parse};
use motion::{at_column, column, end, first_text, last, next, number, previous, start};
use regex::Regex;
use std::collections::HashMap;
use std::ops::Range;

/// How many changes of a note can be taken back.
const HISTORY: usize = 1000;
/// Keys that one key can lead to, through mappings and recordings that use each other.
const MOST: usize = 50_000;
/// How often these can lead to another one before they end.
const DEEPEST: usize = 60;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mode {
    #[default]
    Normal,
    Insert,
    /// What is typed takes the place of what is there.
    Replace,
    Visual(Visual),
}

/// Something that needs more than the text.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Run(Command),
    Copy(String),
    /// Asks for `Vim::pasted`.
    Paste,
    Scroll(At),
    ScrollBy(f32),
    /// Makes a place visible, while something is looked for.
    Show(usize),
    Say(String),
    /// Opens a note by its name.
    Open(String),
    /// `None` stands for the section with the cursor, `Some` for all of them. Opens or closes
    /// them, or does what they are not now.
    Fold { all: bool, open: Option<bool> },
}

/// What is known about the window around the text.
pub struct Page<'a> {
    pub path: &'a str,
    /// Folded away.
    pub hidden: &'a [Range<usize>],
    /// The first and last line on the screen.
    pub seen: Range<usize>,
    pub lines: usize,
    /// The place one row of the screen up or down.
    pub row: &'a dyn Fn(usize, bool) -> Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Letters,
    Lines,
    Block,
}

#[derive(Clone, Debug)]
struct Register {
    text: String,
    kind: Kind,
}

/// A piece of text that took the place of another one.
#[derive(Clone, Debug)]
struct Change {
    at: usize,
    old: String,
    new: String,
}

#[derive(Default)]
struct Note {
    /// The text when it was last looked at.
    text: String,
    undo: Vec<Change>,
    redo: Vec<Change>,
    marks: HashMap<char, usize>,
    visual: Option<(Visual, usize, usize)>,
}

/// Writing that is not finished yet.
struct Writing {
    before: String,
    at: usize,
    cmd: Cmd,
    count: usize,
    /// Other lines that get the same, by their number, and the column.
    block: Option<(Range<usize>, usize)>,
}

struct Mapping {
    modes: &'static str,
    from: Vec<Key>,
    to: Vec<Key>,
    /// Whether other mappings apply to what it leads to.
    again: bool,
}

struct Ask {
    kind: char,
    text: String,
    /// Which one of the earlier ones is shown.
    earlier: usize,
}

struct Search {
    regex: Regex,
    source: String,
    back: bool,
}

#[derive(Default)]
pub struct Vim {
    pub mode: Mode,
    pub at: usize,
    anchor: usize,
    /// The column to go back to after shorter lines.
    column: Option<usize>,
    /// Keys that are not a command yet, and those that could still be a mapping.
    pending: Vec<Key>,
    waiting: Vec<Key>,
    ask: Option<Ask>,
    asked: HashMap<char, Vec<String>>,
    registers: HashMap<char, Register>,
    /// A command that needs the clipboard first.
    paste: Option<Cmd>,
    search: Option<Search>,
    substitution: Option<(Regex, String)>,
    lit: bool,
    found: Option<(char, bool, bool)>,
    repeat: Option<(Cmd, Option<(usize, String)>)>,
    writing: Option<Writing>,
    replaced: Option<(Cmd, String)>,
    recording: Option<(char, Vec<Key>)>,
    recordings: HashMap<char, Vec<Key>>,
    played: Option<char>,
    mappings: Vec<Mapping>,
    names: HashMap<String, String>,
    leader: String,
    clipboard: bool,
    pub numbers: Option<bool>,
    notes: HashMap<String, Note>,
    path: String,
    steps: usize,
    depth: usize,
    /// Whether insert mode was used by hand, and not by a mapping or recording.
    typing: bool,
    effects: Vec<Effect>,
}

impl Vim {
    /// Whether keys go to `press` rather than to the text field.
    pub fn takes_keys(&self) -> bool {
        self.mode != Mode::Insert
    }

    /// Whether a key that is held with Ctrl means something here, no matter what it does elsewhere.
    pub fn wants(&self, key: char) -> bool {
        self.takes_keys() && ("dufbrvaxyeqz".contains(key) || self.mappings.iter().any(|m| m.from.first() == Some(&Key::Ctrl(key))))
    }

    pub fn is_asking(&self) -> bool {
        self.ask.is_some()
    }

    pub fn is_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// What is shown at the bottom: the mode, or what is being written there.
    pub fn status(&self) -> (String, bool) {
        if let Some(ask) = &self.ask {
            return (format!("{}{}", ask.kind, ask.text), true);
        }
        let mode = match self.mode {
            Mode::Normal => "NORMAL",
            Mode::Insert => "INSERT",
            Mode::Replace => "REPLACE",
            Mode::Visual(Visual::Letters) => "VISUAL",
            Mode::Visual(Visual::Lines) => "V-LINE",
            Mode::Visual(Visual::Block) => "V-BLOCK",
        };
        let recording = self.recording.as_ref().map_or(String::new(), |r| format!("  recording @{}", r.0));
        (format!("{mode}{recording}"), false)
    }

    /// The keys of a command that is not complete.
    pub fn typed(&self) -> String {
        self.pending.iter().chain(&self.waiting).map(|k| match k {
            Key::Char(c) => c.to_string(),
            Key::Ctrl(c) => format!("^{}", c.to_ascii_uppercase()),
            _ => String::new(),
        }).collect()
    }

    /// What to colour: the last search, or the one being written.
    pub fn lit(&self) -> Option<Regex> {
        if let Some(ask) = self.ask.as_ref().filter(|a| a.kind != ':' && !a.text.is_empty()) {
            return ex::pattern(&ask.text).ok();
        }
        self.search.as_ref().filter(|_| self.lit).map(|s| s.regex.clone())
    }

    fn note(&mut self) -> &mut Note {
        self.notes.entry(self.path.clone()).or_default()
    }

    /// Call before anything else in a frame. `selection` and `cursor` are where they are in the
    /// text field, which the mouse and other commands can have moved.
    pub fn look(&mut self, path: &str, text: &str, selection: &Range<usize>, cursor: usize) {
        if self.path != path {
            if !self.path.is_empty() {
                self.stop();
            }
            path.clone_into(&mut self.path);
            let note = self.note();
            if note.text.is_empty() {
                text.clone_into(&mut note.text);
            }
            self.at = cursor.min(text.len());
        }
        if self.mode == Mode::Insert {
            self.at = cursor.min(text.len());
            return;
        }
        let (range, primary) = self.selection(text);
        if range == *selection && primary == cursor {
            return;
        }
        self.pending.clear();
        self.column = None;
        if selection.is_empty() {
            if matches!(self.mode, Mode::Visual(_)) {
                self.mode = Mode::Normal;
            }
            self.at = cursor;
            self.rest(text);
        } else {
            self.mode = Mode::Visual(Visual::Letters);
            let inner = previous(text, selection.end).max(selection.start);
            (self.anchor, self.at) = if cursor == selection.start { (inner, selection.start) } else { (selection.start, inner) };
        }
    }

    /// Forgets everything that is not complete.
    fn stop(&mut self) {
        (self.mode, self.ask, self.writing, self.paste, self.replaced, self.column) = (Mode::Normal, None, None, None, None, None);
        self.pending.clear();
        self.waiting.clear();
    }

    /// What the text field should have selected, and which end of it has the cursor.
    pub fn selection(&self, text: &str) -> (Range<usize>, usize) {
        let limit = |at: usize| text.floor_char_boundary(at.min(text.len()));
        let (a, b) = (limit(self.anchor.min(self.at)), limit(self.anchor.max(self.at)));
        match self.mode {
            Mode::Visual(Visual::Letters) => {
                let range = a..next(text, b);
                let at = if self.at < self.anchor { range.start } else { range.end };
                (range, at)
            }
            Mode::Visual(Visual::Lines) => {
                let range = start(text, a)..end(text, b);
                let at = if self.at < self.anchor { range.start } else { range.end };
                (range, at)
            }
            _ => (limit(self.at)..limit(self.at), limit(self.at)),
        }
    }

    /// The lines and columns of a selected block, the last of both included.
    pub fn block(&self, text: &str) -> Option<(Range<usize>, Range<usize>)> {
        if self.mode != Mode::Visual(Visual::Block) {
            return None;
        }
        let (a, b) = (self.anchor.min(self.at), self.anchor.max(self.at));
        let (x, y) = (column(text, self.anchor), column(text, self.at));
        let right = if self.column == Some(usize::MAX) { usize::MAX } else { x.max(y) };
        Some((number(text, a)..number(text, b), x.min(y)..right))
    }

    /// Keeps the cursor on a letter, as normal mode does.
    fn rest(&mut self, text: &str) {
        self.at = text.floor_char_boundary(self.at.min(text.len()));
        if self.mode == Mode::Normal {
            self.at = self.at.min(last(text, self.at));
        }
    }

    /// Records what changed since the last time, whoever did it.
    fn settle(&mut self, text: &str) {
        let note = self.note();
        let Some(change) = difference(&note.text, text) else { return };
        note.text.replace_range(change.at..change.at + change.old.len(), &change.new);
        let end = change.at + change.old.len();
        for mark in note.marks.values_mut() {
            if *mark >= end {
                *mark = *mark + change.new.len() - change.old.len();
            } else if *mark > change.at {
                *mark = change.at;
            }
        }
        note.marks.insert('.', change.at);
        note.redo.clear();
        note.undo.push(change);
        if note.undo.len() > HISTORY {
            note.undo.remove(0);
        }
    }

    fn undo(&mut self, text: &mut String, redo: bool) {
        self.settle(text);
        let note = self.note();
        let Some(change) = (if redo { note.redo.pop() } else { note.undo.pop() }) else {
            return self.effects.push(Effect::Say(if redo { "Already at the newest change" } else { "Already at the oldest change" }.into()));
        };
        let (old, new) = if redo { (&change.old, &change.new) } else { (&change.new, &change.old) };
        let range = change.at..change.at + old.len();
        text.replace_range(range.clone(), new);
        note.text.replace_range(range, new);
        let at = change.at;
        let line = old.is_empty() && new.starts_with('\n');
        if redo { note.undo.push(change) } else { note.redo.push(change) }
        self.at = at;
        if line {
            // To the first of the lines that came back.
            self.at += 1;
        }
    }

    /// Ends insert mode after Escape, or `keys` that stand for it.
    pub fn leave(&mut self, text: &mut String, page: &Page) -> Vec<Effect> {
        self.press(Key::Escape, text, page)
    }

    /// A letter typed in insert mode. Returns whether it ended a mapping such as `jj`, and must
    /// not be written.
    pub fn insert(&mut self, letter: char, text: &mut String, page: &Page) -> Option<Vec<Effect>> {
        let before = &text[..self.at];
        let whole = |m: &&Mapping| {
            let (last, first) = m.from.split_last().unwrap();
            let first: Option<String> = first.iter().map(|k| if let Key::Char(c) = k { Some(*c) } else { None }).collect();
            *last == Key::Char(letter) && first.is_some_and(|f| before.ends_with(&f) && self.writing.as_ref().is_none_or(|w| self.at >= w.at + f.len()))
        };
        let mapping = self.mappings.iter().filter(|m| m.modes.contains('i')).find(whole)?;
        let (typed, to) = (mapping.from.len() - 1, mapping.to.clone());
        for _ in 0..typed {
            let from = previous(text, self.at);
            text.replace_range(from..self.at, "");
            self.at = from;
        }
        self.steps = 0;
        if let Some((_, keys)) = &mut self.recording {
            self.typing = true;
            keys.push(Key::Escape);
        }
        to.into_iter().for_each(|k| self.raw(k, text, page));
        self.typing = false;
        Some(std::mem::take(&mut self.effects))
    }

    /// What the clipboard has, after `Effect::Paste`.
    pub fn pasted(&mut self, content: &str, text: &mut String, page: &Page) -> Vec<Effect> {
        if self.ask.is_some() {
            self.ask_key(Key::Typed(0, content.lines().next().unwrap_or("").to_owned()), text, page);
            return std::mem::take(&mut self.effects);
        }
        let own = self.registers.get(&'"').filter(|r| r.text == content).map(|r| r.kind);
        let kind = own.unwrap_or(if content.ends_with('\n') { Kind::Lines } else { Kind::Letters });
        self.registers.insert('+', Register { text: content.to_owned(), kind });
        let before = !matches!(self.mode, Mode::Visual(_));
        let cmd = self.paste.take().unwrap_or(Cmd { count: None, register: None, act: Act::Put { before, behind: true } });
        self.settle(text);
        self.act(Cmd { register: Some('\u{1}'), ..cmd }, text, page);
        self.settle(text);
        std::mem::take(&mut self.effects)
    }

    pub fn press(&mut self, key: Key, text: &mut String, page: &Page) -> Vec<Effect> {
        self.steps = 0;
        self.paste = None;
        if let Some((_, keys)) = &mut self.recording {
            // What is typed is recorded as a whole when it is done.
            self.typing = self.mode == Mode::Insert;
            if !self.typing || key == Key::Escape {
                keys.push(key.clone());
            }
        }
        self.mapped(key, text, page);
        self.typing = false;
        std::mem::take(&mut self.effects)
    }

    /// No more keys came for a while, so those there are must do.
    pub fn go_on(&mut self, text: &mut String, page: &Page) -> Vec<Effect> {
        self.steps = 0;
        let waiting = std::mem::take(&mut self.waiting);
        self.unmapped(waiting, text, page);
        std::mem::take(&mut self.effects)
    }

    /// The mappings that count for the next key, by the letter of their mode.
    fn mapping_mode(&self) -> Option<char> {
        let visual = matches!(self.mode, Mode::Visual(_));
        if self.ask.is_some() || self.mode == Mode::Replace || self.mode == Mode::Insert {
            return None;
        }
        match parse(&self.pending, visual) {
            Step::More { letter: true, .. } => None,
            Step::More { motion: true, .. } => Some('o'),
            _ if self.pending.iter().all(|k| matches!(k, Key::Char('0'..='9'))) => Some(if visual { 'v' } else { 'n' }),
            _ => None,
        }
    }

    fn mapped(&mut self, key: Key, text: &mut String, page: &Page) {
        self.steps += 1;
        if self.depth >= DEEPEST {
            self.steps = MOST + 1;
        }
        if self.steps > MOST {
            return;
        }
        self.depth += 1;
        self.map(key, text, page);
        self.depth -= 1;
    }

    fn map(&mut self, key: Key, text: &mut String, page: &Page) {
        let Some(mode) = self.mapping_mode() else {
            self.waiting.push(key);
            let waiting = std::mem::take(&mut self.waiting);
            return waiting.into_iter().for_each(|k| self.raw(k, text, page));
        };
        self.waiting.push(key);
        let mut whole = None;
        let mut longer = false;
        for m in self.mappings.iter().filter(|m| m.modes.contains(mode) && m.from.starts_with(&self.waiting)) {
            if m.from.len() == self.waiting.len() { whole = Some(m) } else { longer = true }
        }
        if longer {
            return;
        }
        if whole.is_some() {
            let waiting = std::mem::take(&mut self.waiting);
            return self.unmapped(waiting, text, page);
        }
        let mut waiting = std::mem::take(&mut self.waiting).into_iter();
        // The first one starts nothing, but the others still can.
        if let Some(first) = waiting.next() {
            self.unmapped(vec![first], text, page);
        }
        waiting.for_each(|k| self.mapped(k, text, page));
    }

    /// Does what keys are mapped to, or what they mean themselves.
    fn unmapped(&mut self, keys: Vec<Key>, text: &mut String, page: &Page) {
        let mapping = self.mapping_mode().and_then(|mode| self.mappings.iter().find(|m| m.modes.contains(mode) && m.from == keys));
        let Some((to, again)) = mapping.map(|m| (m.to.clone(), m.again)) else {
            return keys.into_iter().for_each(|k| self.raw(k, text, page));
        };
        for (i, key) in to.into_iter().enumerate() {
            // `nmap j jzz` would never end.
            if again && !(i == 0 && keys.first() == Some(&key)) { self.mapped(key, text, page) } else { self.raw(key, text, page) }
        }
    }

    /// A key without any mappings.
    fn raw(&mut self, key: Key, text: &mut String, page: &Page) {
        self.steps += 1;
        if self.steps > MOST {
            return;
        }
        if self.ask.is_some() {
            return self.ask_key(key, text, page);
        }
        match self.mode {
            Mode::Insert => return self.write(key, text),
            Mode::Replace => return self.overwrite(key, text),
            _ => {}
        }
        let visual = matches!(self.mode, Mode::Visual(_));
        if key == Key::Char('q') && self.pending.is_empty() && let Some((name, mut keys)) = self.recording.take() {
            // Without the key that ends it.
            keys.pop();
            self.recordings.insert(name, keys);
            return;
        }
        self.pending.push(key);
        match parse(&self.pending, visual) {
            Step::More { .. } => {}
            Step::Bad => self.pending.clear(),
            Step::Do(cmd) => {
                self.pending.clear();
                self.settle(text);
                self.act(cmd, text, page);
                if self.mode != Mode::Insert && self.mode != Mode::Replace {
                    self.settle(text);
                }
                self.rest(text);
            }
        }
    }

    // Writing

    /// Keys in insert mode that do not come from the keyboard.
    fn write(&mut self, key: Key, text: &mut String) {
        self.at = text.floor_char_boundary(self.at.min(text.len()));
        let mut add = |at: &mut usize, new: &str| {
            text.insert_str(*at, new);
            *at += new.len();
        };
        match key {
            Key::Char(c) => add(&mut self.at, c.encode_utf8(&mut [0; 4])),
            Key::Enter => add(&mut self.at, "\n"),
            Key::Tab => add(&mut self.at, "\t"),
            Key::Typed(back, new) => {
                for _ in 0..back {
                    let from = previous(text, self.at);
                    text.replace_range(from..self.at, "");
                    self.at = from;
                }
                text.insert_str(self.at, &new);
                self.at += new.len();
            }
            Key::Back => {
                let from = previous(text, self.at);
                text.replace_range(from..self.at, "");
                self.at = from;
            }
            Key::Left => self.at = previous(text, self.at).max(start(text, self.at)),
            Key::Right => self.at = next(text, self.at).min(end(text, self.at)),
            Key::Escape => self.finish(text),
            _ => {}
        }
    }

    fn overwrite(&mut self, key: Key, text: &mut String) {
        let new = match key {
            Key::Escape => {
                self.mode = Mode::Normal;
                if self.at > start(text, self.at) {
                    self.at = previous(text, self.at);
                }
                if let Some((cmd, typed)) = self.replaced.take() {
                    self.repeat = Some((cmd, Some((0, typed))));
                }
                self.settle(text);
                return self.rest(text);
            }
            Key::Back => {
                self.at = previous(text, self.at).max(start(text, self.at));
                if let Some((_, typed)) = &mut self.replaced {
                    typed.pop();
                }
                return;
            }
            Key::Enter => '\n',
            Key::Char(c) => c,
            _ => return,
        };
        let to = if new == '\n' { self.at } else { next(text, self.at).min(end(text, self.at)) };
        text.replace_range(self.at..to, new.encode_utf8(&mut [0; 4]));
        self.at += new.len_utf8();
        if let Some((_, typed)) = &mut self.replaced {
            typed.push(new);
        }
    }

    fn begin(&mut self, cmd: Cmd, text: &str, count: usize) {
        self.mode = Mode::Insert;
        self.writing = Some(Writing { before: text.to_owned(), at: self.at, cmd, count, block: None });
    }

    /// Ends insert mode, and finds out what was typed.
    fn finish(&mut self, text: &mut String) {
        self.mode = Mode::Normal;
        let Some(w) = self.writing.take() else {
            self.settle(text);
            return self.rest(text);
        };
        let typed = difference(&w.before, text).map(|c| {
            let common = c.new.bytes().rev().zip(text[..self.at].bytes().rev()).all(|(a, b)| a == b);
            // Letters before the place where it began can be gone as well.
            let back = if c.at < w.at && c.at + c.old.len() <= w.at { w.before[c.at..w.at].chars().count() } else { 0 };
            let kept = if back > 0 { &w.before[c.at + c.old.len()..w.at] } else { "" };
            let new = if common || back > 0 { format!("{}{kept}", c.new) } else { c.new.clone() };
            (back, new)
        });
        if let Some((back, new)) = &typed {
            if *back == 0 {
                for _ in 1..w.count {
                    text.insert_str(self.at, new);
                    self.at += new.len();
                }
            }
            if let Some((lines, column)) = &w.block && !new.contains('\n') {
                for n in lines.clone() {
                    let line = motion::line(text, n);
                    let there = text[line..end(text, line)].chars().count();
                    if *column == usize::MAX || there >= *column {
                        let at = if *column == usize::MAX { end(text, line) } else { at_column(text, line, *column) };
                        text.insert_str(at, new);
                    }
                }
            }
            self.registers.insert('.', Register { text: new.clone(), kind: Kind::Letters });
        }
        if let Some((_, keys)) = self.recording.as_mut().filter(|_| self.typing) {
            // Escape was recorded already, and comes after it.
            let escape = keys.pop();
            keys.extend(typed.clone().map(|(back, new)| Key::Typed(back, new)));
            keys.extend(escape);
        }
        self.repeat = Some((w.cmd, Some(typed.unwrap_or_default())));
        self.settle(text);
        let at = self.at;
        self.note().marks.insert('^', at);
        if self.at > start(text, self.at) {
            self.at = previous(text, self.at);
        }
        self.rest(text);
    }

    // Registers

    fn keep(&mut self, name: Option<char>, new: String, kind: Kind, deleted: bool) {
        let register = Register { text: new, kind };
        match name {
            Some('_') => return,
            Some('+' | '*') => self.effects.push(Effect::Copy(register.text.clone())),
            Some(c) if c.is_ascii_uppercase() => {
                let old = self.registers.entry(c.to_ascii_lowercase()).or_insert(Register { text: String::new(), kind });
                if kind == Kind::Lines && old.kind == Kind::Letters && !old.text.is_empty() {
                    old.text.push('\n');
                    old.kind = kind;
                }
                old.text.push_str(&register.text);
            }
            Some(c) => _ = self.registers.insert(c, register.clone()),
            None if self.clipboard => self.effects.push(Effect::Copy(register.text.clone())),
            None => {}
        }
        if !deleted {
            if name.is_none() {
                self.registers.insert('0', register.clone());
            }
        } else if register.text.contains('\n') {
            for n in ('1'..='8').rev() {
                if let Some(old) = self.registers.remove(&n) {
                    self.registers.insert((n as u8 + 1) as char, old);
                }
            }
            self.registers.insert('1', register.clone());
        } else if name.is_none() {
            self.registers.insert('-', register.clone());
        }
        self.registers.insert('"', register);
    }

    // Commands

    fn act(&mut self, cmd: Cmd, text: &mut String, page: &Page) {
        let visual = if let Mode::Visual(v) = self.mode { Some(v) } else { None };
        let count = cmd.count.unwrap_or(1).max(1);
        self.at = text.floor_char_boundary(self.at.min(text.len()));
        self.anchor = text.floor_char_boundary(self.anchor.min(text.len()));
        // Everything but moving up and down starts with a new column.
        if !matches!(cmd.act, Act::Move(_) | Act::Page { .. } | Act::Operate(..) | Act::Insert(_)) {
            self.column = None;
        }
        let changes = matches!(cmd.act, Act::Operate(..) | Act::Put { .. } | Act::Join(_) | Act::Replace(_) | Act::Swap | Act::Add(_)) && !matches!(cmd.act, Act::Operate(Op::Yank, _));
        if changes {
            let act = match (cmd.act, visual) {
                (Act::Operate(op, Target::Selection), Some(v)) if v != Visual::Block => {
                    let range = self.selection(text).0;
                    let lines = text[range.clone()].matches('\n').count();
                    let end = &text[text[range.clone()].rfind('\n').map_or(range.start, |i| range.start + i + 1)..range.end];
                    Act::Operate(op, Target::Same { lines, letters: end.chars().count(), whole: v == Visual::Lines })
                }
                (act, _) => act,
            };
            self.repeat = Some((Cmd { act, ..cmd }, None));
        }
        match cmd.act {
            Act::Leave => {
                if visual.is_some() {
                    self.end_visual();
                } else {
                    self.effects.push(Effect::Say(String::new()));
                }
            }
            Act::Move(m) => {
                if let Some((to, _)) = self.go(m, cmd.count, false, text, page) {
                    if matches!(m, Motion::First | Motion::Last | Motion::Next(_) | Motion::Star { .. } | Motion::Match | Motion::Mark { .. } | Motion::Heading(_)) {
                        let at = self.at;
                        self.note().marks.insert('\'', at);
                    }
                    self.at = to;
                }
                self.pass_hidden(text, page);
            }
            Act::Operate(op, target) => self.operate(cmd, op, target, text, page),
            Act::Object(name, around) => {
                let from = if self.at == self.anchor { self.at } else { next(text, self.at) };
                if let Some((range, whole)) = motion::object(text, from.min(text.len()), name, around, count) {
                    if self.at == self.anchor || !matches!(name, 'w' | 'W' | 's' | 'p') {
                        self.anchor = range.start;
                    }
                    self.at = if whole { range.end } else { previous(text, range.end).max(range.start) };
                    if whole {
                        self.mode = Mode::Visual(Visual::Lines);
                    }
                }
            }
            Act::Insert(how) => self.start_writing(cmd, how, count, visual, text),
            Act::Overwrite => (self.mode, self.replaced) = (Mode::Replace, Some((cmd, String::new()))),
            Act::Put { before, behind } => self.put(cmd, before, behind, count, visual, text),
            Act::Undo => (0..count).for_each(|_| self.undo(text, false)),
            Act::Redo => (0..count).for_each(|_| self.undo(text, true)),
            Act::Repeat => self.again(cmd.count, text, page),
            Act::Join(space) => {
                let lines = match visual {
                    Some(_) => {
                        let range = self.selection(text).0;
                        self.at = range.start;
                        self.end_visual();
                        text[range].matches('\n').count().max(1)
                    }
                    None => count.max(2) - 1,
                };
                for _ in 0..lines {
                    let from = end(text, self.at);
                    if from == text.len() {
                        break;
                    }
                    let rest = &text[from + 1..];
                    let to = from + 1 + if space { rest.len() - rest.trim_start_matches([' ', '\t']).len() } else { 0 };
                    let gap = space && from > start(text, from) && !text[..from].ends_with([' ', '\t']) && !text[to..].starts_with(['\n', ')']) && to < text.len();
                    text.replace_range(from..to, if gap { " " } else { "" });
                    self.at = if gap { from } else { from.saturating_sub(usize::from(from == text.len() && from > 0)).max(start(text, from)) };
                }
            }
            Act::Replace(c) => {
                let range = match visual {
                    Some(Visual::Block) => {
                        self.each(text, |_| Some(c));
                        return self.end_visual_at_start(text);
                    }
                    Some(_) => {
                        let range = self.selection(text).0;
                        self.end_visual();
                        range
                    }
                    None => {
                        let to = text[self.at..end(text, self.at)].char_indices().nth(count).map_or(end(text, self.at), |(i, _)| self.at + i);
                        if text[self.at..to].chars().count() < count {
                            return;
                        }
                        self.at..to
                    }
                };
                let new: String = if c == '\n' && visual.is_none() { "\n".into() } else { text[range.clone()].chars().map(|old| if old == '\n' { old } else { c }).collect() };
                self.at = range.start + if visual.is_some() { 0 } else if c == '\n' { 1 } else { new.len() - c.len_utf8() };
                text.replace_range(range, &new);
            }
            Act::Swap => {
                let to = text[self.at..end(text, self.at)].char_indices().nth(count).map_or(end(text, self.at), |(i, _)| self.at + i);
                let new = swap(&text[self.at..to]);
                text.replace_range(self.at..to, &new);
                self.at += new.len();
            }
            Act::Visual(v) => match visual {
                Some(now) if now == v => self.end_visual(),
                Some(_) => self.mode = Mode::Visual(v),
                None => {
                    (self.mode, self.anchor) = (Mode::Visual(v), self.at);
                    for _ in 1..count {
                        self.at = if v == Visual::Letters { next(text, self.at) } else { self.below(text, self.at, page).unwrap_or(self.at) };
                    }
                }
            },
            Act::Turn => (self.at, self.anchor) = (self.anchor, self.at),
            Act::Reselect => {
                if let Some((v, anchor, at)) = self.note().visual {
                    (self.mode, self.anchor, self.at) = (Mode::Visual(v), anchor.min(text.len()), at.min(text.len()));
                }
            }
            Act::Record(name) => self.recording = Some((name, Vec::new())),
            Act::Play(name) => {
                let name = if name == '@' { self.played } else { Some(name) };
                let Some(keys) = name.and_then(|n| self.recordings.get(&n)).cloned() else { return };
                self.played = name;
                // What it does is recorded, not that it was played.
                for _ in 0..count {
                    keys.iter().for_each(|k| self.mapped(k.clone(), text, page));
                }
            }
            Act::SetMark(name) => {
                let at = self.at;
                self.note().marks.insert(name, at);
            }
            Act::Scroll(to) => self.effects.push(Effect::Scroll(to)),
            Act::Page { down, half } => {
                let lines = if half { cmd.count.unwrap_or(page.lines / 2) } else { count * page.lines.saturating_sub(2).max(1) };
                for _ in 0..lines.max(1) {
                    let Some(at) = (if down { self.below(text, self.at, page) } else { self.above(text, self.at, page) }) else { break };
                    self.at = at;
                }
                self.effects.push(Effect::ScrollBy(if down { lines as f32 } else { -(lines as f32) }));
            }
            Act::Line(down) => {
                self.effects.push(Effect::ScrollBy(if down { count as f32 } else { -(count as f32) }));
                // The cursor stays on the screen.
                let edge = if down { page.seen.start } else { page.seen.end };
                if down && self.at < edge || !down && start(text, self.at) >= edge && edge > 0 {
                    self.at = first_text(text, edge.min(text.len()));
                }
            }
            Act::Ask('&') => self.run_line("s", text, page),
            Act::Ask(kind) => {
                let before = match (kind, visual) {
                    (':', Some(_)) => "'<,'>".to_owned(),
                    (':', None) => cmd.count.map_or(String::new(), |n| if n == 1 { ".".into() } else { format!(".,.+{}", n - 1) }),
                    _ => String::new(),
                };
                if kind == ':' && visual.is_some() {
                    self.end_visual();
                }
                self.ask = Some(Ask { kind, text: before, earlier: 0 });
            }
            Act::Fold(how) => {
                let (all, open) = match how {
                    'M' => (true, Some(false)),
                    'R' => (true, Some(true)),
                    'o' | 'O' => (false, Some(true)),
                    'c' | 'C' => (false, Some(false)),
                    _ => (false, None),
                };
                self.effects.push(Effect::Fold { all, open });
            }
            Act::Add(by) => {
                let line = start(text, self.at)..end(text, self.at);
                let digits = |t: &str| t.bytes().take_while(u8::is_ascii_digit).count();
                let mut from = line.start;
                while let Some(i) = text[from..line.end].find(|c: char| c.is_ascii_digit()) {
                    let at = from + i;
                    let to = at + digits(&text[at..]);
                    if to <= self.at {
                        from = to;
                        continue;
                    }
                    let before = text[..at].chars().rev().take(2).collect::<Vec<_>>();
                    let minus = before.first() == Some(&'-') && !before.get(1).is_some_and(|c| c.is_alphanumeric());
                    let at = if minus { at - 1 } else { at };
                    if let Ok(n) = text[at..to].parse::<i64>() {
                        let new = n.saturating_add(by * count as i64);
                        // `007` stays as long as it is.
                        let width = to - at;
                        let new = if text[at..].starts_with('0') && new >= 0 { format!("{new:0width$}") } else { new.to_string() };
                        text.replace_range(at..to, &new);
                        self.at = at + new.len() - 1;
                    }
                    break;
                }
            }
            Act::Run(command) => (0..if command == Command::Follow { 1 } else { count.min(50) }).for_each(|_| self.effects.push(Effect::Run(command))),
        }
    }

    fn again(&mut self, count: Option<usize>, text: &mut String, page: &Page) {
        let Some((cmd, typed)) = self.repeat.clone() else { return };
        let cmd = Cmd { count: count.or(cmd.count), ..cmd };
        self.act(cmd, text, page);
        if let Some((back, typed)) = &typed {
            match self.mode {
                Mode::Insert => {
                    let recording = self.recording.take();
                    self.write(Key::Typed(*back, typed.clone()), text);
                    self.finish(text);
                    self.recording = recording;
                }
                Mode::Replace => {
                    typed.chars().for_each(|c| self.overwrite(if c == '\n' { Key::Enter } else { Key::Char(c) }, text));
                    self.overwrite(Key::Escape, text);
                }
                _ => {}
            }
        }
        self.repeat = Some((cmd, typed));
    }

    fn end_visual(&mut self) {
        if let Mode::Visual(v) = self.mode {
            let (anchor, at) = (self.anchor, self.at);
            let note = self.note();
            note.visual = Some((v, anchor, at));
            note.marks.insert('<', anchor.min(at));
            note.marks.insert('>', anchor.max(at));
            self.mode = Mode::Normal;
        }
    }

    fn end_visual_at_start(&mut self, text: &str) {
        if let Some((lines, columns)) = self.block(text) {
            let at = at_column(text, motion::line(text, lines.start), columns.start);
            self.end_visual();
            self.at = at;
        }
        self.end_visual();
    }

    /// Changes every letter of a selected block.
    fn each(&self, text: &mut String, change: impl Fn(char) -> Option<char>) {
        let Some((lines, columns)) = self.block(text) else { return };
        for n in lines.start..=lines.end {
            let line = motion::line(text, n);
            let range = at_column(text, line, columns.start)..at_column(text, line, columns.end.saturating_add(1));
            let new: String = text[range.clone()].chars().map(|c| change(c).unwrap_or(c)).collect();
            text.replace_range(range, &new);
        }
    }

    fn start_writing(&mut self, cmd: Cmd, how: Insert, count: usize, visual: Option<Visual>, text: &mut String) {
        if let Some(v) = visual {
            let block = self.block(text);
            let range = self.selection(text).0;
            let after = how == Insert::After;
            self.end_visual();
            let Some((lines, columns)) = block.filter(|_| v == Visual::Block) else {
                self.at = if after { range.end } else { range.start };
                return self.begin(cmd, text, 1);
            };
            let first = motion::line(text, lines.start);
            let column = match (after, columns.end) {
                (false, _) => columns.start,
                (true, usize::MAX) => usize::MAX,
                (true, end) => end + 1,
            };
            self.at = if column == usize::MAX { end(text, first) } else { at_column(text, first, column) };
            self.begin(cmd, text, 1);
            self.writing.as_mut().unwrap().block = Some((lines.start + 1..lines.end + 1, column));
            return;
        }
        match how {
            Insert::Before => {}
            Insert::After => self.at = next(text, self.at).min(end(text, self.at)),
            Insert::LineStart => self.at = first_text(text, self.at),
            Insert::LineEnd => self.at = end(text, self.at),
            Insert::Last => self.at = self.note().marks.get(&'^').copied().unwrap_or(self.at).min(text.len()),
            Insert::Below | Insert::Above => {
                let line = start(text, self.at)..end(text, self.at);
                let below = how == Insert::Below;
                let lead = motion::lead(&text[line.clone()], u64::from(below));
                if below {
                    text.insert_str(line.end, &format!("\n{lead}"));
                    self.at = line.end + 1 + lead.len();
                } else {
                    text.insert_str(line.start, &format!("{lead}\n"));
                    self.at = line.start + lead.len();
                }
            }
        }
        self.at = text.floor_char_boundary(self.at);
        // Repeating it makes new lines each time, which is rarely wanted for these.
        self.begin(cmd, text, count);
    }

    fn put(&mut self, cmd: Cmd, before: bool, behind: bool, count: usize, visual: Option<Visual>, text: &mut String) {
        let wanted = match cmd.register {
            Some('\u{1}') => Some('+'),
            Some('+' | '*') => None,
            None if self.clipboard => None,
            other => Some(other.unwrap_or('"').to_ascii_lowercase()),
        };
        let Some(name) = wanted else {
            self.paste = Some(cmd);
            return self.effects.push(Effect::Paste);
        };
        let register = match name {
            '%' => Some(Register { text: self.path.clone(), kind: Kind::Letters }),
            '/' => self.search.as_ref().map(|s| Register { text: s.source.clone(), kind: Kind::Letters }),
            ':' => self.asked.get(&':').and_then(|a| a.last()).map(|a| Register { text: a.clone(), kind: Kind::Letters }),
            name => self.registers.get(&name).cloned(),
        };
        let Some(Register { text: new, kind }) = register else { return };
        let mut before = before;
        if let Some(v) = visual {
            // What was there goes into the register, unless there is none left for it.
            let range = self.selection(text).0;
            let whole = v == Visual::Lines;
            let old = text[range.clone()].to_owned();
            self.end_visual();
            let kept = kind == Kind::Lines && !whole;
            let new = if kind == Kind::Lines { new.trim_end_matches('\n').to_owned() } else { new };
            let new = if kept { format!("\n{new}\n") } else { new.repeat(count) };
            text.replace_range(range.clone(), &new);
            self.at = if new.contains('\n') || new.is_empty() { range.start } else { previous(text, range.start + new.len()) };
            if behind {
                self.at = range.start + new.len();
            }
            if !before {
                self.keep(None, if whole { old + "\n" } else { old }, if whole { Kind::Lines } else { Kind::Letters }, true);
            }
            return;
        }
        match kind {
            Kind::Letters => {
                before |= start(text, self.at) == end(text, self.at);
                let at = if before { self.at } else { next(text, self.at) };
                let new = new.repeat(count);
                text.insert_str(at, &new);
                self.at = if behind {
                    at + new.len()
                } else if new.contains('\n') || new.is_empty() {
                    at
                } else {
                    previous(text, at + new.len())
                };
            }
            Kind::Lines => {
                let new = new.trim_end_matches('\n').to_owned() + "\n";
                let new = new.repeat(count);
                let at = if before {
                    let at = start(text, self.at);
                    text.insert_str(at, &new);
                    at
                } else {
                    let at = end(text, self.at);
                    text.insert_str(at, &format!("\n{}", new.trim_end_matches('\n')));
                    at + 1
                };
                self.at = if behind { (at + new.len()).min(text.len()) } else { first_text(text, at) };
            }
            Kind::Block => {
                let first = number(text, self.at);
                let left = column(text, self.at) + usize::from(!before && start(text, self.at) != end(text, self.at));
                let width = new.lines().map(|l| l.chars().count()).max().unwrap_or(0);
                for (n, part) in new.lines().enumerate() {
                    if first + n > text.matches('\n').count() {
                        text.push('\n');
                    }
                    let line = motion::line(text, first + n);
                    let there = text[line..end(text, line)].chars().count();
                    if there < left {
                        text.insert_str(end(text, line), &" ".repeat(left - there));
                    }
                    let at = at_column(text, line, left);
                    let rest = at < end(text, line);
                    let part = if rest { format!("{part:width$}") } else { part.to_owned() };
                    text.insert_str(at, &part.repeat(count));
                }
                self.at = at_column(text, motion::line(text, first), left);
            }
        }
    }

    fn operate(&mut self, cmd: Cmd, op: Op, target: Target, text: &mut String, page: &Page) {
        let count = cmd.count.unwrap_or(1).max(1);
        let (range, whole) = match target {
            Target::Selection if self.mode == Mode::Visual(Visual::Block) => return self.operate_block(cmd, op, text),
            Target::Selection => {
                let whole = self.mode == Mode::Visual(Visual::Lines) || matches!(op, Op::Left | Op::Right);
                let range = self.selection(text).0;
                self.end_visual();
                (if whole { start(text, range.start)..end(text, previous(text, range.end).max(range.start)) } else { range }, whole)
            }
            Target::Lines => {
                let mut to = self.at;
                for _ in 1..count {
                    to = self.below(text, to, page).unwrap_or(to);
                }
                (start(text, self.at)..end(text, to), true)
            }
            Target::Same { lines, letters, whole } => {
                let mut line = self.at;
                for _ in 0..lines {
                    line = match end(text, line) {
                        e if e == text.len() => break,
                        e => e + 1,
                    };
                }
                if whole || matches!(op, Op::Left | Op::Right) {
                    (start(text, self.at)..end(text, line), true)
                } else {
                    let to = text[line..end(text, line)].char_indices().nth(letters).map_or(end(text, line), |(i, _)| line + i);
                    (self.at..to, false)
                }
            }
            Target::Object(name, around) => {
                let Some(found) = motion::object(text, self.at, name, around, count) else { return };
                found
            }
            Target::Motion(m) => {
                let Some(found) = self.reach(op, m, cmd.count, text, page) else { return };
                found
            }
        };
        let took = |range: &Range<usize>| if whole { format!("{}\n", &text[range.clone()]) } else { text[range.clone()].to_owned() };
        let kind = if whole { Kind::Lines } else { Kind::Letters };
        match op {
            Op::Yank => {
                let new = took(&range);
                self.at = if whole { at_column(text, range.start, column(text, self.at)).min(self.at.max(range.start)) } else { range.start };
                self.keep(cmd.register, new, kind, false);
            }
            Op::Delete => {
                let old = took(&range);
                let mut range = range;
                if whole {
                    if range.end < text.len() { range.end += 1 } else if range.start > 0 { range.start -= 1 }
                }
                text.replace_range(range.clone(), "");
                self.keep(cmd.register, old, kind, true);
                self.at = if whole { first_text(text, if range.start < text.len() && text[..range.start].ends_with('\n') || range.start == 0 { range.start } else { start(text, text.len()) }) } else { range.start };
            }
            Op::Change => {
                let old = took(&range);
                let lead = if whole { &old[..old.len() - old.trim_start_matches([' ', '\t']).len()] } else { "" }.to_owned();
                text.replace_range(range.clone(), &lead);
                self.keep(cmd.register, old, kind, true);
                self.at = range.start + lead.len();
                let repeat = self.repeat.as_ref().map_or(cmd, |r| r.0);
                self.begin(repeat, text, 1);
            }
            Op::Left | Op::Right => {
                let times = if matches!(target, Target::Selection | Target::Same { .. }) { count } else { 1 };
                let range = start(text, range.start)..end(text, range.end);
                let new: Vec<String> = text[range.clone()].split('\n').map(|line| {
                    let mut line = line.to_owned();
                    for _ in 0..times {
                        if op == Op::Right {
                            if !line.is_empty() {
                                line.insert(0, '\t');
                            }
                        } else {
                            let less = if line.starts_with('\t') { 1 } else { line.bytes().take(4).take_while(|b| *b == b' ').count() };
                            line.replace_range(..less, "");
                        }
                    }
                    line
                }).collect();
                text.replace_range(range.clone(), &new.join("\n"));
                self.at = first_text(text, range.start);
            }
            Op::Lower | Op::Upper | Op::Swap => {
                let new = recase(op, &text[range.clone()]);
                text.replace_range(range.clone(), &new);
                self.at = if whole { self.at.min(range.end) } else { range.start };
            }
        }
    }

    fn operate_block(&mut self, cmd: Cmd, op: Op, text: &mut String) {
        let Some((lines, columns)) = self.block(text) else { return };
        if matches!(op, Op::Lower | Op::Upper | Op::Swap) {
            self.each(text, |c| recase(op, c.encode_utf8(&mut [0; 4])).chars().next());
            return self.end_visual_at_start(text);
        }
        self.end_visual();
        let mut old = Vec::new();
        for n in lines.start..=lines.end {
            let line = motion::line(text, n);
            let range = at_column(text, line, columns.start)..at_column(text, line, columns.end.saturating_add(1));
            match op {
                Op::Right if end(text, line) > line => text.insert(range.start, '\t'),
                Op::Left if text[range.start..].starts_with(['\t', ' ']) => _ = text.remove(range.start),
                Op::Left | Op::Right => {}
                _ => {
                    old.push(text[range.clone()].to_owned());
                    if op != Op::Yank {
                        text.replace_range(range, "");
                    }
                }
            }
        }
        self.at = at_column(text, motion::line(text, lines.start), columns.start);
        if !old.is_empty() {
            self.keep(cmd.register, old.join("\n"), Kind::Block, op != Op::Yank);
        }
        if op == Op::Change {
            self.begin(cmd, text, 1);
            self.writing.as_mut().unwrap().block = Some((lines.start + 1..lines.end + 1, columns.start));
        }
    }

    /// What an operator with a motion works on, and whether these are whole lines.
    fn reach(&mut self, op: Op, m: Motion, count: Option<usize>, text: &str, page: &Page) -> Option<(Range<usize>, bool)> {
        let n = count.unwrap_or(1).max(1);
        let at = self.at;
        if let (Op::Change, Motion::Word(big)) = (op, m) && text[at..].starts_with(|c: char| !c.is_whitespace()) {
            // `cw` leaves the space after the word.
            let mut to = motion::object(text, at, if big { 'W' } else { 'w' }, false, 1)?.0.end;
            for _ in 1..n {
                to = next(text, motion::word_end(text, previous(text, to), big));
            }
            return Some((at..to, false));
        }
        let (to, how) = self.go(m, count, true, text, page)?;
        let (mut from, mut to) = (at.min(to), at.max(to));
        match how {
            How::Lines => return Some((start(text, from)..end(text, to), true)),
            How::Including => to = next(text, to),
            How::Before => {
                let part = &text[from..to];
                if let (Motion::Word(_), Some(i)) = (m, part.rfind('\n')) {
                    // The last word of a line goes without what comes after the line.
                    if part[i..].trim().is_empty() {
                        to = from + part[..i].trim_end_matches('\n').len();
                    }
                } else if part.contains('\n') && start(text, to) == to {
                    to -= 1;
                    if from <= first_text(text, from) {
                        from = start(text, from);
                        return Some((from..to, true));
                    }
                }
            }
        }
        (from < to || op == Op::Change).then_some((from..to, false))
    }

    fn below(&self, text: &str, at: usize, page: &Page) -> Option<usize> {
        let mut to = end(text, at);
        if to == text.len() {
            return None;
        }
        to += 1;
        while let Some(r) = page.hidden.iter().find(|r| r.contains(&to)) {
            if r.end >= text.len() {
                return None;
            }
            to = r.end;
        }
        Some(to)
    }

    fn above(&self, text: &str, at: usize, page: &Page) -> Option<usize> {
        let mut to = start(text, start(text, at).checked_sub(1)?);
        while let Some(r) = page.hidden.iter().find(|r| r.contains(&to)) {
            to = start(text, r.start.checked_sub(1)?);
        }
        Some(to)
    }

    /// The cursor cannot be in what is folded; searching opens it instead.
    fn pass_hidden(&mut self, text: &str, page: &Page) {
        if let Some(r) = page.hidden.iter().find(|r| r.contains(&self.at)) {
            self.effects.push(Effect::Show(self.at));
            debug_assert!(r.start <= text.len());
        }
    }

    /// Where a motion leads. `reaches` is set if it is for an operator, which can go past the
    /// last letter of a line.
    fn go(&mut self, m: Motion, count: Option<usize>, reaches: bool, text: &str, page: &Page) -> Option<(usize, How)> {
        use How::*;
        let n = count.unwrap_or(1).max(1);
        let at = self.at;
        let line = start(text, at)..end(text, at);
        let times = |f: &dyn Fn(usize) -> usize| (0..n).fold(at, |at, _| f(at));
        let visual = matches!(self.mode, Mode::Visual(_));
        let wanted = self.column.take();
        // Up and down keep the column, also through shorter lines.
        let vertical = |this: &mut Self, lines: Option<usize>| {
            let column = wanted.unwrap_or_else(|| column(text, at));
            this.column = Some(column);
            let to = lines?;
            let to = at_column(text, to, column);
            Some(if visual || reaches { to } else { to.min(last(text, to)) })
        };
        let result = match m {
            Motion::Left => (times(&|at| if at > line.start { previous(text, at) } else { at }), Before),
            Motion::Right => {
                let limit = if reaches || visual { line.end } else { last(text, at) };
                (times(&|at| next(text, at).min(limit)), Before)
            }
            Motion::Down | Motion::Up => {
                let mut to = Some(at);
                for i in 0..n {
                    let next = to.and_then(|t| if m == Motion::Down { self.below(text, t, page) } else { self.above(text, t, page) });
                    // An operator needs all of them, moving goes as far as it can.
                    if next.is_none() && (reaches || i == 0) {
                        self.column = wanted;
                        return None;
                    }
                    to = next.or(to);
                }
                (vertical(self, to)?, Lines)
            }
            Motion::RowDown | Motion::RowUp => {
                let mut to = at;
                for _ in 0..n {
                    to = (page.row)(to, m == Motion::RowDown).unwrap_or(to);
                }
                (to, Before)
            }
            Motion::Word(big) => (times(&|at| motion::word(text, at, big)), Before),
            Motion::WordEnd(big) => (times(&|at| motion::word_end(text, at, big)), Including),
            Motion::Back(big) => (times(&|at| motion::back(text, at, big)), Before),
            Motion::BackEnd(big) => (times(&|at| motion::back_end(text, at, big)), Including),
            Motion::Start => (line.start, Before),
            Motion::FirstText => (first_text(text, at), Before),
            Motion::End | Motion::LastText => {
                let mut to = at;
                for _ in 1..n {
                    to = self.below(text, to, page).unwrap_or(to);
                }
                if m == Motion::LastText {
                    let line = start(text, to)..end(text, to);
                    let trimmed = line.start + text[line].trim_end().len();
                    (previous(text, trimmed).max(start(text, to)), Including)
                } else {
                    self.column = Some(usize::MAX);
                    let to = end(text, to);
                    (if visual || reaches { to } else { last(text, to) }, Before)
                }
            }
            Motion::Column => (at_column(text, at, n - 1), Before),
            Motion::First | Motion::Last => {
                let to = match count {
                    Some(n) => motion::line(text, n.max(1) - 1),
                    None if m == Motion::First => 0,
                    None => start(text, text.len()),
                };
                (first_text(text, to), Lines)
            }
            Motion::Below | Motion::Above | Motion::Here => {
                let mut to = at;
                for _ in 0..if m == Motion::Here { n - 1 } else { n } {
                    to = if m == Motion::Above { self.above(text, to, page)? } else { self.below(text, to, page)? };
                }
                (first_text(text, to), Lines)
            }
            Motion::Find { letter, till, back } => {
                self.found = Some((letter, till, back));
                (motion::find(text, at, letter, till, back, n)?, if back { Before } else { Including })
            }
            Motion::Again(turned) => {
                let (letter, till, back) = self.found?;
                let back = back != turned;
                // Next to the letter, `t` would stay where it is.
                let near = if till { if back { previous(text, at) } else { next(text, at) } } else { at };
                (motion::find(text, near, letter, till, back, n)?, if back { Before } else { Including })
            }
            Motion::Paragraph(down) => (times(&|at| motion::paragraph(text, at, down)), Before),
            Motion::Sentence(down) => (times(&|at| motion::sentence(text, at, down)), Before),
            Motion::Match => match count {
                Some(percent) => (first_text(text, motion::line(text, (text.matches('\n').count() + 1) * percent.min(100) / 100)), Lines),
                None => (motion::matching(text, at)?, Including),
            },
            Motion::Top => {
                let mut to = page.seen.start.min(text.len());
                for _ in 1..n {
                    to = self.below(text, to, page).unwrap_or(to);
                }
                (first_text(text, to), Lines)
            }
            Motion::Bottom => {
                let mut to = page.seen.end.min(text.len());
                for _ in 1..n {
                    to = self.above(text, to, page).unwrap_or(to);
                }
                (first_text(text, to), Lines)
            }
            Motion::Middle => {
                let (a, b) = (page.seen.start.min(text.len()), page.seen.end.min(text.len()));
                let mut to = a;
                for _ in 0..text[a..b.max(a)].matches('\n').count() / 2 {
                    to = self.below(text, to, page).unwrap_or(to);
                }
                (first_text(text, to), Lines)
            }
            Motion::Next(same) => {
                let back = self.search.as_ref()?.back == same;
                self.lit = true;
                (self.look_for(text, at, back, n)?, Before)
            }
            Motion::Star { back, part } => {
                // The word under the cursor, or the next one.
                let word = text[at..line.end].find(|c: char| c.is_alphanumeric() || c == '_').map(|i| at + i)?;
                let word = motion::object(text, word, 'w', false, 1)?.0;
                let source = regex::escape(&text[word.clone()]);
                let source = if part { source } else { format!(r"\b{source}\b") };
                self.search = Some(Search { regex: ex::pattern(&source).ok()?, source, back });
                self.lit = true;
                (self.look_for(text, word.start, back, n)?, Before)
            }
            Motion::Mark { name, line } => {
                let name = if name == '`' { '\'' } else { name };
                let Some(to) = self.note().marks.get(&name).copied() else {
                    self.effects.push(Effect::Say(format!("There is no mark {name}")));
                    return None;
                };
                let to = text.floor_char_boundary(to.min(text.len()));
                if line { (first_text(text, to), Lines) } else { (to, Before) }
            }
            Motion::Heading(down) => {
                let mut fenced = false;
                let mut all = Vec::new();
                let mut from = 0;
                for line in text.split_inclusive('\n') {
                    fenced ^= line.trim_start().starts_with("```");
                    let level = line.bytes().take_while(|b| *b == b'#').count();
                    if !fenced && (1..=6).contains(&level) && line[level..].starts_with([' ', '\t']) {
                        all.push(from);
                    }
                    from += line.len();
                }
                let to = if down { all.into_iter().filter(|h| *h > at).nth(n - 1) } else { all.into_iter().rev().filter(|h| *h < at).nth(n - 1) };
                (to?, Before)
            }
        };
        Some(result)
    }

    /// The match of the last search after or before a place, going around the ends of the note.
    fn look_for(&mut self, text: &str, at: usize, back: bool, count: usize) -> Option<usize> {
        let search = self.search.as_ref()?;
        let all: Vec<usize> = search.regex.find_iter(text).filter(|m| !m.is_empty()).map(|m| m.start()).collect();
        if all.is_empty() {
            self.effects.push(Effect::Say(format!("Not found: {}", search.source)));
            return None;
        }
        let len = all.len();
        let first = if back { all.partition_point(|m| *m < at) + len - 1 } else { all.partition_point(|m| *m <= at) };
        Some(all[if back { (first + len - (count - 1) % len) % len } else { (first + count - 1) % len }])
    }
}

/// Whether what a motion reaches belongs to it.
#[derive(Clone, Copy, PartialEq)]
enum How {
    Before,
    Including,
    Lines,
}

fn swap(text: &str) -> String {
    text.chars().flat_map(|c| if c.is_uppercase() { c.to_lowercase().collect::<Vec<_>>() } else { c.to_uppercase().collect() }).collect()
}

fn recase(op: Op, text: &str) -> String {
    match op {
        Op::Lower => text.to_lowercase(),
        Op::Upper => text.to_uppercase(),
        _ => swap(text),
    }
}

/// The one piece that is different.
fn difference(old: &str, new: &str) -> Option<Change> {
    if old == new {
        return None;
    }
    let mut same = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(same) || !new.is_char_boundary(same) {
        same -= 1;
    }
    let most = old.len().min(new.len()) - same;
    let mut after = old.bytes().rev().zip(new.bytes().rev()).take(most).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(old.len() - after) || !new.is_char_boundary(new.len() - after) {
        after -= 1;
    }
    Some(Change { at: same, old: old[same..old.len() - after].to_owned(), new: new[same..new.len() - after].to_owned() })
}

#[cfg(test)]
mod tests;
