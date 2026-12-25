//! Queries in `dataview` blocks. They are turned into a base, or into a list of tasks, so that
//! nothing else needs to know about them.

use crate::Base;
use crate::index::Index;
use crate::tasks::{Answer, Query, period};
use jiff::ZonedDateTime;
use jiff::civil::Date;
use serde_json::{Value as Json, json};

pub enum Shown {
    /// The source of a base.
    Files(String),
    Tasks(Answer),
}

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Name(String),
    Number(String),
    Text(String),
    Link(String),
    Tag(String),
    Sign(&'static str),
}

const SIGNS: [&str; 21] = ["!=", "<=", ">=", "&&", "||", "=>", "=", "<", ">", "+", "-", "*", "/", "%", "(", ")", "[", "]", ",", ".", "!"];

fn tokens(source: &str) -> Result<Vec<Token>> {
    let mut out = Vec::new();
    let mut rest = source.trim_start();
    while let Some(c) = rest.chars().next() {
        let used = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if c == '"' {
            let mut text = String::new();
            let mut escaped = false;
            let end = rest[1..].char_indices().find(|(_, c)| {
                if escaped || (*c != '"' && *c != '\\') {
                    text.push(*c);
                    escaped = false;
                    return false;
                }
                escaped = *c == '\\';
                *c == '"'
            });
            let (end, _) = end.ok_or("a quotation mark is missing")?;
            out.push(Token::Text(text));
            end + 2
        } else if rest.starts_with("[[") {
            let end = rest.find("]]").ok_or("“]]” is missing")?;
            out.push(Token::Link(rest[2..end].split('|').next().unwrap_or("").to_owned()));
            end + 2
        } else if c == '#' {
            let end = rest[1..].find(|c: char| c.is_whitespace() || ",()".contains(c)).map_or(rest.len(), |i| i + 1);
            out.push(Token::Tag(rest[1..end].to_owned()));
            end
        } else if c.is_ascii_digit() {
            // Dates are a single word: 2026-03-14T10:00.
            let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
            let date = end == 4 && rest[4..].starts_with('-') && rest.as_bytes().get(5).is_some_and(u8::is_ascii_digit);
            let end = if date { rest.find(|c: char| !c.is_ascii_alphanumeric() && !"-:.+".contains(c)).unwrap_or(rest.len()) } else { end };
            out.push(Token::Number(rest[..end].to_owned()));
            end
        } else if c.is_alphabetic() || c == '_' || (!c.is_ascii() && !c.is_whitespace()) {
            let end = rest.char_indices().find(|(i, c)| {
                let inside = *c == '-' && rest[i + 1..].starts_with(|c: char| c.is_alphanumeric());
                !(c.is_alphanumeric() || *c == '_' || !c.is_ascii() || inside)
            });
            let end = end.map_or(rest.len(), |(i, _)| i);
            out.push(Token::Name(rest[..end].to_owned()));
            end
        } else if let Some(sign) = SIGNS.iter().find(|s| rest.starts_with(**s)) {
            out.push(Token::Sign(sign));
            sign.len()
        } else {
            return Err(format!("“{c}” is not expected"));
        };
        rest = rest[used..].trim_start();
    }
    Ok(out)
}

struct Reader {
    tokens: Vec<Token>,
    at: usize,
    today: Date,
    depth: usize,
}

const CLAUSES: [&str; 6] = ["from", "where", "sort", "group", "flatten", "limit"];

/// The strength of what stands between two values, and what it is called in a base.
fn between(token: &Token) -> Option<(u8, &'static str)> {
    Some(match token {
        Token::Name(n) if n.eq_ignore_ascii_case("or") => (1, "||"),
        Token::Name(n) if n.eq_ignore_ascii_case("and") => (2, "&&"),
        Token::Sign(s) => match *s {
            "||" => (1, "||"),
            "&&" => (2, "&&"),
            "=" => (3, "=="),
            "!=" => (3, "!="),
            "<" => (4, "<"),
            ">" => (4, ">"),
            "<=" => (4, "<="),
            ">=" => (4, ">="),
            "+" => (5, "+"),
            "-" => (5, "-"),
            "*" => (6, "*"),
            "/" => (6, "/"),
            "%" => (6, "%"),
            _ => return None,
        },
        _ => return None,
    })
}

fn quoted(text: &str) -> String {
    Json::from(text).to_string()
}

impl Reader {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn sign(&mut self, sign: &str) -> bool {
        let found = matches!(self.peek(), Some(Token::Sign(s)) if *s == sign);
        self.at += usize::from(found);
        found
    }

    fn is_word(&self, word: &str) -> bool {
        matches!(self.peek(), Some(Token::Name(n)) if n.eq_ignore_ascii_case(word))
    }

    fn word(&mut self, word: &str) -> bool {
        let found = self.is_word(word);
        self.at += usize::from(found);
        found
    }

    fn need(&mut self, sign: &str) -> Result<()> {
        if self.sign(sign) { Ok(()) } else { Err(format!("“{sign}” is missing")) }
    }

    /// Whether a clause begins here, or the query ends.
    fn at_clause(&self) -> bool {
        self.peek().is_none() || CLAUSES.iter().any(|c| self.is_word(c))
    }

    /// Reads an expression, and gives it as one that bases understand.
    fn expression(&mut self, least: u8) -> Result<String> {
        self.depth += 1;
        if self.depth > 60 {
            return Err("there are too many brackets".into());
        }
        let mut left = self.value()?;
        while let Some((strength, sign)) = self.peek().and_then(between).filter(|b| b.0 >= least) {
            self.at += 1;
            let right = self.expression(strength + 1)?;
            left = match (sign, right.as_str(), left.as_str()) {
                ("==", "null", _) => format!("({left}).isEmpty()"),
                ("!=", "null", _) => format!("!(({left}).isEmpty())"),
                _ => format!("({left} {sign} {right})"),
            };
        }
        self.depth -= 1;
        Ok(left)
    }

    fn value(&mut self) -> Result<String> {
        let token = self.peek().cloned().ok_or("something is missing at the end")?;
        self.at += 1;
        let mut value = match token {
            Token::Sign("!") => format!("!({})", self.expression(7)?),
            Token::Sign("-") => format!("-({})", self.expression(7)?),
            Token::Sign("(") => {
                let inner = self.expression(0)?;
                self.need(")")?;
                format!("({inner})")
            }
            Token::Sign("[") => {
                let mut all = Vec::new();
                while !self.sign("]") {
                    all.push(self.expression(0)?);
                    if !self.sign(",") {
                        self.need("]")?;
                        break;
                    }
                }
                format!("[{}]", all.join(", "))
            }
            Token::Number(n) => n,
            Token::Text(t) => quoted(&t),
            Token::Link(l) if l.is_empty() => "this.file.asLink()".into(),
            Token::Link(l) => format!("link({})", quoted(&l)),
            Token::Tag(t) => quoted(&format!("#{t}")),
            Token::Name(n) if matches!(n.to_lowercase().as_str(), "true" | "false" | "null") => n.to_lowercase(),
            Token::Name(n) if self.sign("(") => self.call(&n.to_lowercase())?,
            Token::Name(n) => self.field(&n)?,
            Token::Sign(s) => return Err(format!("“{s}” is not expected")),
        };
        loop {
            if self.sign(".") {
                let Some(Token::Name(name)) = self.peek().cloned() else { return Err("a name is missing after “.”".into()) };
                self.at += 1;
                value = match name.as_str() {
                    "year" | "month" | "day" | "hour" | "minute" | "second" => format!("({value}).{name}"),
                    _ => format!("({value})[{}]", quoted(&name)),
                };
            } else if self.sign("[") {
                value = format!("({value})[{}]", self.expression(0)?);
                self.need("]")?;
            } else {
                return Ok(value);
            }
        }
    }

    fn field(&mut self, name: &str) -> Result<String> {
        let mut next = || {
            if !matches!(self.tokens.get(self.at), Some(Token::Sign("."))) {
                return None;
            }
            let Some(Token::Name(n)) = self.tokens.get(self.at + 1) else { return None };
            self.at += 2;
            Some(n.clone())
        };
        let (of, mut name) = match name.to_lowercase().as_str() {
            "this" => match next() {
                Some(n) => ("this.", n),
                None => return Ok("this".into()),
            },
            // Groups show the rows themselves, so a list of them is what is in each row.
            "rows" => match next() {
                Some(n) => ("", n),
                None => return Err("“rows” can only be used with a field after it, such as “rows.file.link”".into()),
            },
            _ => ("", name.to_owned()),
        };
        if name != "file" {
            return Ok(if of.is_empty() { format!("note[{}]", quoted(&name)) } else { format!("this[{}]", quoted(&name)) });
        }
        name = next().unwrap_or_default().to_lowercase();
        let file = format!("{of}file");
        Ok(match name.as_str() {
            "" => file,
            "name" => format!("{file}.basename"),
            "link" => format!("{file}.asLink()"),
            "path" | "folder" | "ext" | "size" | "ctime" | "mtime" | "tags" => format!("{file}.{name}"),
            "cday" => format!("{file}.ctime.date()"),
            "mday" => format!("{file}.mtime.date()"),
            "etags" => format!("{file}.tags"),
            "inlinks" => format!("{file}.backlinks"),
            "outlinks" => format!("{file}.links"),
            "aliases" => if of.is_empty() { "note[\"aliases\"]".into() } else { "this[\"aliases\"]".into() },
            "day" => format!("date({file}.basename)"),
            "frontmatter" => match next() {
                Some(n) if of.is_empty() => format!("note[{}]", quoted(&n)),
                Some(n) => format!("this[{}]", quoted(&n)),
                None => format!("{file}.properties"),
            },
            _ => return Err(format!("“file.{name}” is not known here")),
        })
    }

    fn call(&mut self, name: &str) -> Result<String> {
        let start = self.at;
        // What is in brackets here is not an expression.
        if matches!(name, "date" | "dur") {
            let mut words = Vec::new();
            while let Some(Token::Name(w) | Token::Number(w)) = self.peek() {
                words.push(w.clone());
                self.at += 1;
                self.sign(",");
            }
            if !words.is_empty() && self.sign(")") {
                let text = words.join(" ").to_lowercase();
                if name == "dur" {
                    return Ok(format!("duration({})", quoted(&text)));
                }
                let named = |n: &str| period(n, self.today);
                let day = match text.as_str() {
                    "now" => return Ok("now()".into()),
                    "today" => return Ok("today()".into()),
                    "tomorrow" | "yesterday" => named(&text).map(|p| p.0),
                    "sow" | "som" | "soy" => named(["this week", "this month", "this year"][["sow", "som", "soy"].iter().position(|w| *w == text).unwrap()]).map(|p| p.0),
                    "eow" | "eom" | "eoy" => named(["this week", "this month", "this year"][["eow", "eom", "eoy"].iter().position(|w| *w == text).unwrap()]).map(|p| p.1),
                    _ => None,
                };
                if let Some(day) = day {
                    return Ok(format!("date({})", quoted(&day.to_string())));
                }
                if text.starts_with(|c: char| c.is_ascii_digit()) {
                    return Ok(format!("date({})", quoted(&text.to_uppercase())));
                }
            }
            self.at = start;
        }
        let mut args = Vec::new();
        while !self.sign(")") {
            args.push(self.expression(0)?);
            if !self.sign(",") {
                self.need(")")?;
                break;
            }
        }
        let is = |n: usize| if args.len() == n { Ok(()) } else { Err(format!("“{name}” needs {n} values")) };
        let method = |of: &str, name: &str, args: &[String]| format!("({of}).{name}({})", args.join(", "));
        Ok(match name {
            "contains" | "econtains" | "icontains" => {
                is(2)?;
                // Links and lists of links are compared as they are, and text without regard to case if asked.
                if name == "icontains" { format!("({}).toString().lower().contains(({}).toString().lower())", args[0], args[1]) } else { method(&args[0], "contains", &args[1..]) }
            }
            "startswith" | "endswith" => {
                is(2)?;
                method(&args[0], if name == "startswith" { "startsWith" } else { "endsWith" }, &args[1..])
            }
            "length" => {
                is(1)?;
                format!("({}).length", args[0])
            }
            "lower" | "upper" | "reverse" | "unique" | "sort" | "sum" | "flat" => {
                is(1)?;
                method(&args[0], name, &[])
            }
            "average" => {
                is(1)?;
                method(&args[0], "mean", &[])
            }
            "string" => {
                is(1)?;
                method(&args[0], "toString", &[])
            }
            "nonnull" => {
                is(1)?;
                format!("({}).filter(!value.isEmpty())", args[0])
            }
            "floor" | "ceil" => {
                is(1)?;
                method(&args[0], name, &[])
            }
            "round" => method(args.first().ok_or("“round” needs a number")?, "round", &args[1..]),
            "join" => {
                let of = args.first().ok_or("“join” needs a list")?;
                method(of, "join", &[args.get(1).cloned().unwrap_or("\", \"".into())])
            }
            "split" | "replace" => method(args.first().ok_or_else(|| format!("“{name}” needs a text"))?, name, &args[1..]),
            "min" | "max" | "number" | "link" | "list" | "date" => format!("{name}({})", args.join(", ")),
            "array" => format!("list({})", args.join(", ")),
            "dur" => format!("duration({})", args.join(", ")),
            "default" => {
                is(2)?;
                format!("if(({0}).isEmpty(), {1}, {0})", args[0], args[1])
            }
            "choice" => {
                is(3)?;
                format!("if({})", args.join(", "))
            }
            "dateformat" => {
                is(2)?;
                // yyyy-MM-dd is written YYYY-MM-DD in bases, and cccc is dddd.
                let pattern: String = args[1].chars().map(|c| match c {
                    'y' => 'Y',
                    'd' => 'D',
                    'c' | 'E' => 'd',
                    c => c,
                }).collect();
                method(&args[0], "format", &[pattern])
            }
            _ => return Err(format!("the function “{name}” is not supported here")),
        })
    }

    /// What stands after FROM.
    fn files(&mut self, least: u8) -> Result<String> {
        let mut left = if self.sign("-") || self.sign("!") {
            format!("!({})", self.files(3)?)
        } else if self.sign("(") {
            let inner = self.files(0)?;
            self.need(")")?;
            inner
        } else {
            let token = self.peek().cloned();
            self.at += 1;
            match token {
                Some(Token::Tag(t)) => format!("file.hasTag({})", quoted(&t)),
                Some(Token::Text(t)) if t.trim_matches('/').is_empty() => "true".into(),
                Some(Token::Text(t)) => {
                    let t = t.trim_matches('/');
                    format!("(file.inFolder({}) || file.path == {} || file.path == {})", quoted(t), quoted(t), quoted(&format!("{t}.md")))
                }
                Some(Token::Link(l)) if l.is_empty() => "file.hasLink(this.file)".into(),
                Some(Token::Link(l)) => format!("file.hasLink({})", quoted(&l)),
                Some(Token::Name(n)) if n.eq_ignore_ascii_case("outgoing") => {
                    self.need("(")?;
                    let Some(Token::Link(l)) = self.peek().cloned() else { return Err("“outgoing” needs a link".into()) };
                    self.at += 1;
                    self.need(")")?;
                    if !l.is_empty() {
                        return Err("“outgoing” only works for the note that the query is in: outgoing([[]])".into());
                    }
                    "this.file.links.contains(file.asLink())".into()
                }
                _ => return Err("FROM needs a #tag, a \"folder\" or a [[link]]".into()),
            }
        };
        while let Some((strength, sign)) = self.peek().and_then(between).filter(|b| b.0 >= least && b.0 <= 2) {
            self.at += 1;
            let right = self.files(strength + 1)?;
            left = format!("({left} {sign} {right})");
        }
        Ok(left)
    }

    /// The name after AS.
    fn alias(&mut self) -> Result<Option<String>> {
        if !self.word("as") {
            return Ok(None);
        }
        match self.peek().cloned() {
            Some(Token::Text(n) | Token::Name(n)) => {
                self.at += 1;
                Ok(Some(n))
            }
            _ => Err("a name is missing after AS".into()),
        }
    }
}

/// What a condition says about tasks, if it is about them and not about their notes.
fn about_tasks(tokens: &[Token]) -> Option<String> {
    let name = |t: &Token| matches!(t, Token::Name(n) if matches!(n.to_lowercase().as_str(), "completed" | "checked" | "fullycompleted"));
    let day = |t: &[Token]| -> Option<String> {
        match t {
            [Token::Name(d), Token::Sign("("), Token::Name(w) | Token::Number(w), Token::Sign(")")] if d.eq_ignore_ascii_case("date") => Some(w.to_lowercase()),
            _ => None,
        }
    };
    match tokens {
        [one] if name(one) => Some("done".into()),
        [Token::Sign("!"), one] if name(one) => Some("not done".into()),
        [Token::Sign("("), inner @ .., Token::Sign(")")] => about_tasks(inner),
        [one, Token::Sign("="), Token::Name(v)] if name(one) => Some(if v.eq_ignore_ascii_case("true") { "done" } else { "not done" }.into()),
        [Token::Name(k)] if matches!(k.as_str(), "due" | "scheduled" | "start") => Some(format!("has {k} date")),
        [Token::Sign("!"), Token::Name(k)] if matches!(k.as_str(), "due" | "scheduled" | "start") => Some(format!("no {k} date")),
        [Token::Name(k), Token::Sign(sign), rest @ ..] if matches!(k.as_str(), "due" | "scheduled" | "start" | "completion") => {
            let side = match *sign {
                "=" => "on",
                "<" => "before",
                ">" => "after",
                "<=" => "on or before",
                ">=" => "on or after",
                _ => return None,
            };
            Some(format!("{} {side} {}", if k == "completion" { "done" } else { k }, day(rest)?))
        }
        [Token::Name(f), Token::Sign("("), Token::Name(of), Token::Sign(","), Token::Text(t) | Token::Tag(t), Token::Sign(")")] if f.to_lowercase().ends_with("contains") => match of.as_str() {
            "text" => Some(format!("description includes {t}")),
            "tags" => Some(format!("tags include {t}")),
            _ => None,
        },
        _ => None,
    }
}

/// `this` is the note with the query.
pub fn dataview(source: &str, index: &Index, this: Option<usize>, now: &ZonedDateTime) -> Result<Shown> {
    let mut r = Reader { tokens: tokens(source)?, at: 0, today: now.date(), depth: 0 };
    let Some(Token::Name(kind)) = r.peek().cloned() else { return Err("a query begins with TABLE, LIST or TASK".into()) };
    r.at += 1;
    let kind = kind.to_lowercase();
    if !matches!(kind.as_str(), "table" | "list" | "task") {
        return Err(if kind == "calendar" { "CALENDAR queries are not supported here".into() } else { format!("a query begins with TABLE, LIST or TASK, and not with “{kind}”") });
    }
    let named = !(r.word("without") && r.word("id"));
    let mut formulas = serde_json::Map::new();
    let mut titles = serde_json::Map::new();
    let mut order = Vec::new();
    if named {
        order.push("file.name".to_owned());
        titles.insert("file.name".into(), json!({ "displayName": "File" }));
    }
    // What can be changed in place is shown as it is, and the rest is worked out.
    let place = |text: String, formulas: &mut serde_json::Map<String, Json>| -> String {
        let plain = text.strip_prefix("note[").and_then(|t| t.strip_suffix(']')).and_then(|t| serde_json::from_str::<String>(t).ok());
        match (plain, text.as_str()) {
            (Some(name), _) => format!("note.{name}"),
            (None, "file.asLink()" | "file.basename") => "file.name".into(),
            _ => {
                let known = formulas.iter().find(|f| *f.1 == text).map(|f| f.0.clone());
                let name = known.unwrap_or_else(|| format!("c{}", formulas.len()));
                formulas.insert(name.clone(), text.into());
                format!("formula.{name}")
            }
        }
    };
    while kind != "task" && !r.at_clause() {
        let start = r.at;
        let text = r.expression(0)?;
        let written: String = r.tokens[start..r.at].iter().map(|t| match t {
            Token::Name(t) | Token::Number(t) | Token::Text(t) | Token::Link(t) | Token::Tag(t) => t.as_str(),
            Token::Sign(s) => s,
        }).collect();
        let title = r.alias()?;
        let property = place(text, &mut formulas);
        titles.insert(property.clone(), json!({ "displayName": title.unwrap_or(written) }));
        if !order.contains(&property) {
            order.push(property);
        }
        if !r.sign(",") {
            break;
        }
    }
    let mut filters = vec![json!("file.ext == \"md\"")];
    let (mut sort, mut group, mut limit, mut tasks) = (Vec::new(), None, None, String::new());
    while r.peek().is_some() {
        if r.word("from") {
            if !r.at_clause() {
                filters.push(r.files(0)?.into());
            }
        } else if r.word("where") {
            if kind != "task" {
                filters.push(r.expression(0)?.into());
                continue;
            }
            // Every part that must be true is about the tasks or about their notes.
            loop {
                let start = r.at;
                let text = r.expression(3);
                match (about_tasks(&r.tokens[start..r.at]), text) {
                    (Some(line), _) => tasks += &format!("{line}\n"),
                    (None, text) => filters.push(text?.into()),
                }
                if !matches!(r.peek().and_then(between), Some((2, _))) {
                    break;
                }
                r.at += 1;
            }
        } else if r.word("sort") {
            loop {
                let start = r.at;
                let text = r.expression(0)?;
                let down = r.word("desc") || r.word("descending");
                if !down && !r.word("asc") {
                    r.word("ascending");
                }
                match (kind.as_str(), &r.tokens[start]) {
                    ("task", Token::Name(k)) if matches!(k.as_str(), "due" | "scheduled" | "start" | "text") => {
                        tasks += &format!("sort by {}{}\n", if k == "text" { "description" } else { k }, if down { " reverse" } else { "" });
                    }
                    ("task", _) => tasks += &format!("sort by path{}\n", if down { " reverse" } else { "" }),
                    _ => sort.push(json!({ "property": place(text, &mut formulas), "direction": if down { "DESC" } else { "ASC" } })),
                }
                if !r.sign(",") {
                    break;
                }
            }
        } else if r.word("group") {
            if !r.word("by") {
                return Err("BY is missing after GROUP".into());
            }
            let text = r.expression(0)?;
            r.alias()?;
            if kind == "task" {
                tasks += "group by filename\n";
            } else {
                group = Some(place(text, &mut formulas));
            }
        } else if r.word("limit") {
            let Some(Token::Number(n)) = r.peek().cloned() else { return Err("LIMIT needs a number".into()) };
            r.at += 1;
            limit = n.parse::<u64>().ok();
        } else if r.is_word("flatten") {
            return Err("FLATTEN is not supported here".into());
        } else {
            return Err(match r.peek() {
                Some(Token::Name(n)) => format!("“{n}” is not expected"),
                _ => "there is something after the end of the query".into(),
            });
        }
    }
    if order.is_empty() {
        order.push("file.name".to_owned());
    }
    let view = json!({
        "type": if kind == "list" { "list" } else { "table" }, "name": "Query", "order": order, "sort": sort,
        "groupBy": group.map(|g| json!({ "property": g, "direction": "ASC" })), "limit": if kind == "task" { None } else { limit },
    });
    let base = json!({ "filters": { "and": filters }, "formulas": formulas, "properties": titles, "views": [view] }).to_string();
    if kind != "task" {
        return Ok(Shown::Files(base));
    }
    let table = Base::parse(&base)?.table(0, None, "", index, this, now);
    let files: Vec<usize> = table.groups.iter().flat_map(|g| g.rows.iter().map(|r| r.entry)).collect();
    if !tasks.contains("group by") {
        tasks += "group by filename\n";
    }
    if let Some(n) = limit {
        tasks += &format!("limit {n}\n");
    }
    Ok(Shown::Tasks(Query::parse(&tasks, index, this, now.date())?.answer(index, Some(&files))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn queries() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("Books")).unwrap();
        for (name, text) in [
            ("Books/Dune", "---\nrating: 9\nauthor: \"[[Herbert]]\"\ntags: [book, scifi]\nread: 2026-02-01\n---\n- [ ] return it 📅 2026-03-01\n- [x] buy it\n"),
            ("Books/Emma", "---\nrating: 7\nauthor: Austen\ntags: book\n---\nPages:: 474\n[[Dune]]\n"),
            ("Books/Ulysses", "---\ntags: book\n---\nLong. [pages:: 730] and more\n**Due Date**:: 2026-04-01\n"),
            ("Home", "[[Books/Dune]]\n- [ ] sleep #rest\n"),
            ("Herbert", ""),
        ] {
            fs::write(d.path().join(format!("{name}.md")), text).unwrap();
        }
        fs::write(d.path().join("Books/cover.png"), "").unwrap();
        let index = Index::scan(d.path(), None).unwrap();
        let now: ZonedDateTime = "2026-03-11T12:00:00[UTC]".parse().unwrap();
        let ask = |q: &str| -> Result<String> {
            Ok(match dataview(q, &index, index.find("Home.md"), &now)? {
                Shown::Files(base) => {
                    let table = Base::parse(&base)?.table(0, None, "", &index, index.find("Home.md"), &now);
                    let rows = |g: &crate::Group| g.rows.iter().map(|r| r.cells.iter().map(|c| c.as_ref().map_or_else(|e| format!("!{e}"), |v| v.text(&index))).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join(" ");
                    table.groups.iter().map(|g| g.value.as_ref().map_or(String::new(), |v| format!("{}: ", v.text(&index))) + &rows(g)).collect::<Vec<_>>().join("; ")
                }
                Shown::Tasks(a) => a.groups.iter().map(|g| format!("{}: {}", g.name, g.tasks.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(", "))).collect::<Vec<_>>().join("; "),
            })
        };
        for (query, want) in [
            ("LIST FROM #book", "Dune.md Emma.md Ulysses.md"),
            ("list from \"Books\" and -#scifi", "Emma.md Ulysses.md"),
            ("LIST rating FROM #book WHERE rating >= 7 SORT rating DESC", "Dune.md,9 Emma.md,7"),
            ("TABLE WITHOUT ID file.link, rating AS \"Points\", pages + 1\nFROM #book\nSORT rating asc", "Emma.md,7,475 Dune.md,9, Ulysses.md,,731"),
            ("LIST WHERE contains(author, \"Aus\") OR author = [[Herbert]]", "Dune.md Emma.md"),
            ("LIST WHERE author = null AND contains(file.tags, \"#book\")", "Ulysses.md"),
            ("LIST WHERE due-date > date(today) + dur(2 weeks)", "Ulysses.md"),
            ("LIST WHERE read >= date(2026-02-01) AND read < date(som)", "Dune.md"),
            ("LIST FROM [[Dune]]", "Emma.md Home.md"),
            ("LIST FROM outgoing([[]])", "Dune.md"),
            ("LIST WHERE file.name != this.file.name AND !contains(file.folder, \"Books\")", "Herbert.md"),
            ("TABLE dateformat(read, \"dd.MM.yyyy\") AS D WHERE read", "Dune.md,01.02.2026"),
            ("TABLE default(rating, \"none\"), length(file.outlinks) FROM #book LIMIT 1", "Dune.md,9,1"),
            ("TABLE rows.rating FROM #book GROUP BY choice(rating > 8, \"good\", \"other\")", "good: Dune.md,9; other: Emma.md,7 Ulysses.md,"),
            ("TASK", "Dune: return it, buy it; Home: sleep #rest"),
            ("TASK FROM \"Books\" WHERE !completed", "Dune: return it"),
            ("TASK WHERE !completed AND due < date(today)", "Dune: return it"),
            ("TASK WHERE contains(tags, \"#rest\")", "Home: sleep #rest"),
            ("TASK WHERE rating = 9 and completed", "Dune: buy it"),
        ] {
            assert_eq!(ask(query).as_deref(), Ok(want), "{query}");
        }
        for query in ["", "SHOW x", "TABLE a,", "LIST FROM", "LIST FROM x", "LIST WHERE (a", "LIST WHERE foo(a)", "LIST FLATTEN a", "LIST WHERE \"a", "TABLE a b", "LIST LIMIT many", &format!("LIST WHERE {}a", "(".repeat(5000))] {
            let result = ask(query);
            assert!(result.is_err() || query == "LIST FROM", "{query}: {result:?}");
        }
    }
}
