//! Tasks from the whole vault: their dates and priorities, lists of them, and repeating ones.
//!
//! The signs in the text (`📅 2026-03-14`) and the language of queries are those that people
//! with a `tasks` block in their notes already use.

use crate::index::Index;
use crate::parse::tag_ranges;
use crate::search::tag_within;
use jiff::civil::{Date, Weekday};
use jiff::{Span, ToSpan};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

/// A task as it is in a note.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub done: bool,
    /// The rest of the line after `[ ]`.
    pub text: String,
    /// Where the `[ ]` starts in the file.
    pub offset: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Due,
    Scheduled,
    Start,
    Done,
    Created,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub entry: usize,
    pub done: bool,
    pub offset: usize,
    /// The whole text, to find it again before it is changed.
    pub raw: String,
    /// What is to be done, without dates and other signs.
    pub text: String,
    pub dates: Vec<(When, Date)>,
    /// From 0 for lowest over 2 for normal to 5 for highest.
    pub priority: u8,
    pub repeats: Option<String>,
    pub heading: String,
}

const DATES: [(&str, When); 9] = [
    ("📅", When::Due),
    ("📆", When::Due),
    ("🗓", When::Due),
    ("⏳", When::Scheduled),
    ("⌛", When::Scheduled),
    ("🛫", When::Start),
    ("✅", When::Done),
    ("➕", When::Created),
    ("❌", When::Cancelled),
];
const LEVELS: [(&str, u8); 5] = [("🔺", 5), ("⏫", 4), ("🔼", 3), ("🔽", 1), ("⏬", 0)];
const REPEAT: &str = "🔁";
/// What a task is called, and what it waits for. Not shown.
const NAMES: [&str; 3] = ["🆔", "⛔", "🏁"];
const SELECTOR: char = '\u{fe0f}';

fn sign(text: &str) -> Option<&'static str> {
    let all = DATES.iter().map(|d| d.0).chain(LEVELS.iter().map(|l| l.0)).chain([REPEAT]).chain(NAMES);
    all.into_iter().find(|s| text.starts_with(s))
}

impl Task {
    fn read(entry: usize, item: &Item, heading: &str) -> Task {
        let raw = item.text.as_str();
        let mut t = Task { entry, done: item.done, offset: item.offset as usize, raw: raw.to_owned(), text: String::new(), dates: Vec::new(), priority: 2, repeats: None, heading: heading.to_owned() };
        let mut rest = raw;
        while let Some(c) = rest.chars().next() {
            let Some(s) = sign(rest) else {
                t.text.push(c);
                rest = &rest[c.len_utf8()..];
                continue;
            };
            let after = rest[s.len()..].trim_start_matches(SELECTOR).trim_start();
            let word = after.split_whitespace().next().unwrap_or("");
            if let Some((_, when)) = DATES.iter().find(|d| d.0 == s) {
                match word.parse::<Date>() {
                    Ok(date) => {
                        t.dates.push((*when, date));
                        rest = &after[word.len()..];
                    }
                    // Without a date it is just a part of the text.
                    Err(_) => {
                        t.text.push_str(s);
                        rest = &rest[s.len()..];
                    }
                }
            } else if let Some((_, level)) = LEVELS.iter().find(|l| l.0 == s) {
                t.priority = *level;
                rest = after;
            } else if s == REPEAT {
                let end = after.char_indices().find(|(i, c)| *c == '#' || sign(&after[*i..]).is_some()).map_or(after.len(), |(i, _)| i);
                t.repeats = Some(after[..end].trim().to_owned());
                rest = &after[end..];
            } else {
                rest = &after[word.len()..];
            }
        }
        t.text = t.text.split_whitespace().collect::<Vec<_>>().join(" ");
        t
    }

    pub fn date(&self, when: When) -> Option<Date> {
        self.dates.iter().find(|d| d.0 == when).map(|d| d.1)
    }

    /// The first day on which something is to be done about it.
    fn happens(&self) -> Option<Date> {
        [When::Due, When::Scheduled, When::Start].into_iter().filter_map(|w| self.date(w)).min()
    }

    pub fn tags(&self) -> impl Iterator<Item = &str> {
        tag_ranges(&self.text, 0..self.text.len()).map(|r| &self.text[r.start + 1..r.end])
    }
}

/// Every task in the vault, by path and place.
pub fn all(index: &Index) -> Vec<Task> {
    let notes = index.entries.iter().enumerate().filter_map(|(i, e)| Some((i, e.note.as_ref()?)));
    notes
        .flat_map(|(i, note)| {
            note.tasks.iter().map(move |t| {
                let heading = note.headings.iter().rev().find(|h| h.offset < t.offset).map_or("", |h| &h.text);
                Task::read(i, t, heading)
            })
        })
        .collect()
}

/// A line with a task, checked or unchecked: with the day it was done, and with the next one
/// above it if it repeats. `None` if there is no task in it.
pub fn check(line: &str, today: Date) -> Option<String> {
    let open = line.find('[')?;
    let state = line[open + 1..].chars().next()?;
    let after = open + 1 + state.len_utf8();
    if !line[after..].starts_with("] ") {
        return None;
    }
    let raw = &line[after + 2..];
    let task = Task::read(0, &Item { done: state != ' ', text: raw.to_owned(), offset: 0 }, "");
    if state != ' ' {
        let mut text = raw.to_owned();
        if let (Some(at), Some(day)) = (text.find("✅"), task.date(When::Done)) {
            let end = text[at..].find(&day.to_string()).map_or(at, |i| at + i + day.to_string().len());
            text.replace_range(at..end, "");
        }
        return Some(format!("{}[ ] {}", &line[..open], text.trim_end()));
    }
    // Plain check lists stay as they are.
    let known = !task.dates.is_empty() || task.repeats.is_some() || task.priority != 2;
    let done = if known { format!("{}[x] {} ✅ {today}", &line[..open], raw.trim_end()) } else { format!("{}[x] {raw}", &line[..open]) };
    let next = task.repeats.as_deref().and_then(|rule| {
        let (rule, from_today) = match rule.strip_suffix("when done") {
            Some(rule) => (rule.trim(), true),
            None => (rule, false),
        };
        let base = task.date(When::Due).or(task.date(When::Scheduled)).or(task.date(When::Start));
        let from = if from_today { today } else { base.unwrap_or(today) };
        let to = repeat(rule, from)?;
        let by = base.unwrap_or(from).until(to).ok()?;
        let mut text = raw.to_owned();
        for (sign, when) in DATES {
            if matches!(when, When::Due | When::Scheduled | When::Start)
                && let Some(old) = task.date(when)
                && let Some(at) = text.find(sign)
                && let Some(i) = text[at..].find(&old.to_string())
            {
                let old = at + i..at + i + old.to_string().len();
                text.replace_range(old, &task.date(when)?.checked_add(by).ok()?.to_string());
            }
        }
        Some(format!("{}[ ] {}", &line[..open], text.trim_end()))
    });
    Some(next.map_or(done.clone(), |next| format!("{next}\n{done}")))
}

const DAYS: [(&str, Weekday); 7] = [
    ("monday", Weekday::Monday),
    ("tuesday", Weekday::Tuesday),
    ("wednesday", Weekday::Wednesday),
    ("thursday", Weekday::Thursday),
    ("friday", Weekday::Friday),
    ("saturday", Weekday::Saturday),
    ("sunday", Weekday::Sunday),
];

fn weekday(word: &str) -> Option<Weekday> {
    let word = word.trim_end_matches('s');
    DAYS.iter().find(|d| d.0 == word || (word.len() >= 3 && d.0.starts_with(word))).map(|d| d.1)
}

fn unit(word: &str, n: i64) -> Option<Span> {
    Some(match word.trim_end_matches('s') {
        "day" => Span::new().try_days(n).ok()?,
        "week" => Span::new().try_weeks(n).ok()?,
        "month" => Span::new().try_months(n).ok()?,
        "year" => Span::new().try_years(n).ok()?,
        _ => return None,
    })
}

/// The next day after `from` that a rule such as `every 2 weeks` or `every month on the 1st` gives.
fn repeat(rule: &str, from: Date) -> Option<Date> {
    let rule = rule.to_lowercase();
    let rest = rule.trim().strip_prefix("every ")?.trim();
    let (step, on) = rest.split_once(" on ").map_or((rest, None), |(a, b)| (a.trim(), Some(b.trim())));
    let days = |text: &str| text.split([',', ' ']).filter(|w| !w.is_empty() && *w != "and").map(weekday).collect::<Option<Vec<_>>>();
    let first = |wanted: &[Weekday], from: Date| (1..=7).filter_map(|n| from.checked_add(n.days()).ok()).find(|d| wanted.contains(&d.weekday()));
    if step == "weekday" {
        return first(&[Weekday::Monday, Weekday::Tuesday, Weekday::Wednesday, Weekday::Thursday, Weekday::Friday], from);
    }
    if on.is_none() && let Some(wanted) = days(step) {
        return first(&wanted, from);
    }
    let mut words = step.split_whitespace();
    let word = words.next()?;
    let (n, name) = match word.parse::<i64>() {
        Ok(n) => (n, words.next()?),
        Err(_) if word == "other" => (2, words.next()?),
        Err(_) => (1, word),
    };
    if n < 1 || words.next().is_some() {
        return None;
    }
    let next = from.checked_add(unit(name, n)?).ok()?;
    let Some(on) = on else { return Some(next) };
    match name.trim_end_matches('s') {
        "week" => {
            let wanted = days(on)?;
            let near = first(&wanted, from)?;
            // Later in the same week, or in the week that is `n` weeks on.
            if n == 1 || near.weekday().to_monday_zero_offset() > from.weekday().to_monday_zero_offset() {
                return Some(near);
            }
            near.checked_add(((n - 1) * 7).days()).ok()
        }
        "month" => {
            let on = on.trim_start_matches("the ").trim();
            let within = |month: Date| -> Option<Date> {
                if on == "last" || on == "last day" {
                    return Some(month.last_of_month());
                }
                let day: i8 = on.trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse().ok()?;
                (1..=31).contains(&day).then(|| Date::new(month.year(), month.month(), day.min(month.days_in_month())).ok())?
            };
            within(from).filter(|d| *d > from && n == 1).or_else(|| within(from.first_of_month().checked_add(unit("month", n)?).ok()?))
        }
        _ => None,
    }
}

/// What a query is about.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Key {
    Date(When),
    Happens,
    Priority,
    Status,
    Path,
    Folder,
    Root,
    File,
    Heading,
    Text,
    Tags,
    Repeats,
}

enum Test {
    All(Vec<Test>),
    Any(Vec<Test>),
    Not(Box<Test>),
    Done(bool),
    /// On which side of these days: before, inside or after.
    Day(Key, [bool; 3], (Date, Date)),
    Has(Key),
    Contains(Key, String),
    Priority([bool; 3], u8),
}

#[derive(Default)]
pub struct Query {
    test: Vec<Test>,
    sort: Vec<(Key, bool)>,
    group: Vec<(Key, bool)>,
    limit: Option<usize>,
}

pub struct Group {
    /// Empty if the query does not make groups.
    pub name: String,
    pub tasks: Vec<Task>,
}

pub struct Answer {
    pub groups: Vec<Group>,
    /// How many there are, of which a limit may hide some.
    pub total: usize,
}

fn key(name: &str) -> Option<Key> {
    Some(match name {
        "due" => Key::Date(When::Due),
        "scheduled" => Key::Date(When::Scheduled),
        "start" | "starts" => Key::Date(When::Start),
        "done" => Key::Date(When::Done),
        "created" => Key::Date(When::Created),
        "cancelled" => Key::Date(When::Cancelled),
        "happens" => Key::Happens,
        "priority" => Key::Priority,
        "status" | "status.type" | "status.name" => Key::Status,
        "path" => Key::Path,
        "folder" => Key::Folder,
        "root" => Key::Root,
        "filename" | "backlink" => Key::File,
        "heading" => Key::Heading,
        "description" => Key::Text,
        "tag" | "tags" => Key::Tags,
        "recurring" | "recurrence" => Key::Repeats,
        _ => return None,
    })
}

fn level(name: &str) -> Option<u8> {
    ["lowest", "low", "none", "medium", "high", "highest"].iter().position(|l| *l == name || (name == "normal" && *l == "none")).map(|n| n as u8)
}

/// The first and last of the days that words such as `today`, `next week` or `2026-03-14` mean.
pub(crate) fn period(text: &str, today: Date) -> Option<(Date, Date)> {
    let text = text.trim().to_lowercase();
    let words: Vec<&str> = text.split_whitespace().collect();
    let shifted = |n: i64, name: &str| today.checked_add(unit(name, n)?).ok();
    let one = |d: Date| Some((d, d));
    match words[..] {
        ["today"] => one(today),
        ["tomorrow"] => one(shifted(1, "day")?),
        ["yesterday"] => one(shifted(-1, "day")?),
        ["in", n, name] => one(shifted(if n == "a" { 1 } else { n.parse().ok()? }, name)?),
        [n, name, "ago"] => one(shifted(-if n == "a" { 1 } else { n.parse().ok()? }, name)?),
        [side @ ("this" | "next" | "last"), name] => {
            let n = match side {
                "this" => 0,
                "next" => 1,
                _ => -1,
            };
            if let Some(day) = weekday(name) {
                let step = if n < 0 { -1 } else { 1 };
                return one((i64::from(n == 0)..=7).filter_map(|i| shifted((if n == 0 { i - 1 } else { i }) * step, "day")).find(|d| d.weekday() == day && (n == 0 || *d != today))?);
            }
            let day = shifted(n, name)?;
            match name {
                "week" => {
                    let monday = day.checked_add((-i64::from(day.weekday().to_monday_zero_offset())).days()).ok()?;
                    Some((monday, monday.checked_add(6.days()).ok()?))
                }
                "month" => Some((day.first_of_month(), day.last_of_month())),
                "year" => Some((Date::new(day.year(), 1, 1).ok()?, Date::new(day.year(), 12, 31).ok()?)),
                _ => None,
            }
        }
        [a, b] => Some((a.parse().ok()?, b.parse().ok()?)),
        [day] => match day.parse() {
            Ok(day) => one(day),
            Err(_) => one((1..=7).filter_map(|n| shifted(n, "day")).find(|d| weekday(day) == Some(d.weekday()))?),
        },
        _ => None,
    }
}

impl Test {
    fn read(line: &str, today: Date) -> Result<Test, String> {
        let line = line.trim();
        let lower = line.to_lowercase();
        if line.starts_with('(') || lower.starts_with("not (") || lower.starts_with("not(") {
            return Test::combined(line, today);
        }
        let unknown = || format!("“{line}” is not something that can be asked for");
        let words: Vec<&str> = lower.split_whitespace().collect();
        match words[..] {
            ["done"] => return Ok(Test::Done(true)),
            ["not", "done"] => return Ok(Test::Done(false)),
            ["is", "recurring"] => return Ok(Test::Has(Key::Repeats)),
            ["is", "not", "recurring"] => return Ok(Test::Not(Box::new(Test::Has(Key::Repeats)))),
            ["exclude", "sub-items"] => return Ok(Test::All(Vec::new())),
            ["has", name, "date"] | ["has", name @ "tags"] | ["has", name @ "tag"] => return Ok(Test::Has(key(name).ok_or_else(unknown)?)),
            ["no", name, "date"] | ["no", name @ "tags"] | ["no", name @ "tag"] => return Ok(Test::Not(Box::new(Test::Has(key(name).ok_or_else(unknown)?)))),
            ["priority", "is", ref rest @ ..] => {
                let (sides, name) = match rest {
                    ["above", name] => ([false, false, true], name),
                    ["below", name] => ([true, false, false], name),
                    ["not", name] => ([true, false, true], name),
                    [name] => ([false, true, false], name),
                    _ => return Err(unknown()),
                };
                return Ok(Test::Priority(sides, level(name).ok_or_else(unknown)?));
            }
            ["filter", "by", "function", ..] => return Err("“filter by function” needs JavaScript, which is not supported here".into()),
            ["status.type", "is", ref rest @ ..] | ["status.name", "is", ref rest @ ..] => {
                let done = match rest {
                    ["done"] => true,
                    ["todo"] | ["not", "done"] => false,
                    _ => return Err(unknown()),
                };
                return Ok(Test::Done(done));
            }
            _ => {}
        }
        let (name, rest) = line.split_once(char::is_whitespace).ok_or_else(unknown)?;
        let (name, rest) = (key(&name.to_lowercase()).ok_or_else(unknown)?, rest.trim());
        let low = rest.to_lowercase();
        for (word, wanted) in [("includes ", true), ("include ", true), ("does not include ", false), ("do not include ", false)] {
            if low.starts_with(word) {
                let test = Test::Contains(name, rest[word.len()..].trim().to_lowercase());
                return Ok(if wanted { test } else { Test::Not(Box::new(test)) });
            }
        }
        if low.starts_with("regex") {
            return Err("patterns with “regex” are not supported here".into());
        }
        if !matches!(name, Key::Date(_) | Key::Happens) {
            return Err(unknown());
        }
        let sides = [
            ("on or before ", [true, true, false]),
            ("on or after ", [false, true, true]),
            ("before ", [true, false, false]),
            ("after ", [false, false, true]),
            ("on ", [false, true, false]),
            ("in ", [false, true, false]),
        ];
        let (sides, days) = sides.iter().find(|s| low.starts_with(s.0)).map_or(([false, true, false], &low[..]), |s| (s.1, &low[s.0.len()..]));
        // “in 3 days” is a day, and “in 2026-03-01 2026-03-31” a stretch of them.
        let days = period(days, today).or_else(|| period(&low, today)).ok_or_else(|| format!("“{days}” is not a date"))?;
        Ok(Test::Day(name, sides, days))
    }

    /// Conditions in brackets with `AND`, `OR` and `NOT` between them.
    fn combined(line: &str, today: Date) -> Result<Test, String> {
        let mut any = vec![Vec::new()];
        let mut rest = line.trim();
        loop {
            let mut not = false;
            while let Some(after) = rest.get(..3).filter(|w| w.eq_ignore_ascii_case("not")).map(|_| rest[3..].trim_start()) {
                (not, rest) = (!not, after);
            }
            let mut depth = 0usize;
            let end = rest.char_indices().find(|(_, c)| {
                match c {
                    '(' => depth += 1,
                    ')' => depth = depth.saturating_sub(1),
                    _ => {}
                }
                depth == 0
            });
            let (Some((end, ')')), true) = (end, rest.starts_with('(')) else { return Err(format!("the brackets in “{line}” do not fit together")) };
            let test = Test::read(&rest[1..end], today)?;
            any.last_mut().unwrap().push(if not { Test::Not(Box::new(test)) } else { test });
            rest = rest[end + 1..].trim_start();
            if rest.is_empty() {
                return Ok(Test::Any(any.into_iter().map(Test::All).collect()));
            }
            let (word, after) = rest.split_at(rest.find(|c: char| !c.is_alphabetic()).unwrap_or(rest.len()));
            match word.to_lowercase().as_str() {
                "and" => {}
                "or" => any.push(Vec::new()),
                _ => return Err(format!("there must be AND or OR between the brackets in “{line}”")),
            }
            rest = after.trim_start();
        }
    }

    fn fits(&self, t: &Task, index: &Index) -> bool {
        match self {
            Test::All(all) => all.iter().all(|f| f.fits(t, index)),
            Test::Any(all) => all.iter().any(|f| f.fits(t, index)),
            Test::Not(one) => !one.fits(t, index),
            Test::Done(done) => t.done == *done,
            Test::Day(key, sides, days) => {
                let on = |d: Date| sides[if d < days.0 { 0 } else if d > days.1 { 2 } else { 1 }];
                match key {
                    Key::Date(w) => match t.date(*w) {
                        Some(d) => on(d),
                        // What has no start can be begun at any time.
                        None => *w == When::Start,
                    },
                    _ => [When::Due, When::Scheduled, When::Start].into_iter().filter_map(|w| t.date(w)).any(on),
                }
            }
            Test::Has(key) => match key {
                Key::Date(w) => t.date(*w).is_some(),
                Key::Happens => t.happens().is_some(),
                Key::Repeats => t.repeats.is_some(),
                Key::Tags => t.tags().next().is_some(),
                _ => !names(t, *key, index).iter().all(String::is_empty),
            },
            Test::Contains(Key::Tags, tag) => {
                let tag = tag.trim_start_matches('#');
                t.tags().any(|x| x.to_lowercase().contains(tag) || tag_within(x, tag))
            }
            Test::Contains(Key::Path, text) => index.entries[t.entry].path.to_lowercase().contains(text),
            Test::Contains(key, text) => names(t, *key, index).iter().any(|n| n.to_lowercase().contains(text)),
            Test::Priority(sides, level) => sides[match t.priority.cmp(level) {
                Ordering::Less => 0,
                Ordering::Equal => 1,
                Ordering::Greater => 2,
            }],
        }
    }
}

/// The names of the groups that a task is in.
fn names(t: &Task, key: Key, index: &Index) -> Vec<String> {
    let path = &index.entries[t.entry].path;
    let day = |d: Option<Date>, none: &str| d.map_or(none.to_owned(), |d| d.strftime("%Y-%m-%d %A").to_string());
    vec![match key {
        Key::Date(w) => {
            let name = match w {
                When::Due => "due",
                When::Scheduled => "scheduled",
                When::Start => "start",
                When::Done => "done",
                When::Created => "created",
                When::Cancelled => "cancelled",
            };
            day(t.date(w), &format!("No {name} date"))
        }
        Key::Happens => day(t.happens(), "No date"),
        Key::Priority => format!("{} priority", ["Lowest", "Low", "Normal", "Medium", "High", "Highest"][usize::from(t.priority)]),
        Key::Status => if t.done { "Done" } else { "To do" }.into(),
        Key::Path => path.trim_end_matches(".md").into(),
        Key::Folder => path.rsplit_once('/').map_or("/".into(), |p| format!("{}/", p.0)),
        Key::Root => path.split_once('/').map_or("/".into(), |p| format!("{}/", p.0)),
        Key::File => index.entries[t.entry].name().into(),
        Key::Heading => t.heading.clone(),
        Key::Text => t.text.clone(),
        Key::Repeats => if t.repeats.is_some() { "Repeating" } else { "Not repeating" }.into(),
        Key::Tags => {
            let all: Vec<String> = t.tags().map(|t| format!("#{t}")).collect();
            return if all.is_empty() { vec!["No tags".into()] } else { all };
        }
    }]
}

fn compare(a: &Task, b: &Task, key: Key, index: &Index) -> Ordering {
    // Those without a date come last.
    let days = |a: Option<Date>, b: Option<Date>| (a.is_none(), a).cmp(&(b.is_none(), b));
    match key {
        Key::Date(w) => days(a.date(w), b.date(w)),
        Key::Happens => days(a.happens(), b.happens()),
        Key::Priority => b.priority.cmp(&a.priority),
        Key::Status => a.done.cmp(&b.done),
        _ => names(a, key, index).iter().map(|n| n.to_lowercase()).cmp(names(b, key, index).iter().map(|n| n.to_lowercase())),
    }
}

impl Query {
    pub fn parse(source: &str, index: &Index, this: Option<usize>, today: Date) -> Result<Query, String> {
        let mut query = Query::default();
        for line in source.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let mut line = line.to_owned();
            if let Some(entry) = this.map(|i| &index.entries[i]).filter(|_| line.contains("{{")) {
                let folder = entry.path.rsplit_once('/').map_or("/".to_owned(), |p| format!("{}/", p.0));
                for (name, value) in [("path", entry.path.as_str()), ("folder", &folder), ("filename", entry.path.rsplit('/').next().unwrap_or("")), ("filenameWithoutExtension", entry.name())] {
                    line = line.replace(&format!("{{{{query.file.{name}}}}}"), value);
                }
            }
            let lower = line.to_lowercase();
            let words: Vec<&str> = lower.split_whitespace().collect();
            match words[..] {
                [what @ ("sort" | "group"), "by", name, ref rest @ ..] => {
                    if name == "function" {
                        return Err(format!("“{what} by function” needs JavaScript, which is not supported here"));
                    }
                    let key = key(name).ok_or_else(|| format!("tasks cannot be put in order by “{name}”"))?;
                    let list = if what == "sort" { &mut query.sort } else { &mut query.group };
                    list.push((key, rest.first() == Some(&"reverse")));
                }
                ["limit", ref rest @ ..] => {
                    let n = rest.iter().find_map(|w| w.parse().ok()).ok_or_else(|| format!("“{line}” has no number"))?;
                    query.limit = Some(n);
                }
                // What to leave out of a line. There is little in ours.
                ["hide" | "show" | "short" | "full" | "explain", ..] => {}
                _ => query.test.push(Test::read(&line, today)?),
            }
        }
        Ok(query)
    }

    /// `files` leaves out tasks from others.
    pub fn answer(&self, index: &Index, files: Option<&[usize]>) -> Answer {
        let mut found = all(index);
        found.retain(|t| files.is_none_or(|f| f.contains(&t.entry)) && self.test.iter().all(|f| f.fits(t, index)));
        let usual = [(Key::Status, false), (Key::Date(When::Due), false), (Key::Priority, false), (Key::Path, false)];
        let order = |a: &Task, b: &Task| {
            let all = self.sort.iter().chain(&usual).map(|(key, back)| if *back { compare(b, a, *key, index) } else { compare(a, b, *key, index) });
            all.fold(Ordering::Equal, Ordering::then)
        };
        found.sort_by(order);
        let total = found.len();
        found.truncate(self.limit.unwrap_or(usize::MAX));
        if self.group.is_empty() {
            return Answer { groups: vec![Group { name: String::new(), tasks: found }], total };
        }
        // Each level sorts the groups, the first one most of all.
        let mut groups: Vec<(Vec<String>, Vec<Task>)> = Vec::new();
        for t in found {
            let mut places = vec![Vec::new()];
            for (key, _) in &self.group {
                let names = names(&t, *key, index);
                places = places.into_iter().flat_map(|p: Vec<String>| names.iter().map(move |n| p.iter().cloned().chain([n.clone()]).collect())).collect();
            }
            for place in places {
                match groups.iter_mut().find(|g| g.0 == place) {
                    Some(g) => g.1.push(t.clone()),
                    None => groups.push((place, vec![t.clone()])),
                }
            }
        }
        groups.sort_by(|a, b| {
            let level = |(n, (key, back)): (usize, &(Key, bool))| {
                let by = if matches!(key, Key::Priority | Key::Date(_) | Key::Happens) { compare(&a.1[0], &b.1[0], *key, index) } else { a.0[n].to_lowercase().cmp(&b.0[n].to_lowercase()) };
                if *back { by.reverse() } else { by }
            };
            self.group.iter().enumerate().map(level).fold(Ordering::Equal, Ordering::then)
        });
        Answer { groups: groups.into_iter().map(|(name, tasks)| Group { name: name.iter().filter(|n| !n.is_empty()).cloned().collect::<Vec<_>>().join("  ›  "), tasks }).collect(), total }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn day(text: &str) -> Date {
        text.parse().unwrap()
    }

    const TODAY: &str = "2026-03-11"; // a Wednesday

    #[test]
    fn details_are_read_and_taken_out() {
        let item = Item { done: false, text: "Water #garden 🔼 plants 🔁 every 2 days 🛫 2026-03-01 📅️ 2026-03-14 #home 📅 soon".into(), offset: 9 };
        let t = Task::read(0, &item, "H");
        assert_eq!(t.text, "Water #garden plants #home 📅 soon");
        assert_eq!((t.priority, t.repeats.as_deref(), t.date(When::Due), t.date(When::Start)), (3, Some("every 2 days"), Some(day("2026-03-14")), Some(day("2026-03-01"))));
        assert_eq!(t.tags().collect::<Vec<_>>(), ["garden", "home"]);
    }

    #[test]
    fn checking() {
        let today = day(TODAY);
        let check = |l: &str| check(l, today);
        assert_eq!(check("- [ ] a").as_deref(), Some("- [x] a"));
        assert_eq!(check("\t- [x] a").as_deref(), Some("\t- [ ] a"));
        assert_eq!(check("- a"), None);
        assert_eq!(check("- [link](x)"), None);
        assert_eq!(check("- [ ] a 📅 2026-03-01").as_deref(), Some("- [x] a 📅 2026-03-01 ✅ 2026-03-11"));
        assert_eq!(check("- [x] a 📅 2026-03-01 ✅ 2026-03-11").as_deref(), Some("- [ ] a 📅 2026-03-01"));
        assert_eq!(check("- [ ] a 🔁 every week 🛫 2026-03-08 📅 2026-03-09").as_deref(), Some("- [ ] a 🔁 every week 🛫 2026-03-15 📅 2026-03-16\n- [x] a 🔁 every week 🛫 2026-03-08 📅 2026-03-09 ✅ 2026-03-11"));
        assert_eq!(check("- [ ] a 🔁 every day when done 📅 2026-03-01").as_deref(), Some("- [ ] a 🔁 every day when done 📅 2026-03-12\n- [x] a 🔁 every day when done 📅 2026-03-01 ✅ 2026-03-11"));
        // A rule that is not understood makes no copy.
        assert_eq!(check("- [ ] a 🔁 now and then 📅 2026-03-01").unwrap().lines().count(), 1);
    }

    #[test]
    fn repeating() {
        for (rule, from, want) in [
            ("every day", TODAY, "2026-03-12"),
            ("every 3 weeks", TODAY, "2026-04-01"),
            ("every month", "2026-01-31", "2026-02-28"),
            ("every year", "2024-02-29", "2025-02-28"),
            ("every weekday", "2026-03-13", "2026-03-16"),
            ("every monday, friday", TODAY, "2026-03-13"),
            ("every week on Monday", TODAY, "2026-03-16"),
            ("every 2 weeks on monday", TODAY, "2026-03-23"),
            ("every 2 weeks on friday", TODAY, "2026-03-13"),
            ("every month on the 15th", TODAY, "2026-03-15"),
            ("every month on the 1st", TODAY, "2026-04-01"),
            ("every month on the last", TODAY, "2026-03-31"),
        ] {
            assert_eq!(repeat(rule, day(from)), Some(day(want)), "{rule}");
        }
        for rule in ["day", "every", "every 0 days", "every blue moon", "every year on the 3rd"] {
            assert_eq!(repeat(rule, day(TODAY)), None, "{rule}");
        }
    }

    #[test]
    fn periods() {
        for (text, from, to) in [
            ("today", TODAY, TODAY),
            ("in 2 weeks", "2026-03-25", "2026-03-25"),
            ("3 days ago", "2026-03-08", "2026-03-08"),
            ("this week", "2026-03-09", "2026-03-15"),
            ("last month", "2026-02-01", "2026-02-28"),
            ("next monday", "2026-03-16", "2026-03-16"),
            ("this wednesday", TODAY, TODAY),
            ("next wednesday", "2026-03-18", "2026-03-18"),
            ("last wednesday", "2026-03-04", "2026-03-04"),
            ("2026-01-01 2026-01-31", "2026-01-01", "2026-01-31"),
        ] {
            assert_eq!(period(text, day(TODAY)), Some((day(from), day(to))), "{text}");
        }
        assert_eq!(period("whenever", day(TODAY)), None);
    }

    #[test]
    fn queries() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("Work")).unwrap();
        fs::write(d.path().join("Home.md"), "# Garden\n- [ ] water 📅 2026-03-10 #green\n- [x] dig ✅ 2026-03-02\n\n# House\n- [ ] paint ⏫\n\n```\n- [ ] no task\n```\n").unwrap();
        fs::write(d.path().join("Work/Plan.md"), "1. [ ] call 📅 2026-03-13\n   - [ ] write ⏳ 2026-03-11 📅 2026-04-01\n").unwrap();
        let index = Index::scan(d.path(), None).unwrap();
        let ask = |q: &str| -> Result<String, String> {
            let answer = Query::parse(q, &index, index.find("Home.md"), day(TODAY))?.answer(&index, None);
            let groups = answer.groups.iter().map(|g| format!("{}{}", if g.name.is_empty() { String::new() } else { format!("{}: ", g.name) }, g.tasks.iter().map(|t| t.text.split(' ').next().unwrap()).collect::<Vec<_>>().join(" ")));
            Ok(groups.collect::<Vec<_>>().join("; "))
        };
        for (query, want) in [
            ("", "water call write paint dig"),
            ("not done", "water call write paint"),
            ("done", "dig"),
            ("due before today", "water"),
            ("due this week", "water call"),
            ("due after 2026-03-13", "write"),
            ("due on or after 2026-03-13\nsort by due reverse", "write call"),
            ("no due date\nnot done", "paint"),
            ("happens today", "write"),
            ("path includes work", "call write"),
            ("path does not include {{query.file.path}}", "call write"),
            ("heading includes gard", "water dig"),
            ("tags include #green", "water"),
            ("priority is above medium", "paint"),
            ("(due today) OR (tags include green)", "water"),
            ("not done\nNOT ((path includes work) OR (priority is high))", "water"),
            ("not done\nlimit 2", "water call"),
            ("not done\ngroup by filename", "Home: water paint; Plan: call write"),
            ("done in 2026-03-01 2026-03-05", "dig"),
            ("# a comment\nhide edit button\ndone", "dig"),
        ] {
            assert_eq!(ask(query).as_deref(), Ok(want), "{query}");
        }
        for query in ["due someday", "sort by colour", "nonsense", "filter by function task.x", "(done", "(done) (done)", "()"] {
            assert!(ask(query).is_err(), "{query}");
        }
    }
}
