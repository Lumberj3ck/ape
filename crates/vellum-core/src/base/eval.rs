//! Working out what a formula says about a file.

use super::expr::Expr;
use super::value::{self, Length, Link, Val, is_address, parse_date, wiki};
use super::Base;
use crate::index::{Entry, Index};
use crate::search::tag_within;
use jiff::ZonedDateTime as Zoned;
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;

type Result<T = Val> = std::result::Result<T, String>;

/// The file that a formula is about.
pub struct Row<'a> {
    pub base: &'a Base,
    pub index: &'a Index,
    pub now: &'a Zoned,
    pub entry: usize,
    /// The file that shows the base.
    pub this: Option<usize>,
    /// Results of the base's formulas. One that is still being worked out has none.
    known: RefCell<Vec<(usize, Option<Result>)>>,
    steps: Cell<u32>,
    depth: Cell<u32>,
}

/// Names that exist only inside of `filter`, `map` and `reduce`, or in summaries.
#[derive(Clone, Copy, Default)]
pub struct Locals<'a>(pub &'a [(&'static str, Val)]);

const MOST_STEPS: u32 = 200_000;
const DEEPEST: u32 = 90;
const LONGEST_TEXT: usize = 1 << 20;

impl<'a> Row<'a> {
    pub fn new(base: &'a Base, index: &'a Index, now: &'a Zoned, entry: usize, this: Option<usize>) -> Row<'a> {
        Row { base, index, now, entry, this, known: RefCell::default(), steps: Cell::new(0), depth: Cell::new(0) }
    }

    /// A property by the name that views use, such as `file.name`, `note.price` or `formula.x`.
    pub fn property(&self, id: &str) -> Result {
        if let Some(name) = id.strip_prefix("formula.") {
            self.formula(name)
        } else if let Some(name) = id.strip_prefix("file.") {
            self.of_file(self.entry, name)
        } else {
            Ok(self.note(self.entry, id.strip_prefix("note.").unwrap_or(id)))
        }
    }

    fn formula(&self, name: &str) -> Result {
        let place = self.base.formulas.iter().position(|f| f.0 == name).ok_or_else(|| format!("there is no formula “{name}”"))?;
        if let Some((_, known)) = self.known.borrow().iter().find(|k| k.0 == place) {
            return known.clone().unwrap_or_else(|| Err(format!("the formula “{name}” needs its own result")));
        }
        self.known.borrow_mut().push((place, None));
        let result = self.base.formulas[place].1.as_ref().map_err(Clone::clone).and_then(|e| self.eval(e, Locals::default()));
        if let Some(k) = self.known.borrow_mut().iter_mut().find(|k| k.0 == place) {
            k.1 = Some(result.clone());
        }
        result
    }

    fn properties(&self, entry: usize) -> &'a [(String, crate::Value)] {
        self.index.entries[entry].note.as_ref().map_or(&[], |n| &n.properties)
    }

    fn note(&self, entry: usize, name: &str) -> Val {
        let all = self.properties(entry);
        let found = all.iter().find(|p| p.0 == name).or_else(|| all.iter().find(|p| p.0.to_lowercase() == name.to_lowercase()));
        let read = |v: &crate::Value| Val::read(v, self.index, entry, self.now.time_zone());
        if let Some(p) = found {
            return read(&p.1);
        }
        // What is written in the text counts too, and more than once makes a list.
        let plain = |n: &str| n.to_lowercase().replace(' ', "-");
        let fields = self.index.entries[entry].note.as_ref().map_or(&[][..], |n| &n.fields);
        let mut inside: Vec<Val> = if fields.is_empty() { Vec::new() } else { fields.iter().filter(|f| plain(&f.0) == plain(name)).map(|f| read(&f.1)).collect() };
        if inside.len() > 1 { Val::List(inside) } else { inside.pop().unwrap_or(Val::Null) }
    }

    fn of_file(&self, i: usize, name: &str) -> Result {
        let e = &self.index.entries[i];
        let file = e.path.rsplit('/').next().unwrap_or(&e.path);
        let time = |n: usize| Val::Date(e.times()[n].to_zoned_datetime(self.now.time_zone().clone()), true);
        Ok(match name {
            "name" => Val::Text(file.to_owned()),
            "basename" => Val::Text(stem(file).to_owned()),
            "path" => Val::Text(e.path.clone()),
            "folder" => Val::Text(folder(e).to_owned()),
            "ext" => Val::Text(file.rsplit_once('.').map_or("", |x| x.1).to_owned()),
            "size" => Val::Number(e.size as f64),
            "ctime" => time(0),
            "mtime" => time(1),
            "file" => Val::File(i),
            "tags" => Val::List(e.note.iter().flat_map(|n| &n.tags).map(|t| Val::Text(format!("#{t}"))).collect()),
            "links" | "embeds" => {
                let links = e.note.iter().flat_map(|n| &n.links).filter(|l| !l.target.is_empty() && (name == "links" || l.embed));
                Val::List(links.map(|l| Val::Link(Link { target: l.target.clone(), text: None, entry: self.index.resolve(&l.target, i) })).collect())
            }
            "backlinks" => {
                let mut sources: Vec<usize> = self.index.backlinks(i).iter().map(|b| b.source).collect();
                sources.dedup();
                Val::List(sources.into_iter().map(|s| self.link_to(s, None)).collect())
            }
            "properties" => Val::Map(self.properties(i).iter().map(|(k, v)| (k.clone(), Val::read(v, self.index, i, self.now.time_zone()))).collect()),
            _ => return Err(format!("files have no “{name}”")),
        })
    }

    fn link_to(&self, entry: usize, text: Option<String>) -> Val {
        let e = &self.index.entries[entry];
        Val::Link(Link { target: if e.note.is_some() { stem(&e.path) } else { &e.path }.to_owned(), text: text.or_else(|| Some(e.name().to_owned())), entry: Some(entry) })
    }

    /// The file that a value stands for.
    fn file(&self, v: &Val) -> Option<usize> {
        match v {
            Val::File(i) => Some(*i),
            Val::Link(l) => l.entry,
            Val::Text(t) => {
                let target = wiki(t).map_or(t.as_str(), |w| w.0);
                self.index.find(target).or_else(|| self.index.resolve(target.split('#').next()?, self.entry))
            }
            _ => None,
        }
    }

    pub fn eval(&self, e: &Expr, locals: Locals) -> Result {
        self.steps.set(self.steps.get() + 1);
        if self.steps.get() > MOST_STEPS || self.depth.get() > DEEPEST {
            return Err("this formula takes too long".into());
        }
        self.depth.set(self.depth.get() + 1);
        let result = self.step(e, locals);
        self.depth.set(self.depth.get() - 1);
        result
    }

    fn step(&self, e: &Expr, locals: Locals) -> Result {
        match e {
            Expr::Literal(v) => Ok(v.clone()),
            Expr::List(all) => Ok(Val::List(all.iter().map(|e| self.eval(e, locals)).collect::<Result<_>>()?)),
            Expr::Not(e) => Ok(Val::Bool(!self.eval(e, locals)?.truthy())),
            Expr::Minus(e) => match self.eval(e, locals)? {
                Val::Null => Ok(Val::Null),
                Val::Duration(d) => Ok(Val::Duration(d.times(-1.0))),
                v => v.number().map(|n| Val::Number(-n)).ok_or_else(|| format!("a {} cannot be negative", v.kind())),
            },
            Expr::Name(name) => {
                if let Some((_, v)) = locals.0.iter().find(|l| l.0 == name) {
                    return Ok(v.clone());
                }
                match name.as_str() {
                    "file" => Ok(Val::File(self.entry)),
                    "this" => Ok(self.this.map_or(Val::Null, Val::File)),
                    "note" => self.of_file(self.entry, "properties"),
                    "formula" => Ok(Val::Null),
                    _ => Ok(self.note(self.entry, name)),
                }
            }
            Expr::Member(of, name) => self.member(of, name, locals),
            Expr::At(of, at) => {
                let at = self.eval(at, locals)?;
                match at {
                    Val::Text(name) => self.member(of, &name, locals),
                    Val::Number(n) => Ok(match self.eval(of, locals)? {
                        Val::List(all) if n >= 0.0 => all.into_iter().nth(n as usize).unwrap_or(Val::Null),
                        Val::Text(t) if n >= 0.0 => t.chars().nth(n as usize).map_or(Val::Null, |c| Val::Text(c.into())),
                        _ => Val::Null,
                    }),
                    _ => Err("only numbers and names can stand in brackets".into()),
                }
            }
            Expr::Two("&&", a, b) => {
                let a = self.eval(a, locals)?;
                if a.truthy() { self.eval(b, locals) } else { Ok(a) }
            }
            Expr::Two("||", a, b) => {
                let a = self.eval(a, locals)?;
                if a.truthy() { Ok(a) } else { self.eval(b, locals) }
            }
            Expr::Two(sign, a, b) => self.two(sign, self.eval(a, locals)?, self.eval(b, locals)?),
            Expr::Call(None, name, args) => self.function(name, args, locals),
            Expr::Call(Some(of), name, args) => {
                let of = self.eval(of, locals)?;
                self.method(of, name, args, locals)
            }
        }
    }

    fn member(&self, of: &Expr, name: &str, locals: Locals) -> Result {
        // These are looked up without collecting everything there is.
        if let Expr::Name(n) = of {
            match n.as_str() {
                "formula" => return self.formula(name),
                "note" => return Ok(self.note(self.entry, name)),
                _ => {}
            }
        }
        Ok(match (self.eval(of, locals)?, name) {
            (Val::File(i), _) => match self.of_file(i, name) {
                Ok(v) => v,
                // `this.status` is a property of the note.
                Err(e) => match self.note(i, name) {
                    Val::Null if !matches!(of, Expr::Name(n) if n == "this") => return Err(e),
                    v => v,
                },
            },
            (Val::Map(all), _) => all.into_iter().find(|p| p.0 == name).map_or(Val::Null, |p| p.1),
            (Val::List(all), "length") => Val::Number(all.len() as f64),
            (Val::Text(t), "length") => Val::Number(t.chars().count() as f64),
            (Val::Date(d, _), _) => Val::Number(match name {
                "year" => d.year().into(),
                "month" => d.month().into(),
                "day" => d.day().into(),
                "hour" => d.hour().into(),
                "minute" => d.minute().into(),
                "second" => d.second().into(),
                "millisecond" => d.millisecond().into(),
                _ => return Err(format!("dates have no “{name}”")),
            }),
            (Val::Duration(d), _) => {
                let ms = d.millis();
                Val::Number(match name {
                    "years" => ms / 31_536_000_000.0,
                    "months" => ms / 2_592_000_000.0,
                    "weeks" => ms / 604_800_000.0,
                    "days" => ms / 86_400_000.0,
                    "hours" => ms / 3_600_000.0,
                    "minutes" => ms / 60_000.0,
                    "seconds" => ms / 1000.0,
                    "milliseconds" => ms,
                    _ => return Err(format!("durations have no “{name}”")),
                })
            }
            _ => Val::Null,
        })
    }

    fn two(&self, sign: &str, a: Val, b: Val) -> Result {
        let is = |f: fn(Ordering) -> bool| Ok(Val::Bool(a.compare(&b, self.index).is_some_and(f)));
        match sign {
            "==" => return Ok(Val::Bool(a.same(&b))),
            "!=" => return Ok(Val::Bool(!a.same(&b))),
            "<" => return is(Ordering::is_lt),
            ">" => return is(Ordering::is_gt),
            "<=" => return is(Ordering::is_le),
            ">=" => return is(Ordering::is_ge),
            _ => {}
        }
        let move_date = |d: Zoned, time: bool, by: Length| {
            let new = by.after(&d).ok_or("this date is out of range")?;
            Ok(Val::Date(new, time || by.seconds != 0.0 || by.days.fract() != 0.0))
        };
        match (sign, a, b) {
            ("+" | "-", Val::Date(d, time), Val::Duration(by)) => move_date(d, time, if sign == "-" { by.times(-1.0) } else { by }),
            ("-", Val::Date(a, _), Val::Date(b, _)) => Ok(Val::Duration(Length::between(&a, &b))),
            ("+" | "-", Val::Date(d, time), Val::Text(t)) => match Length::parse(&t) {
                Some(by) => move_date(d, time, if sign == "-" { by.times(-1.0) } else { by }),
                None if sign == "+" => self.text(format!("{}{t}", Val::Date(d, time).text(self.index))),
                None => Err(format!("“{t}” is not a duration")),
            },
            ("+" | "-", Val::Duration(a), Val::Duration(b)) => Ok(Val::Duration(a.plus(if sign == "-" { b.times(-1.0) } else { b }))),
            ("*", Val::Duration(a), Val::Number(n)) => Ok(Val::Duration(a.times(n))),
            ("/", Val::Duration(a), Val::Number(n)) if n != 0.0 => Ok(Val::Duration(a.times(1.0 / n))),
            ("+", a @ (Val::Text(_) | Val::Url(..) | Val::Link(_)), b) | ("+", a, b @ (Val::Text(_) | Val::Url(..) | Val::Link(_))) => self.text(a.text(self.index) + &b.text(self.index)),
            ("+", Val::List(mut a), Val::List(b)) => {
                a.extend(b);
                Ok(Val::List(a))
            }
            (_, Val::Null, _) | (_, _, Val::Null) => Ok(Val::Null),
            (_, a, b) => {
                let (Some(x), Some(y)) = (a.number(), b.number()) else { return Err(format!("“{sign}” does not work with a {} and a {}", a.kind(), b.kind())) };
                let n = match sign {
                    "+" => x + y,
                    "-" => x - y,
                    "*" => x * y,
                    "/" => x / y,
                    _ => x % y,
                };
                Ok(if n.is_nan() { Val::Null } else { Val::Number(n) })
            }
        }
    }

    fn text(&self, t: String) -> Result {
        // Together with the limit on steps, this keeps a formula from using up the memory.
        self.steps.set(self.steps.get() + (t.len() / 256) as u32);
        if t.len() > LONGEST_TEXT { Err("this text is too long".into()) } else { Ok(Val::Text(t)) }
    }

    fn function(&self, name: &str, args: &[Expr], locals: Locals) -> Result {
        if name == "if" {
            let [condition, then, other @ ..] = args else { return Err("“if” needs a condition and a result".into()) };
            return if self.eval(condition, locals)?.truthy() { self.eval(then, locals) } else { other.first().map_or(Ok(Val::Null), |e| self.eval(e, locals)) };
        }
        let mut args = args.iter().map(|e| self.eval(e, locals)).collect::<Result<Vec<_>>>()?;
        if let "min" | "max" = name {
            let numbers: Vec<f64> = args.iter().filter_map(Val::number).collect();
            let best = numbers.into_iter().reduce(if name == "min" { f64::min } else { f64::max });
            return Ok(best.map_or(Val::Null, Val::Number));
        }
        let first = if args.is_empty() { Val::Null } else { args.remove(0) };
        let second = args.into_iter().next();
        Ok(match name {
            "now" => Val::Date(self.now.clone(), true),
            "today" => Val::Date(midnight(self.now)?, false),
            "random" => {
                // Different for every file, and new each time a view is made.
                let seed = self.now.timestamp().as_nanosecond() as u64 ^ (self.entry as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                let mixed = (seed ^ (seed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                Val::Number(((mixed ^ (mixed >> 27)) >> 11) as f64 / (1u64 << 53) as f64)
            }
            "date" => match first {
                Val::Null | Val::Date(..) => first,
                v => {
                    let text = v.text(self.index);
                    let (d, time) = parse_date(&text, self.now.time_zone()).ok_or_else(|| format!("“{text}” is not a date"))?;
                    Val::Date(d, time)
                }
            },
            "duration" => match first {
                Val::Null | Val::Duration(_) => first,
                v => {
                    let text = v.text(self.index);
                    Val::Duration(Length::parse(&text).ok_or_else(|| format!("“{text}” is not a duration"))?)
                }
            },
            "number" => match &first {
                Val::Null => Val::Null,
                v => Val::Number(v.number().ok_or_else(|| format!("“{}” is not a number", v.text(self.index)))?),
            },
            "list" => match first {
                Val::List(_) => first,
                Val::Null => Val::List(Vec::new()),
                v => Val::List(vec![v]),
            },
            "link" => {
                let text = second.map(|v| v.text(self.index));
                match first {
                    Val::Null => Val::Null,
                    Val::File(i) => self.link_to(i, text),
                    Val::Link(l) => Val::Link(Link { text: text.or(l.text), ..l }),
                    v => {
                        let target = v.text(self.index);
                        if is_address(&target) {
                            Val::Url(target, text)
                        } else {
                            let (target, own) = wiki(&target).unwrap_or((&target, None));
                            Val::link(target, text.or_else(|| own.map(str::to_owned)), self.index, self.entry)
                        }
                    }
                }
            }
            "file" => self.file(&first).map_or(Val::Null, Val::File),
            "image" => if first.is_empty() { Val::Null } else { Val::Image(Box::new(first)) },
            "html" => Val::Text(without_tags(&first.text(self.index))),
            "escapeHTML" => return self.text(first.text(self.index).replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")),
            // There are no pictures for these, so the name says it.
            "icon" => Val::Text(format!(":{}:", first.text(self.index))),
            _ => return Err(format!("there is no function “{name}”")),
        })
    }

    fn method(&self, of: Val, name: &str, args: &[Expr], locals: Locals) -> Result {
        match (&of, name) {
            (Val::List(all), "map" | "filter") => {
                let body = args.first().ok_or_else(|| format!("“{name}” needs an expression"))?;
                let mut out = Vec::new();
                for (i, v) in all.iter().enumerate() {
                    let result = self.eval(body, Locals(&with(locals, vec![("value", v.clone()), ("index", Val::Number(i as f64))])))?;
                    if name == "map" {
                        out.push(result);
                    } else if result.truthy() {
                        out.push(v.clone());
                    }
                }
                return Ok(Val::List(out));
            }
            (Val::List(all), "reduce") => {
                let body = args.first().ok_or("“reduce” needs an expression")?;
                let mut acc = args.get(1).map_or(Ok(Val::Null), |e| self.eval(e, locals))?;
                for (i, v) in all.iter().enumerate() {
                    acc = self.eval(body, Locals(&with(locals, vec![("value", v.clone()), ("index", Val::Number(i as f64)), ("acc", acc)])))?;
                }
                return Ok(acc);
            }
            _ => {}
        }
        let args = args.iter().map(|e| self.eval(e, locals)).collect::<Result<Vec<_>>>()?;
        let arg = |i: usize| args.get(i).unwrap_or(&Val::Null);
        let count = |i: usize| arg(i).number().filter(|n| n.is_finite());
        let bool = |b: bool| Ok(Val::Bool(b));
        match name {
            "isEmpty" => return bool(of.is_empty()),
            "isTruthy" => return bool(of.truthy()),
            "isType" => {
                let wanted = arg(0).text(self.index).to_lowercase();
                return bool(of.kind() == wanted || wanted == "array" && of.kind() == "list");
            }
            "toString" => return self.text(of.text(self.index)),
            _ => {}
        }
        match &of {
            Val::Null => Ok(match name {
                "contains" | "containsAny" | "containsAll" | "startsWith" | "endsWith" | "hasTag" | "hasLink" | "inFolder" | "hasProperty" => Val::Bool(false),
                _ => Val::Null,
            }),
            Val::List(all) => {
                let has = |v: &Val| all.iter().any(|a| a.same(v));
                Ok(match name {
                    "contains" => Val::Bool(has(arg(0))),
                    "containsAny" => Val::Bool(args.iter().any(has)),
                    "containsAll" => Val::Bool(args.iter().all(has)),
                    "flat" => Val::List(all.iter().flat_map(|v| match v { Val::List(inner) => inner.clone(), v => vec![v.clone()] }).collect()),
                    "join" => return self.text(all.iter().map(|v| v.text(self.index)).collect::<Vec<_>>().join(&if args.is_empty() { ",".into() } else { arg(0).text(self.index) })),
                    "reverse" => Val::List(all.iter().rev().cloned().collect()),
                    "slice" => Val::List(all[slice(all.len(), count(0), count(1))].to_vec()),
                    "sort" => {
                        let mut all = all.clone();
                        all.sort_by(|a, b| a.order(b, self.index));
                        Val::List(all)
                    }
                    "unique" => Val::List(unique(all)),
                    "sum" => Val::Number(all.iter().filter_map(Val::number).sum()),
                    "mean" => super::summary("Average", all, self.index).unwrap_or(Val::Null),
                    _ => return Err(format!("lists have no “{name}”")),
                })
            }
            Val::Number(n) => Ok(match name {
                "abs" => Val::Number(n.abs()),
                "ceil" => Val::Number(n.ceil()),
                "floor" => Val::Number(n.floor()),
                "round" => {
                    let by = 10f64.powi(count(0).unwrap_or(0.0).clamp(-300.0, 300.0) as i32);
                    // Halves go up, as in JavaScript.
                    Val::Number((n * by + 0.5).floor() / by)
                }
                "toFixed" => Val::Text(format!("{n:.*}", count(0).unwrap_or(0.0).clamp(0.0, 100.0) as usize)),
                _ => return Err(format!("numbers have no “{name}”")),
            }),
            Val::Date(d, time) => Ok(match name {
                "date" => Val::Date(midnight(d)?, false),
                "time" => Val::Text(d.strftime("%H:%M:%S").to_string()),
                "format" => Val::Text(crate::dates::format(d, &arg(0).text(self.index))),
                "relative" => Val::Text(value::relative(d, self.now)),
                _ => return Err(format!("{} have no “{name}”", if *time { "times" } else { "dates" })),
            }),
            Val::Duration(d) if name == "abs" => Ok(Val::Duration(if d.millis() < 0.0 { d.times(-1.0) } else { *d })),
            Val::Map(all) => Ok(match name {
                "keys" => Val::List(all.iter().map(|p| Val::Text(p.0.clone())).collect()),
                "values" => Val::List(all.iter().map(|p| p.1.clone()).collect()),
                _ => return Err(format!("objects have no “{name}”")),
            }),
            Val::Regex(r, _) if name == "matches" => bool(r.is_match(&arg(0).text(self.index))),
            Val::File(i) => self.file_method(*i, name, &args),
            Val::Link(l) if matches!(name, "asFile" | "linksTo" | "hasLink") => match (name, l.entry) {
                ("asFile", entry) => Ok(entry.map_or(Val::Null, Val::File)),
                (_, Some(entry)) => self.file_method(entry, "hasLink", &args),
                _ => bool(false),
            },
            Val::Text(_) | Val::Url(..) | Val::Link(_) => self.text_method(&of.text(self.index), name, &args),
            _ => Err(format!("a {} has no “{name}”", of.kind())),
        }
    }

    fn file_method(&self, i: usize, name: &str, args: &[Val]) -> Result {
        let e = &self.index.entries[i];
        let note = e.note.as_ref();
        let first = args.first().unwrap_or(&Val::Null);
        Ok(Val::Bool(match name {
            "asLink" => return Ok(self.link_to(i, args.first().map(|v| v.text(self.index)))),
            "hasTag" => args.iter().any(|t| {
                let wanted = t.text(self.index);
                note.is_some_and(|n| n.tags.iter().any(|t| tag_within(t, wanted.trim_start_matches('#'))))
            }),
            "hasProperty" => {
                let wanted = first.text(self.index).to_lowercase();
                self.properties(i).iter().any(|p| p.0.to_lowercase() == wanted)
            }
            "inFolder" => {
                let wanted = first.text(self.index);
                let wanted = wanted.trim_matches('/');
                wanted.is_empty() || folder(e).strip_prefix(wanted).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            }
            "hasLink" => match self.file(first) {
                Some(target) => self.index.backlinks(target).iter().any(|b| b.source == i),
                None => {
                    let wanted = match first {
                        Val::Link(l) => l.target.clone(),
                        v => v.text(self.index),
                    };
                    let wanted = wiki(&wanted).map_or(wanted.as_str(), |w| w.0).to_lowercase();
                    note.is_some_and(|n| n.links.iter().any(|l| l.target.to_lowercase() == wanted))
                }
            },
            _ => return Err(format!("files have no “{name}”")),
        }))
    }

    fn text_method(&self, text: &str, name: &str, args: &[Val]) -> Result {
        let words: Vec<String> = args.iter().map(|v| v.text(self.index)).collect();
        let first = words.first().map_or("", String::as_str);
        let count = |i: usize| args.get(i).and_then(Val::number).filter(|n: &f64| n.is_finite());
        Ok(match name {
            "contains" => Val::Bool(text.contains(first)),
            "containsAny" => Val::Bool(words.iter().any(|w| text.contains(w.as_str()))),
            "containsAll" => Val::Bool(words.iter().all(|w| text.contains(w.as_str()))),
            "startsWith" => Val::Bool(text.starts_with(first)),
            "endsWith" => Val::Bool(text.ends_with(first)),
            "lower" => Val::Text(text.to_lowercase()),
            "upper" => Val::Text(text.to_uppercase()),
            "trim" => Val::Text(text.trim().to_owned()),
            "reverse" => Val::Text(text.chars().rev().collect()),
            "title" => {
                let mut start = true;
                Val::Text(text.chars().flat_map(|c| {
                    let upper = std::mem::replace(&mut start, c.is_whitespace()) && !c.is_whitespace();
                    if upper { c.to_uppercase().collect::<Vec<_>>() } else { c.to_lowercase().collect() }
                }).collect())
            }
            "repeat" => {
                let n = count(0).unwrap_or(0.0).max(0.0);
                if n * text.len() as f64 > LONGEST_TEXT as f64 {
                    return Err("this text is too long".into());
                }
                return self.text(text.repeat(n as usize));
            }
            "slice" => {
                let all: Vec<char> = text.chars().collect();
                Val::Text(all[slice(all.len(), count(0), count(1))].iter().collect())
            }
            "split" => {
                let parts: Vec<&str> = match args.first() {
                    Some(Val::Regex(r, _)) => r.split(text).collect(),
                    _ if first.is_empty() => text.split_inclusive(|_| true).collect(),
                    _ => text.split(first).collect(),
                };
                let most = count(1).map_or(usize::MAX, |n| n.max(0.0) as usize);
                Val::List(parts.into_iter().take(most).map(|p| Val::Text(p.to_owned())).collect())
            }
            "replace" => {
                let with = words.get(1).map_or("", String::as_str);
                return self.text(match args.first() {
                    Some(Val::Regex(r, all)) => {
                        // `$1a` means the first group here, but the group `1a` to the library.
                        let with = GROUP.with(|g| g.replace_all(with, "$${$1}").into_owned());
                        r.replacen(text, usize::from(!all), with.as_str()).into_owned()
                    }
                    _ if first.is_empty() => text.to_owned(),
                    _ if with.len().saturating_mul(text.len() / first.len()) > LONGEST_TEXT => return Err("this text is too long".into()),
                    _ => text.replace(first, with),
                });
            }
            _ => return Err(format!("text has no “{name}”")),
        })
    }
}

thread_local! {
    static GROUP: regex::Regex = regex::Regex::new(r"\$(\d+)").expect("a fixed pattern");
}

fn with(locals: Locals, mut new: Vec<(&'static str, Val)>) -> Vec<(&'static str, Val)> {
    // Names further in hide those further out.
    let outer = locals.0.iter().filter(|(n, _)| !new.iter().any(|x| x.0 == *n)).cloned().collect::<Vec<_>>();
    new.extend(outer);
    new
}

pub fn unique(all: &[Val]) -> Vec<Val> {
    let mut out: Vec<Val> = Vec::new();
    for v in all {
        if !out.iter().any(|o| o.same(v)) {
            out.push(v.clone());
        }
    }
    out
}

/// Negative places count from the end.
fn slice(len: usize, start: Option<f64>, end: Option<f64>) -> std::ops::Range<usize> {
    let place = |n: f64| if n < 0.0 { (len as f64 + n).max(0.0) as usize } else { (n as usize).min(len) };
    let start = start.map_or(0, place);
    start..end.map_or(len, place).max(start)
}

fn midnight(d: &Zoned) -> Result<Zoned> {
    d.start_of_day().map_err(|e| e.to_string())
}

fn stem(path: &str) -> &str {
    let name = path.rfind('/').map_or(0, |i| i + 1);
    path[name..].rfind('.').filter(|i| *i > 0).map_or(path, |i| &path[..name + i])
}

fn folder(e: &Entry) -> &str {
    e.path.rsplit_once('/').map_or("", |p| p.0)
}

fn without_tags(html: &str) -> String {
    let mut inside = false;
    html.chars().filter(|c| {
        let before = inside;
        inside = *c == '<' || inside && *c != '>';
        !inside && !before
    }).collect()
}
