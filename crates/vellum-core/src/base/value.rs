//! Values in filters and formulas.

use crate::index::Index;
use crate::props::Value;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp, Unit, ZonedDateTime as Zoned};
use regex::Regex;
use std::cmp::Ordering;

#[derive(Clone, Debug)]
pub enum Val {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    /// Whether it has a time of day.
    Date(Zoned, bool),
    Duration(Length),
    List(Vec<Val>),
    Map(Vec<(String, Val)>),
    Link(Link),
    Url(String, Option<String>),
    /// An entry of the index.
    File(usize),
    /// Whether it replaces everything it finds.
    Regex(Regex, bool),
    /// A file or address.
    Image(Box<Val>),
}

#[derive(Clone, Debug)]
pub struct Link {
    pub target: String,
    pub text: Option<String>,
    pub entry: Option<usize>,
}

/// A time span. Months have no fixed length.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Length {
    pub months: f64,
    pub days: f64,
    pub seconds: f64,
}

impl Length {
    pub fn parse(text: &str) -> Option<Length> {
        let mut out = Length::default();
        let mut rest = text.trim();
        if rest.is_empty() {
            return None;
        }
        while !rest.is_empty() {
            let end = rest.find(|c: char| c.is_alphabetic()).filter(|e| *e > 0)?;
            let amount: f64 = rest[..end].trim().parse().ok()?;
            let unit_end = rest[end..].find(|c: char| !c.is_alphabetic()).map_or(rest.len(), |e| end + e);
            match &rest[end..unit_end] {
                "y" | "year" | "years" => out.months += 12.0 * amount,
                "M" | "month" | "months" => out.months += amount,
                "w" | "week" | "weeks" => out.days += 7.0 * amount,
                "d" | "day" | "days" => out.days += amount,
                "h" | "hour" | "hours" => out.seconds += 3600.0 * amount,
                "m" | "minute" | "minutes" => out.seconds += 60.0 * amount,
                "s" | "second" | "seconds" => out.seconds += amount,
                _ => return None,
            }
            rest = rest[unit_end..].trim_start_matches([' ', ',']);
        }
        Some(out)
    }

    pub fn times(self, n: f64) -> Length {
        Length { months: self.months * n, days: self.days * n, seconds: self.seconds * n }
    }

    pub fn plus(self, o: Length) -> Length {
        Length { months: self.months + o.months, days: self.days + o.days, seconds: self.seconds + o.seconds }
    }

    pub fn millis(self) -> f64 {
        ((self.months * 30.0 + self.days) * 86400.0 + self.seconds) * 1000.0
    }

    pub fn between(a: &Zoned, b: &Zoned) -> Length {
        Length { seconds: (a.timestamp().as_millisecond() - b.timestamp().as_millisecond()) as f64 / 1000.0, ..Length::default() }
    }

    pub fn after(self, date: &Zoned) -> Option<Zoned> {
        let whole = |n: f64| (n.abs() < 1e7).then_some(n.trunc() as i64);
        let seconds = self.seconds + self.days.fract() * 86400.0;
        let span = Span::new().try_months(whole(self.months)?).ok()?.try_days(whole(self.days)?).ok()?;
        let millis = (seconds.abs() < 1e12).then_some((seconds * 1000.0).round() as i64)?;
        date.checked_add(span).ok()?.checked_add(Span::new().try_milliseconds(millis).ok()?).ok()
    }

    /// In the largest unit that fits, such as `3 days`.
    pub fn words(self) -> String {
        let seconds = self.millis().abs() / 1000.0;
        let steps = [(31_536_000.0, "year"), (2_592_000.0, "month"), (86400.0, "day"), (3600.0, "hour"), (60.0, "minute"), (1.0, "second")];
        let (size, unit) = steps.into_iter().find(|(size, _)| seconds >= *size * 0.995).unwrap_or(steps[5]);
        let n = (seconds / size).round();
        format!("{n} {unit}{}", if n == 1.0 { "" } else { "s" })
    }
}

pub fn parse_date(text: &str, zone: &TimeZone) -> Option<(Zoned, bool)> {
    let text = text.trim();
    let bytes = text.as_bytes();
    // Quickly tells most text from dates.
    if bytes.len() < 10 || bytes[4] != b'-' || bytes[7] != b'-' || !bytes[0].is_ascii_digit() {
        return None;
    }
    if let Ok(instant) = text.parse::<Timestamp>() {
        return Some((instant.to_zoned_datetime(zone.clone()), true));
    }
    let date: DateTime = text.parse().ok()?;
    Some((date.to_zoned_datetime(zone.clone()).ok()?, text.len() > 10))
}

/// `[[target|text]]`, if that is all there is.
pub fn wiki(text: &str) -> Option<(&str, Option<&str>)> {
    let inner = text.trim().strip_prefix("[[")?.strip_suffix("]]")?;
    if inner.contains("]]") {
        return None;
    }
    Some(inner.split_once('|').map_or((inner, None), |(target, text)| (target, Some(text))))
}

pub fn is_address(text: &str) -> bool {
    (text.starts_with("https://") || text.starts_with("http://")) && !text.contains(char::is_whitespace)
}

impl Val {
    pub fn link(target: &str, text: Option<String>, index: &Index, from: usize) -> Val {
        let name = target.split('#').next().unwrap_or_default();
        Val::Link(Link { target: target.to_owned(), text, entry: index.resolve(name, from) })
    }

    /// A property, whose text can stand for a link, date or address.
    pub fn read(value: &Value, index: &Index, from: usize, zone: &TimeZone) -> Val {
        match value {
            Value::Null => Val::Null,
            Value::Bool(b) => Val::Bool(*b),
            Value::Number(n) => Val::Number(*n),
            Value::Text(t) => {
                if let Some((target, text)) = wiki(t) {
                    Val::link(target, text.map(str::to_owned), index, from)
                } else if let Some((date, time)) = parse_date(t, zone) {
                    Val::Date(date, time)
                } else if is_address(t) {
                    Val::Url(t.clone(), None)
                } else {
                    Val::Text(t.clone())
                }
            }
            Value::List(all) => Val::List(all.iter().map(|v| Val::read(v, index, from, zone)).collect()),
            Value::Map(all) => Val::Map(all.iter().map(|(k, v)| (k.clone(), Val::read(v, index, from, zone))).collect()),
        }
    }

    pub fn truthy(&self) -> bool {
        match self {
            Val::Null => false,
            Val::Bool(b) => *b,
            Val::Number(n) => *n != 0.0 && !n.is_nan(),
            Val::Text(t) => !t.is_empty(),
            _ => true,
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Val::Null => true,
            Val::Text(t) => t.is_empty(),
            Val::List(all) => all.is_empty(),
            Val::Map(all) => all.is_empty(),
            _ => false,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Val::Null => "null",
            Val::Bool(_) => "boolean",
            Val::Number(_) => "number",
            Val::Text(_) => "string",
            Val::Date(..) => "date",
            Val::Duration(_) => "duration",
            Val::List(_) => "list",
            Val::Map(_) => "object",
            Val::Link(_) => "link",
            Val::Url(..) => "url",
            Val::File(_) => "file",
            Val::Regex(..) => "regexp",
            Val::Image(_) => "image",
        }
    }

    /// As it is shown.
    pub fn text(&self, index: &Index) -> String {
        match self {
            Val::Null => String::new(),
            Val::Bool(b) => b.to_string(),
            Val::Number(n) => number(*n),
            Val::Text(t) => t.clone(),
            Val::Date(d, time) => d.strftime(if *time { "%Y-%m-%d %H:%M:%S" } else { "%Y-%m-%d" }).to_string(),
            Val::Duration(d) => d.words(),
            Val::List(all) => all.iter().map(|v| v.text(index)).collect::<Vec<_>>().join(", "),
            Val::Map(all) => all.iter().map(|(k, v)| format!("{k}: {}", v.text(index))).collect::<Vec<_>>().join(", "),
            Val::Link(l) => l.text.clone().unwrap_or_else(|| l.target.clone()),
            Val::Url(url, text) => text.clone().unwrap_or_else(|| url.clone()),
            Val::File(i) => index.entries[*i].path.clone(),
            Val::Regex(r, _) => format!("/{r}/"),
            Val::Image(v) => v.text(index),
        }
    }

    pub fn same(&self, other: &Val, index: &Index) -> bool {
        match (self, other) {
            (Val::Null, Val::Null) => true,
            (Val::Bool(a), Val::Bool(b)) => a == b,
            (Val::Number(a), Val::Number(b)) => a == b,
            (Val::Text(a), Val::Text(b)) => a == b,
            (Val::Date(a, _), Val::Date(b, _)) => a.timestamp() == b.timestamp(),
            (Val::Duration(a), Val::Duration(b)) => a.millis() == b.millis(),
            (Val::List(a), Val::List(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.same(b, index)),
            (Val::Map(a), Val::Map(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.0 == b.0 && a.1.same(&b.1, index)),
            (Val::File(a), Val::File(b)) => a == b,
            (Val::Link(l), Val::File(f)) | (Val::File(f), Val::Link(l)) => l.entry == Some(*f),
            (Val::Link(a), Val::Link(b)) => if a.entry.is_some() || b.entry.is_some() { a.entry == b.entry } else { a.target == b.target },
            (Val::Link(l), Val::Text(t)) | (Val::Text(t), Val::Link(l)) => l.target == wiki(t).map_or(t.as_str(), |w| w.0),
            (Val::Url(a, _), Val::Url(b, _) | Val::Text(b)) | (Val::Text(a), Val::Url(b, _)) => a == b,
            (Val::Date(a, _), Val::Text(b)) | (Val::Text(b), Val::Date(a, _)) => parse_date(b, a.time_zone()).is_some_and(|(b, _)| a.timestamp() == b.timestamp()),
            _ => false,
        }
    }

    /// Nothing can be said about values of different kinds.
    pub fn compare(&self, other: &Val, index: &Index) -> Option<Ordering> {
        match (self, other) {
            (Val::Date(a, _), Val::Date(b, _)) => Some(a.timestamp().cmp(&b.timestamp())),
            (Val::Date(a, _), Val::Text(b)) => Some(a.timestamp().cmp(&parse_date(b, a.time_zone())?.0.timestamp())),
            (Val::Text(_), Val::Date(..)) => other.compare(self, index).map(Ordering::reverse),
            (Val::Duration(a), Val::Duration(b)) => a.millis().partial_cmp(&b.millis()),
            (Val::Duration(a), Val::Text(b)) => a.millis().partial_cmp(&Length::parse(b)?.millis()),
            (Val::Number(a), Val::Text(b)) => a.partial_cmp(&b.trim().parse().ok()?),
            (Val::Text(a), Val::Number(b)) => a.trim().parse().ok().and_then(|a: f64| a.partial_cmp(b)),
            (Val::Number(_) | Val::Bool(_) | Val::Duration(_), Val::Number(_) | Val::Bool(_) | Val::Duration(_)) => self.number()?.partial_cmp(&other.number()?),
            (Val::Null, _) | (_, Val::Null) => None,
            (Val::List(a), Val::List(b)) => {
                let first = a.iter().zip(b).map(|(a, b)| a.compare(b, index)).find(|o| *o != Some(Ordering::Equal));
                first.unwrap_or_else(|| Some(a.len().cmp(&b.len())))
            }
            _ => {
                let (a, b) = (self.text(index), other.text(index));
                Some(a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(&b)))
            }
        }
    }

    pub fn number(&self) -> Option<f64> {
        match self {
            Val::Number(n) => Some(*n),
            Val::Bool(b) => Some(f64::from(u8::from(*b))),
            Val::Date(d, _) => Some(d.timestamp().as_millisecond() as f64),
            Val::Duration(d) => Some(d.millis()),
            Val::Text(t) => t.trim().parse().ok(),
            _ => None,
        }
    }

    /// For sorting, where what is empty or of another kind still needs a place.
    pub fn order(&self, other: &Val, index: &Index) -> Ordering {
        fn rank(v: &Val) -> u8 {
            match v {
                Val::Bool(_) => 0,
                Val::Number(_) => 1,
                Val::Date(..) => 2,
                Val::Duration(_) => 3,
                _ => 4,
            }
        }
        let (a, b) = (rank(self), rank(other));
        // Text that looks like a number or date is only treated so by operators.
        if a == b { self.compare(other, index).unwrap_or(Ordering::Equal) } else { a.cmp(&b) }
    }
}

pub fn number(n: f64) -> String {
    // Hides what is left over from sums such as 0.1 + 0.2.
    let rounded = (n * 1e10).round() / 1e10;
    if n.abs() < 1e5 && n.abs() > 1e-4 { rounded.to_string() } else { n.to_string() }
}

pub fn relative(date: &Zoned, now: &Zoned) -> String {
    let span = Length::between(now, date);
    if span.seconds.abs() < 45.0 {
        return "a few seconds ago".into();
    }
    // Whole calendar months and years.
    let words = date.until((Unit::Year, now)).ok().map(|s| s.abs()).and_then(|s| {
        let (n, unit) = if s.get_years() > 0 { (i64::from(s.get_years()), "year") } else if s.get_months() > 0 { (i64::from(s.get_months()), "month") } else { return None };
        Some(format!("{n} {unit}{}", if n == 1 { "" } else { "s" }))
    });
    let words = words.unwrap_or_else(|| Length { months: 0.0, ..span }.words());
    if span.seconds > 0.0 { format!("{words} ago") } else { format!("in {words}") }
}
