//! What is written after `:`, `/` and `?`, and the file with the user's own keys.

use super::keys::{Act, Cmd, Key, Op, Target, read};
use super::motion::{end, first_text, line, next, number, object};
use super::{Ask, Effect, Mapping, Mode, Page, Search, Vim, difference};
use crate::commands::{Command, of_obsidian};
use regex::{Regex, RegexBuilder};
use std::ops::Range;

/// Earlier lines that are kept to be used again.
const KEPT: usize = 100;

/// Reads something to look for. Upper and lower case are the same unless there is an upper case
/// letter in it.
pub fn pattern(text: &str) -> Result<Regex, regex::Error> {
    let mut source = String::new();
    let mut same = None;
    let mut upper = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            upper |= c.is_uppercase();
            source.push(c);
            continue;
        }
        match chars.next() {
            Some('<' | '>') => source.push_str(r"\b"),
            Some('c') => same = Some(true),
            Some('C') => same = Some(false),
            Some('v') => {}
            Some('/') => source.push('/'),
            Some(c) => source.extend(['\\', c]),
            None => source.push_str(r"\\"),
        }
    }
    let build = |source: &str| RegexBuilder::new(source).multi_line(true).case_insensitive(same.unwrap_or(!upper)).build();
    // `[[` and `(` are looked for as they are.
    build(&source).or_else(|_| build(&regex::escape(text)))
}

/// Reads up to a sign that is not escaped, and leaves what follows.
fn part<'a>(rest: &mut &'a str, sign: char) -> &'a str {
    let mut escaped = false;
    for (i, c) in rest.char_indices() {
        if c == sign && !escaped {
            let found = &rest[..i];
            *rest = &rest[i + c.len_utf8()..];
            return found;
        }
        escaped = c == '\\' && !escaped;
    }
    std::mem::take(rest)
}

/// What takes the place of a match.
fn filled(template: &str, found: &regex::Captures) -> String {
    let mut new = String::new();
    let group = |c: char| found.get(c as usize - '0' as usize).map_or("", |g| g.as_str());
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '&' => new.push_str(&found[0]),
            '$' if chars.peek().is_some_and(char::is_ascii_digit) => new.push_str(group(chars.next().unwrap())),
            '\\' => match chars.next() {
                Some(c @ '0'..='9') => new.push_str(group(c)),
                Some('n' | 'r') => new.push('\n'),
                Some('t') => new.push('\t'),
                Some(c) => new.push(c),
                None => new.push('\\'),
            },
            c => new.push(c),
        }
    }
    new
}

impl Vim {
    pub(super) fn ask_key(&mut self, key: Key, text: &mut String, page: &Page) {
        let Some(ask) = &mut self.ask else { return };
        let kind = ask.kind;
        match key {
            Key::Char(c) => ask.text.push(c),
            Key::Typed(_, new) => ask.text.push_str(&new),
            Key::Back | Key::Ctrl('h') if ask.text.is_empty() => self.ask = None,
            Key::Back | Key::Ctrl('h') => _ = ask.text.pop(),
            Key::Ctrl('u') => ask.text.clear(),
            Key::Ctrl('w') => {
                let kept = ask.text.trim_end().trim_end_matches(|c: char| !c.is_whitespace()).len();
                ask.text.truncate(kept);
            }
            Key::Up | Key::Down => {
                let all = self.asked.get(&kind).map_or(&[][..], Vec::as_slice);
                ask.earlier = if key == Key::Up { (ask.earlier + 1).min(all.len()) } else { ask.earlier.saturating_sub(1) };
                ask.text = if ask.earlier == 0 { String::new() } else { all[all.len() - ask.earlier].clone() };
            }
            Key::Escape | Key::Ctrl('c' | '[') => {
                self.ask = None;
                self.effects.push(Effect::Show(self.at));
            }
            Key::Enter => {
                let Some(Ask { text: asked, .. }) = self.ask.take() else { return };
                if !asked.is_empty() {
                    let all = self.asked.entry(kind).or_default();
                    all.retain(|a| *a != asked);
                    all.push(asked.clone());
                    if all.len() > KEPT {
                        all.remove(0);
                    }
                }
                if kind == ':' {
                    self.settle(text);
                    self.run_line(&asked, text, page);
                    self.settle(text);
                    self.rest(text);
                } else {
                    self.search(asked, kind == '?', text);
                }
                return;
            }
            _ => {}
        }
        // The first match is shown while one is still writing.
        if kind != ':' && let Some(ask) = self.ask.as_ref().filter(|a| !a.text.is_empty()) && let Ok(regex) = pattern(&ask.text) {
            let from = self.at;
            let mut all = regex.find_iter(text).filter(|m| !m.is_empty()).map(|m| m.start());
            let first = if kind == '/' {
                let first = all.next();
                first.filter(|f| *f > from).or_else(|| all.find(|m| *m > from)).or(first)
            } else {
                let all: Vec<usize> = all.collect();
                all.iter().rev().find(|m| **m < from).or(all.last()).copied()
            };
            if let Some(at) = first {
                self.effects.push(Effect::Show(at));
            }
        }
    }

    fn search(&mut self, source: String, back: bool, text: &str) {
        if source.is_empty() {
            let Some(search) = &mut self.search else { return };
            search.back = back;
        } else {
            match pattern(&source) {
                Ok(regex) => self.search = Some(Search { regex, source, back }),
                Err(e) => return self.effects.push(Effect::Say(e.to_string())),
            }
        }
        self.lit = true;
        let at = self.at;
        if let Some(to) = self.look_for(text, at, back, 1) {
            self.note().marks.insert('\'', at);
            self.at = to;
            self.effects.push(Effect::Show(to));
        }
    }

    /// Takes the keys and settings from a file like `.obsidian.vimrc`, and returns the lines that
    /// mean nothing here.
    pub fn configure(&mut self, file: &str) -> Vec<String> {
        self.mappings.clear();
        self.names.clear();
        self.waiting.clear();
        self.clipboard = false;
        self.leader = "\\".into();
        let mut unknown = Vec::new();
        for line in file.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('"')) {
            if !self.set_up(line.trim_start_matches(':')) {
                unknown.push(line.to_owned());
            }
        }
        unknown
    }

    /// A line that only changes how Vim's keys work. Returns whether it was one.
    fn set_up(&mut self, line: &str) -> bool {
        let (name, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim_start();
        let (modes, kind) = match name.strip_suffix("map") {
            Some(before) => {
                let (modes, before) = match before.chars().next() {
                    Some('n') if before != "nore" && before != "noun" => ("n", &before[1..]),
                    Some('v' | 'x') => ("v", &before[1..]),
                    Some('o') => ("o", &before[1..]),
                    Some('i') => ("i", &before[1..]),
                    _ => ("nvo", before),
                };
                (modes, before)
            }
            None => ("", "other"),
        };
        let keys = |this: &Self, text: &str| {
            let mut all = String::new();
            let mut rest = text;
            while let Some(i) = rest.to_ascii_lowercase().find("<leader>") {
                all.push_str(&rest[..i]);
                all.push_str(&this.leader);
                rest = &rest[i + 8..];
            }
            read(&(all + rest))
        };
        match kind {
            "" | "nore" => {
                let Some((from, to)) = rest.split_once(char::is_whitespace) else { return false };
                let from = keys(self, from);
                let to = to.trim();
                let to = if to.eq_ignore_ascii_case("<nop>") { Vec::new() } else { keys(self, to) };
                self.mappings.retain(|m| m.from != from || !modes.contains(m.modes));
                // The newest one counts, also where an older one is for more modes.
                self.mappings.insert(0, Mapping { modes, from, to, again: kind.is_empty() });
                true
            }
            "un" => {
                let from = keys(self, rest);
                self.mappings.retain(|m| m.from != from || !modes.contains(m.modes));
                true
            }
            _ => match name {
                "exmap" => {
                    let Some((name, line)) = rest.split_once(char::is_whitespace) else { return false };
                    self.names.insert(name.to_owned(), line.trim().trim_start_matches(':').to_owned());
                    true
                }
                "let" => {
                    let Some((_, value)) = rest.split_once('=').filter(|(n, _)| matches!(n.trim(), "mapleader" | "g:mapleader")) else { return false };
                    let value = value.trim().trim_matches(['"', '\'']);
                    self.leader = if value.eq_ignore_ascii_case(r"\<space>") || value.eq_ignore_ascii_case("<space>") { " ".into() } else { value.replace(r"\\", r"\") };
                    true
                }
                "set" | "se" => {
                    let mut known = true;
                    for option in rest.split_whitespace() {
                        match option {
                            "nu" | "number" => self.numbers = Some(self.numbers.unwrap_or(false)),
                            "rnu" | "relativenumber" => self.numbers = Some(true),
                            "nonu" | "nonumber" => self.numbers = None,
                            "nornu" | "norelativenumber" => self.numbers = self.numbers.map(|_| false),
                            // These are always so.
                            "ignorecase" | "ic" | "smartcase" | "scs" | "hlsearch" | "hls" | "incsearch" | "is" | "wrapscan" | "ws" | "wrap" | "tabstop=4" | "autoindent" | "ai" => {}
                            "nohlsearch" | "nohls" => self.lit = false,
                            _ => match option.split_once('=') {
                                Some(("clipboard" | "cb", value)) => self.clipboard = value.contains("unnamed"),
                                _ => known = false,
                            },
                        }
                    }
                    known
                }
                _ => false,
            },
        }
    }

    /// A line, counted from one, as it is written in front of a command.
    fn address(&mut self, rest: &mut &str, text: &str) -> Option<usize> {
        let digits = |t: &str| t.bytes().take_while(u8::is_ascii_digit).count();
        let here = number(text, self.at) + 1;
        let mut n = match rest.chars().next()? {
            '.' => {
                *rest = &rest[1..];
                here
            }
            '$' => {
                *rest = &rest[1..];
                text.matches('\n').count() + 1
            }
            '\'' => {
                let name = rest[1..].chars().next()?;
                *rest = &rest[1 + name.len_utf8()..];
                let at = *self.note().marks.get(&name)?;
                number(text, at.min(text.len())) + 1
            }
            sign @ ('/' | '?') => {
                *rest = &rest[1..];
                let regex = pattern(part(rest, sign)).ok()?;
                let from = self.at;
                let all: Vec<usize> = regex.find_iter(text).map(|m| m.start()).collect();
                let found = if sign == '/' { all.iter().find(|m| **m > end(text, from)).or(all.first()) } else { all.iter().rev().find(|m| **m < from).or(all.last()) };
                number(text, *found?) + 1
            }
            '0'..='9' => {
                let len = digits(rest);
                let n = rest[..len].parse().ok()?;
                *rest = &rest[len..];
                n
            }
            '+' | '-' => here,
            _ => return None,
        };
        while let Some(sign @ ('+' | '-')) = rest.chars().next() {
            *rest = &rest[1..];
            let len = digits(rest);
            let by: usize = if len == 0 { 1 } else { rest[..len].parse().ok()? };
            *rest = &rest[len..];
            n = if sign == '+' { n.saturating_add(by) } else { n.saturating_sub(by) };
        }
        Some(n)
    }

    /// The lines that a command is for, counted from zero.
    fn lines(&mut self, rest: &mut &str, text: &str) -> Option<Range<usize>> {
        let most = text.matches('\n').count() + 1;
        if let Some(after) = rest.strip_prefix('%') {
            *rest = after;
            return Some(0..most);
        }
        let mut a = self.address(rest, text);
        if a.is_none() && rest.starts_with(',') {
            a = Some(number(text, self.at) + 1);
        }
        let a = a?;
        let b = if let Some(after) = rest.strip_prefix(',') {
            *rest = after;
            self.address(rest, text).unwrap_or(number(text, self.at) + 1)
        } else {
            a
        };
        let (a, b) = (a.min(b).clamp(1, most), a.max(b).clamp(1, most));
        Some(a - 1..b)
    }

    pub(super) fn run_line(&mut self, asked: &str, text: &mut String, page: &Page) {
        self.steps += 1;
        if self.steps > super::MOST {
            return;
        }
        let repeat = self.repeat.clone();
        let (before, steps) = (text.clone(), self.note().undo.len());
        let known = self.line(asked.trim_start_matches([':', ' ']).trim_end(), text, page);
        // All of it is one change.
        if self.mode != Mode::Insert && self.note().undo.len() > steps + 1 {
            self.settle(text);
            let note = self.note();
            note.undo.truncate(steps);
            note.undo.extend(difference(&before, text));
        }
        self.repeat = repeat;
        if known.is_none() {
            self.effects.push(Effect::Say(format!("Not a command: {asked}")));
        }
    }

    fn line(&mut self, asked: &str, text: &mut String, page: &Page) -> Option<()> {
        let mut rest = asked;
        let selected = asked.starts_with("'<,'>");
        let lines = self.lines(&mut rest, text);
        let rest = rest.trim_start();
        let flat = Page { path: page.path, hidden: &[], seen: page.seen.clone(), lines: page.lines, row: page.row };
        let len = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
        let (name, args) = if len == 0 { rest.split_at(rest.chars().next().map_or(0, char::len_utf8)) } else { rest.split_at(len) };
        let args = args.trim_start_matches('!').trim();
        let here = number(text, self.at);
        let range = lines.clone().unwrap_or(here..here + 1);
        let count = range.len();
        let run = |this: &mut Self, command| this.effects.push(Effect::Run(command));
        match name {
            "" => {
                let to = lines?.end - 1;
                let at = self.at;
                self.note().marks.insert('\'', at);
                self.at = first_text(text, line(text, to));
            }
            "s" | "substitute" => self.substitute(&range, args, text),
            "g" | "global" | "v" | "vglobal" => {
                let sign = args.chars().next()?;
                let mut args = &args[sign.len_utf8()..];
                let regex = pattern(part(&mut args, sign)).ok()?;
                let without = name.starts_with('v') || rest[len..].starts_with('!');
                let range = lines.unwrap_or(0..text.matches('\n').count() + 1);
                let mut at = line(text, range.start);
                let mut found = Vec::new();
                for _ in range {
                    if regex.is_match(&text[at..end(text, at)]) != without {
                        found.push(at);
                    }
                    at = end(text, at) + 1;
                }
                // How the changes for the lines before moved the ones after them.
                let mut done: Vec<(usize, isize)> = Vec::new();
                for at in found {
                    let now = done.iter().fold(at as isize, |at, (from, by)| if at >= *from as isize { at + by } else { at });
                    self.at = text.floor_char_boundary(usize::try_from(now).unwrap_or(0).min(text.len()));
                    let old = text.clone();
                    self.line(args, text, page)?;
                    if let Some(change) = difference(&old, text) {
                        done.push((change.at, change.new.len() as isize - change.old.len() as isize));
                    }
                }
            }
            "norm" | "normal" => {
                let own = rest[len..].starts_with('!');
                let keys = read(args);
                let mut n = range.start;
                let mut left = count;
                while left > 0 {
                    let total = text.matches('\n').count();
                    if lines.is_some() {
                        self.at = line(text, n);
                    }
                    for key in &keys {
                        if own { self.raw(key.clone(), text, &flat) } else { self.mapped(key.clone(), text, &flat) }
                    }
                    self.pending.clear();
                    self.waiting.clear();
                    self.ask = None;
                    if self.mode != Mode::Normal {
                        self.raw(Key::Escape, text, &flat);
                    }
                    // Lines that came or went move the next one.
                    n = (n + 1 + text.matches('\n').count()).saturating_sub(total);
                    left -= 1;
                }
            }
            "d" | "delete" | "y" | "yank" | ">" | "<" => {
                self.at = line(text, range.start);
                let op = match name {
                    ">" => Op::Right,
                    "<" => Op::Left,
                    n if n.starts_with('d') => Op::Delete,
                    _ => Op::Yank,
                };
                self.act(Cmd { count: Some(count), register: args.chars().next(), act: Act::Operate(op, Target::Lines) }, text, &flat);
            }
            "j" | "join" => {
                self.at = line(text, range.start);
                self.act(Cmd { count: Some(count), register: None, act: Act::Join(true) }, text, &flat);
            }
            "m" | "move" | "t" | "co" | "copy" => {
                let to = self.address(&mut &*args, text)?.min(text.matches('\n').count() + 1);
                let mut all: Vec<&str> = text.split('\n').collect();
                let taken: Vec<&str> = all[range.clone()].to_vec();
                let mut to = to;
                if name.starts_with('m') {
                    if to > range.start && to < range.end {
                        return Some(());
                    }
                    all.drain(range.clone());
                    if to >= range.end {
                        to -= count;
                    }
                }
                all.splice(to..to, taken);
                let new = all.join("\n");
                *text = new;
                self.at = first_text(text, line(text, to + count - 1));
            }
            "sort" => {
                let range = lines.unwrap_or(0..text.matches('\n').count() + 1);
                let mut all: Vec<&str> = text.split('\n').collect();
                let part = &mut all[range.clone()];
                let mut options = args.split_whitespace().flat_map(str::chars);
                let has = |c: char| args.contains(c);
                if options.any(|c| !matches!(c, 'n' | 'i' | 'u' | 'r')) {
                    return None;
                }
                if has('n') {
                    let first = |l: &str| l.find(|c: char| c.is_ascii_digit()).and_then(|i| l[i..].split(|c: char| !c.is_ascii_digit()).next()?.parse::<u64>().ok());
                    part.sort_by_key(|l| first(l));
                } else if has('i') {
                    part.sort_by_key(|l| l.to_lowercase());
                } else {
                    part.sort_unstable();
                }
                if rest[len..].starts_with('!') || has('r') {
                    part.reverse();
                }
                let mut sorted = part.to_vec();
                if has('u') {
                    sorted.dedup();
                }
                all.splice(range, sorted);
                *text = all.join("\n");
            }
            "u" | "undo" => self.undo(text, false),
            "red" | "redo" => self.undo(text, true),
            "k" | "mark" => {
                let at = line(text, range.end - 1);
                self.note().marks.insert(args.chars().next()?, at);
            }
            "noh" | "nohl" | "nohlsearch" => self.lit = false,
            "surround" => {
                let (a, b) = args.split_once(char::is_whitespace)?;
                let range = match self.note().visual.filter(|_| selected) {
                    Some((_, a, b)) => a.min(b)..next(text, a.max(b).min(text.len())),
                    None => object(text, self.at, 'w', false, 1)?.0,
                };
                text.insert_str(range.end, b.trim());
                text.insert_str(range.start, a);
                self.at = range.start + a.len();
            }
            "w" | "write" | "up" | "update" => run(self, Command::Save),
            "q" | "quit" | "close" | "bd" | "bdelete" | "tabc" | "tabclose" => run(self, Command::Close),
            "wq" | "x" | "xit" => {
                run(self, Command::Save);
                run(self, Command::Close);
            }
            "e" | "edit" | "tabe" | "tabedit" | "tabnew" | "find" | "fin" if !args.is_empty() => self.effects.push(Effect::Open(args.to_owned())),
            "enew" | "new" | "tabnew" | "tabe" | "tabedit" => run(self, Command::NewNote),
            "vs" | "vsplit" | "vsp" | "sp" | "split" => run(self, Command::Split),
            "tabn" | "tabnext" | "bn" | "bnext" => run(self, Command::NextTab),
            "tabp" | "tabprevious" | "bp" | "bprevious" | "bN" => run(self, Command::PreviousTab),
            "obcommand" => match of_obsidian(args) {
                Some(command) => run(self, command),
                None => self.effects.push(Effect::Say(format!("Vellum has no command {args}"))),
            },
            _ => {
                if let Some(line) = self.names.get(name).cloned() {
                    self.steps += 1;
                    if self.steps > super::MOST {
                        return None;
                    }
                    let line = if selected { format!("'<,'>{line}") } else { line };
                    return self.line(&line, text, page);
                }
                if !self.set_up(rest) {
                    return None;
                }
            }
        }
        Some(())
    }

    fn substitute(&mut self, range: &Range<usize>, args: &str, text: &mut String) {
        let mut flags = "";
        if let Some(sign) = args.chars().next().filter(|c| !c.is_alphanumeric() && !c.is_whitespace()) {
            let mut rest = &args[sign.len_utf8()..];
            let source = part(&mut rest, sign);
            let new = part(&mut rest, sign).to_owned();
            flags = rest.trim();
            let source = if source.is_empty() { self.search.as_ref().map_or(String::new(), |s| s.source.clone()) } else { source.to_owned() };
            let source = if flags.contains('i') { format!(r"\c{source}") } else if flags.contains('I') { format!(r"\C{source}") } else { source };
            let Ok(regex) = pattern(&source) else { return };
            self.search = Some(Search { regex: regex.clone(), source, back: false });
            self.substitution = Some((regex, new));
        }
        if let Some(c) = flags.chars().find(|c| !matches!(c, 'g' | 'i' | 'I' | 'e')) {
            return self.effects.push(Effect::Say(format!("Replacing does not know the letter {c}")));
        }
        let Some((regex, template)) = self.substitution.clone() else { return };
        let all = flags.contains('g');
        let (from, to) = (line(text, range.start), end(text, line(text, range.end - 1)));
        let mut times = 0;
        let mut last = None;
        let mut change = |piece: &str, before: usize| {
            regex.replacen(piece, usize::from(!all), |found: &regex::Captures| {
                times += 1;
                last = Some(before + found.get(0).unwrap().start());
                filled(&template, found)
            }).into_owned()
        };
        let new = if regex.as_str().contains(r"\n") {
            change(&text[from..to], from)
        } else {
            let mut new = String::with_capacity(to - from);
            for (i, piece) in text[from..to].split('\n').enumerate() {
                if i > 0 {
                    new.push('\n');
                }
                let before = from + new.len();
                new.push_str(&change(piece, before));
            }
            new
        };
        text.replace_range(from..to, &new);
        match last {
            Some(at) => {
                self.at = first_text(text, text.floor_char_boundary(at.min(text.len())));
                if times > 1 {
                    self.effects.push(Effect::Say(format!("{times} places changed")));
                }
            }
            None => self.effects.push(Effect::Say("Not found".into())),
        }
    }
}
