//! The language of filters and formulas: reading it.

use super::value::Val;
use regex::RegexBuilder;

#[derive(Clone, Debug)]
pub enum Expr {
    Literal(Val),
    Name(String),
    List(Vec<Expr>),
    Member(Box<Expr>, String),
    At(Box<Expr>, Box<Expr>),
    /// A function, or a method of a value.
    Call(Option<Box<Expr>>, String, Vec<Expr>),
    Not(Box<Expr>),
    Minus(Box<Expr>),
    Two(&'static str, Box<Expr>, Box<Expr>),
}

#[derive(Clone, Debug, PartialEq)]
enum Token<'a> {
    Number(f64),
    Text(String),
    Name(&'a str),
    Regex(&'a str, &'a str),
    Sign(&'static str),
}

/// More than any real formula has.
const LONGEST: usize = 600;
const DEEPEST: usize = 60;

const SIGNS: [&str; 22] = ["==", "!=", ">=", "<=", "&&", "||", "+", "-", "*", "/", "%", "!", "<", ">", "(", ")", "[", "]", ",", ".", "{", "}"];

fn tokens(src: &str) -> Result<Vec<Token<'_>>, String> {
    let mut out = Vec::new();
    let mut rest = src;
    loop {
        rest = rest.trim_start();
        let Some(first) = rest.chars().next() else { return Ok(out) };
        if out.len() > LONGEST {
            return Err("this formula is too long".into());
        }
        // A slash divides after a value, and begins a pattern anywhere else.
        let after_value = matches!(out.last(), Some(Token::Number(_) | Token::Text(_) | Token::Name(_) | Token::Regex(..) | Token::Sign(")" | "]" | "}")));
        let end = if first == '"' || first == '\'' {
            let mut text = String::new();
            let mut chars = rest.char_indices().skip(1);
            loop {
                match chars.next().ok_or("a quote is not closed")? {
                    (i, c) if c == first => {
                        out.push(Token::Text(text));
                        break i + 1;
                    }
                    (_, '\\') => text.push(match chars.next().ok_or("a quote is not closed")?.1 {
                        'n' => '\n',
                        't' => '\t',
                        c => c,
                    }),
                    (_, c) => text.push(c),
                }
            }
        } else if first.is_ascii_digit() {
            let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
            let more = rest[digits..].strip_prefix('.').map_or(0, |r| r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len()));
            let end = if more > 0 { digits + 1 + more } else { digits };
            out.push(Token::Number(rest[..end].parse().map_err(|_| "a number is not valid")?));
            end
        } else if first.is_alphabetic() || first == '_' || first == '$' {
            let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$')).unwrap_or(rest.len());
            out.push(Token::Name(&rest[..end]));
            end
        } else if first == '/' && !after_value {
            let (mut escaped, mut class) = (false, false);
            let end = rest[1..]
                .find(|c: char| {
                    let found = c == '/' && !escaped && !class;
                    class = !escaped && (c == '[' || class && c != ']') || escaped && class;
                    escaped = c == '\\' && !escaped;
                    found
                })
                .ok_or("a pattern is not closed")?
                + 1;
            let flags = &rest[end + 1..];
            let flags = &flags[..flags.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(flags.len())];
            out.push(Token::Regex(&rest[1..end], flags));
            end + 1 + flags.len()
        } else {
            let sign = SIGNS.iter().find(|s| rest.starts_with(**s)).ok_or_else(|| format!("“{first}” does not belong here"))?;
            out.push(Token::Sign(sign));
            sign.len()
        };
        rest = &rest[end..];
    }
}

pub fn parse(src: &str) -> Result<Expr, String> {
    let tokens = tokens(src)?;
    let mut parser = Parser { tokens: &tokens, depth: 0 };
    let expr = parser.two(0)?;
    match parser.tokens.first() {
        None => Ok(expr),
        Some(t) => Err(unexpected(Some(t))),
    }
}

fn unexpected(token: Option<&Token>) -> String {
    match token {
        None => "this formula ends too early".into(),
        Some(Token::Sign(s)) => format!("“{s}” does not belong here"),
        Some(Token::Name(s)) => format!("“{s}” does not belong here"),
        Some(_) => "two values follow each other".into(),
    }
}

struct Parser<'a> {
    tokens: &'a [Token<'a>],
    depth: usize,
}

impl Parser<'_> {
    fn take(&mut self, sign: &str) -> bool {
        let found = matches!(self.tokens.first(), Some(Token::Sign(s)) if *s == sign);
        if found {
            self.tokens = &self.tokens[1..];
        }
        found
    }

    fn need(&mut self, sign: &str) -> Result<(), String> {
        if self.take(sign) { Ok(()) } else { Err(format!("“{sign}” is missing")) }
    }

    /// Operators from this level on, where higher ones are applied first.
    fn two(&mut self, level: usize) -> Result<Expr, String> {
        const LEVELS: [&[&str]; 6] = [&["||"], &["&&"], &["==", "!="], &["<", ">", "<=", ">="], &["+", "-"], &["*", "/", "%"]];
        let Some(signs) = LEVELS.get(level) else { return self.one() };
        let mut left = self.two(level + 1)?;
        while let Some(Token::Sign(s)) = self.tokens.first() {
            let s = *s;
            if !signs.contains(&s) {
                break;
            }
            self.tokens = &self.tokens[1..];
            left = Expr::Two(s, Box::new(left), Box::new(self.two(level + 1)?));
        }
        Ok(left)
    }

    fn one(&mut self) -> Result<Expr, String> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err("this formula has too many levels".into());
        }
        let expr = if self.take("!") {
            Expr::Not(Box::new(self.one()?))
        } else if self.take("-") {
            Expr::Minus(Box::new(self.one()?))
        } else {
            let mut expr = self.value()?;
            loop {
                if self.take(".") {
                    let Some(Token::Name(name)) = self.tokens.first() else { return Err("a name is missing after “.”".into()) };
                    let name = name.to_string();
                    self.tokens = &self.tokens[1..];
                    expr = if self.take("(") { Expr::Call(Some(Box::new(expr)), name, self.list(")")?) } else { Expr::Member(Box::new(expr), name) };
                } else if self.take("[") {
                    let at = self.two(0)?;
                    self.need("]")?;
                    expr = Expr::At(Box::new(expr), Box::new(at));
                } else {
                    break expr;
                }
            }
        };
        self.depth -= 1;
        Ok(expr)
    }

    fn list(&mut self, end: &str) -> Result<Vec<Expr>, String> {
        let mut all = Vec::new();
        while !self.take(end) {
            if !all.is_empty() {
                self.need(",")?;
                if self.take(end) {
                    break;
                }
            }
            all.push(self.two(0)?);
        }
        Ok(all)
    }

    fn value(&mut self) -> Result<Expr, String> {
        let (first, rest) = self.tokens.split_first().ok_or_else(|| unexpected(None))?;
        self.tokens = rest;
        Ok(match first {
            Token::Number(n) => Expr::Literal(Val::Number(*n)),
            Token::Text(t) => Expr::Literal(Val::Text(t.clone())),
            Token::Regex(source, flags) => {
                let regex = RegexBuilder::new(source).case_insensitive(flags.contains('i')).multi_line(flags.contains('m')).dot_matches_new_line(flags.contains('s')).build();
                Expr::Literal(Val::Regex(regex.map_err(|_| format!("the pattern /{source}/ is not valid"))?, flags.contains('g')))
            }
            Token::Name("true") => Expr::Literal(Val::Bool(true)),
            Token::Name("false") => Expr::Literal(Val::Bool(false)),
            Token::Name("null" | "undefined") => Expr::Literal(Val::Null),
            Token::Name(name) => {
                if self.take("(") { Expr::Call(None, name.to_string(), self.list(")")?) } else { Expr::Name(name.to_string()) }
            }
            Token::Sign("(") => {
                let inner = self.two(0)?;
                self.need(")")?;
                inner
            }
            Token::Sign("[") => Expr::List(self.list("]")?),
            t => return Err(unexpected(Some(t))),
        })
    }
}
