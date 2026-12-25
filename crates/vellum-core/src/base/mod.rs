//! Bases: tables, cards and lists of files, described in `.base` files.

mod eval;
mod expr;
mod value;

pub use value::{Link, Val};

use crate::index::Index;
use crate::props::parse_yaml;
use eval::{Locals, Row, unique};
use expr::Expr;
use jiff::ZonedDateTime as Zoned;
use rayon::prelude::*;
use serde_json::Value as Json;
use std::cmp::Ordering;

pub struct Base {
    filter: Filter,
    formulas: Vec<(String, Result<Expr, String>)>,
    titles: Vec<(String, String)>,
    summaries: Vec<(String, Result<Expr, String>)>,
    pub views: Vec<View>,
}

#[derive(Default)]
pub struct View {
    /// `table`, `cards`, `list`, `kanban`, or something that a plugin draws.
    pub kind: String,
    pub name: String,
    filter: Filter,
    order: Vec<String>,
    /// Properties, and whether the largest value comes first.
    pub sort: Vec<(String, bool)>,
    group: Option<(String, bool)>,
    group_order: Option<Vec<Json>>,
    limit: Option<usize>,
    summaries: Vec<(String, String)>,
    /// The property with a picture for a card.
    pub image: Option<String>,
}

impl View {
    /// The property of notes that groups are made by, if it is one that can be changed.
    pub fn group_property(&self) -> Option<&str> {
        let name = &self.group.as_ref()?.0;
        (!name.starts_with("file.") && !name.starts_with("formula.")).then(|| name.strip_prefix("note.").unwrap_or(name))
    }
}

enum Filter {
    All(Vec<Filter>),
    Any(Vec<Filter>),
    None(Vec<Filter>),
    Is(Expr),
}

impl Default for Filter {
    fn default() -> Filter {
        Filter::All(Vec::new())
    }
}

pub struct Table {
    pub columns: Vec<Column>,
    /// One without a name if the view has no groups.
    pub groups: Vec<Group>,
    /// How many files there are, of which a limit may hide some.
    pub total: usize,
}

pub struct Column {
    pub property: String,
    pub title: String,
}

pub struct Group {
    pub value: Option<Val>,
    pub rows: Vec<Line>,
    /// The name and result for each column that has a summary.
    pub summaries: Vec<Option<(String, String)>>,
}

pub struct Line {
    pub entry: usize,
    pub cells: Vec<Result<Val, String>>,
    pub image: Option<Val>,
}

const DEEPEST: usize = 40;

impl Filter {
    fn read(json: &Json, depth: usize) -> Result<Filter, String> {
        if depth > DEEPEST {
            return Err("the filters have too many levels".into());
        }
        let list = |v: &Json| match v {
            Json::Array(all) => all.iter().map(|f| Filter::read(f, depth + 1)).collect::<Result<Vec<_>, _>>(),
            Json::Null => Ok(Vec::new()),
            one => Ok(vec![Filter::read(one, depth + 1)?]),
        };
        match json {
            Json::Null => Ok(Filter::default()),
            Json::String(s) if s.trim().is_empty() => Ok(Filter::default()),
            Json::String(s) => expr::parse(s).map(Filter::Is).map_err(|e| format!("The filter “{s}” cannot be read: {e}")),
            Json::Bool(b) => Ok(Filter::Is(Expr::Literal(Val::Bool(*b)))),
            Json::Object(o) => {
                let mut all = Vec::new();
                for (key, value) in o {
                    all.push(match key.as_str() {
                        "and" => Filter::All(list(value)?),
                        "or" => Filter::Any(list(value)?),
                        "not" => Filter::None(list(value)?),
                        _ => return Err(format!("“{key}” is not a kind of filter; there are “and”, “or” and “not”")),
                    });
                }
                Ok(if all.len() == 1 { all.remove(0) } else { Filter::All(all) })
            }
            Json::Array(_) => Ok(Filter::All(list(json)?)),
            Json::Number(_) => Err("a number is not a filter".into()),
        }
    }

    fn matches(&self, row: &Row) -> bool {
        match self {
            Filter::All(all) => all.iter().all(|f| f.matches(row)),
            Filter::Any(all) => all.is_empty() || all.iter().any(|f| f.matches(row)),
            Filter::None(all) => !all.iter().any(|f| f.matches(row)),
            // A filter that makes no sense for a file does not include it.
            Filter::Is(e) => row.eval(e, Locals::default()).is_ok_and(|v| v.truthy()),
        }
    }
}

fn pairs(json: &Json) -> impl Iterator<Item = (&String, &Json)> {
    json.as_object().into_iter().flatten()
}

fn text(json: &Json) -> Option<String> {
    match json {
        Json::String(s) => Some(s.clone()),
        Json::Number(n) => Some(n.to_string()),
        Json::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

impl Base {
    pub fn parse(yaml: &str) -> Result<Base, String> {
        let json = if yaml.trim().is_empty() { Json::Null } else { parse_yaml(yaml).map_err(|e| format!("This base is not valid YAML: {e}"))? };
        if !json.is_object() && !json.is_null() {
            return Err("This is not a base: it has no “views” or “filters”".into());
        }
        let formulas = |json: &Json| pairs(json).filter_map(|(k, v)| Some((k.clone(), expr::parse(&text(v)?)))).collect();
        let sorted = |v: &Json| {
            let descending = v["direction"].as_str().is_some_and(|d| d.eq_ignore_ascii_case("desc"));
            Some((text(v.get("property").unwrap_or(v))?, descending))
        };
        let mut views = Vec::new();
        for v in json["views"].as_array().into_iter().flatten() {
            let kind = v["type"].as_str().unwrap_or("table").to_owned();
            views.push(View {
                name: text(&v["name"]).unwrap_or_else(|| kind.clone()),
                kind,
                filter: Filter::read(&v["filters"], 0)?,
                order: v["order"].as_array().into_iter().flatten().filter_map(text).collect(),
                sort: v["sort"].as_array().into_iter().flatten().filter_map(sorted).collect(),
                group: sorted(&v["groupBy"]),
                group_order: v["groupOrder"].as_array().cloned(),
                limit: v["limit"].as_u64().map(|n| n as usize),
                summaries: pairs(&v["summaries"]).filter_map(|(k, v)| Some((k.clone(), text(v)?))).collect(),
                image: text(&v["image"]),
            });
        }
        if views.is_empty() {
            views.push(View { kind: "table".into(), name: "Table".into(), ..View::default() });
        }
        Ok(Base {
            filter: Filter::read(&json["filters"], 0)?,
            formulas: formulas(&json["formulas"]),
            titles: pairs(&json["properties"]).filter_map(|(k, v)| Some((k.clone(), text(&v["displayName"])?))).collect(),
            summaries: formulas(&json["summaries"]),
            views,
        })
    }

    pub fn title(&self, property: &str) -> String {
        let short = |p: &str| p.strip_prefix("note.").unwrap_or(p).to_owned();
        match self.titles.iter().find(|t| short(&t.0) == short(property)) {
            Some((_, title)) => title.clone(),
            None => match property.strip_prefix("file.") {
                Some(name) => format!("file {name}"),
                None => short(property.strip_prefix("formula.").unwrap_or(property)),
            },
        }
    }

    /// Finds and arranges the files of a view. `sort` replaces how the view sorts them, and `only`
    /// keeps rows that show this text.
    pub fn table(&self, view: usize, sort: Option<&(String, bool)>, only: &str, index: &Index, this: Option<usize>, now: &Zoned) -> Table {
        let view = &self.views[view.min(self.views.len() - 1)];
        let sort = sort.map_or(&view.sort[..], std::slice::from_ref);
        let order = if view.order.is_empty() { vec!["file.name".to_owned()] } else { view.order.clone() };
        let only = only.trim().to_lowercase();
        let mut found: Vec<(Vec<Val>, Line)> = (0..index.entries.len())
            .into_par_iter()
            .filter_map(|entry| {
                let row = Row::new(self, index, now, entry, this);
                if !self.filter.matches(&row) || !view.filter.matches(&row) {
                    return None;
                }
                let cells: Vec<_> = order.iter().map(|p| row.property(p)).collect();
                if !only.is_empty() && !cells.iter().flatten().any(|c| c.text(index).to_lowercase().contains(&only)) {
                    return None;
                }
                let keys = view.group.iter().chain(sort).map(|(p, _)| row.property(p).unwrap_or(Val::Null)).collect();
                let image = view.image.as_ref().and_then(|p| row.property(p).ok()).filter(|v| !v.is_empty());
                Some((keys, Line { entry, cells, image }))
            })
            .collect();
        let grouped = usize::from(view.group.is_some());
        let compare = |a: &Val, b: &Val, descending: bool| match (a.is_empty(), b.is_empty()) {
            // Files without a value come last either way.
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            _ if descending => b.order(a, index),
            _ => a.order(b, index),
        };
        found.par_sort_by(|(a, x), (b, y)| {
            let keys = a.iter().zip(b).skip(grouped).zip(sort).map(|((a, b), (_, descending))| compare(a, b, *descending));
            keys.fold(Ordering::Equal, Ordering::then).then_with(|| x.entry.cmp(&y.entry))
        });
        let total = found.len();
        found.truncate(view.limit.unwrap_or(usize::MAX));

        let mut groups: Vec<Group> = Vec::new();
        match &view.group {
            None => groups.push(Group { value: None, rows: found.into_iter().map(|f| f.1).collect(), summaries: Vec::new() }),
            Some((_, descending)) => {
                // A stable sort keeps the order inside of the groups.
                found.sort_by(|(a, _), (b, _)| compare(&a[0], &b[0], *descending));
                for (keys, line) in found {
                    let value = keys.into_iter().next().unwrap_or(Val::Null);
                    let same = |g: &&mut Group| g.value.as_ref().is_some_and(|v| v.same(&value) || v.is_empty() && value.is_empty());
                    match groups.last_mut().filter(same) {
                        Some(g) => g.rows.push(line),
                        None => groups.push(Group { value: Some(value), rows: vec![line], summaries: Vec::new() }),
                    }
                }
                if let Some(wanted) = &view.group_order {
                    let mut all: Vec<Option<Group>> = groups.into_iter().map(Some).collect();
                    let mut take = |w: &Json| {
                        let name = text(w).unwrap_or_default();
                        let is = |v: &Val| if w.is_null() { v.is_empty() } else { v.text(index) == name || matches!(v, Val::Link(l) if value::wiki(&name).is_some_and(|w| w.0 == l.target)) };
                        let found = all.iter_mut().find(|g| g.as_ref().and_then(|g| g.value.as_ref()).is_some_and(is)).and_then(Option::take);
                        found.unwrap_or(Group { value: Some(if w.is_null() { Val::Null } else { Val::Text(name) }), rows: Vec::new(), summaries: Vec::new() })
                    };
                    groups = wanted.iter().map(&mut take).collect();
                }
            }
        }
        for group in &mut groups {
            group.summaries = order.iter().enumerate().map(|(column, property)| {
                let short = |p: &str| p.strip_prefix("note.").unwrap_or(p).to_owned();
                let (_, name) = view.summaries.iter().find(|s| short(&s.0) == short(property))?;
                let values: Vec<Val> = group.rows.iter().map(|r| r.cells[column].clone().unwrap_or(Val::Null)).collect();
                let result = match self.summaries.iter().find(|s| s.0 == *name) {
                    Some((_, Ok(e))) => {
                        let row = Row::new(self, index, now, group.rows.first()?.entry, this);
                        row.eval(e, Locals(&[("values", Val::List(values))])).map_or_else(|e| e, |v| v.text(index))
                    }
                    Some((_, Err(e))) => e.clone(),
                    None => summary(name, &values, index).map_or_else(|| "–".into(), |v| v.text(index)),
                };
                Some((name.clone(), result))
            }).collect();
        }
        let columns = order.into_iter().map(|property| Column { title: self.title(&property), property }).collect();
        Table { columns, groups, total }
    }
}

fn summary(name: &str, values: &[Val], index: &Index) -> Option<Val> {
    let numbers: Vec<f64> = values.iter().filter_map(|v| if let Val::Number(n) = v { Some(*n) } else { None }).collect();
    let dates = || values.iter().filter(|v| matches!(v, Val::Date(..)));
    let first = || dates().min_by(|a, b| a.order(b, index)).cloned();
    let last = || dates().max_by(|a, b| a.order(b, index)).cloned();
    let count = |f: &dyn Fn(&Val) -> bool| Some(Val::Number(values.iter().filter(|v| f(v)).count() as f64));
    let some = |n: f64| (!numbers.is_empty()).then_some(Val::Number(n));
    let sum: f64 = numbers.iter().sum();
    let mean = sum / numbers.len() as f64;
    let (least, most) = (numbers.iter().copied().fold(f64::INFINITY, f64::min), numbers.iter().copied().fold(f64::NEG_INFINITY, f64::max));
    match name {
        "Average" => some(mean),
        "Min" => some(least),
        "Max" => some(most),
        "Sum" => some(sum),
        "Range" if numbers.is_empty() => match (last()?, first()?) {
            (Val::Date(b, _), Val::Date(a, _)) => Some(Val::Duration(value::Length::between(&b, &a))),
            _ => None,
        },
        "Range" => some(most - least),
        "Median" => {
            let mut sorted = numbers.clone();
            sorted.sort_by(f64::total_cmp);
            let half = sorted.len() / 2;
            (!sorted.is_empty()).then(|| Val::Number(if sorted.len() % 2 == 1 { sorted[half] } else { (sorted[half - 1] + sorted[half]) / 2.0 }))
        }
        "Stddev" => some((numbers.iter().map(|n| (n - mean).powi(2)).sum::<f64>() / numbers.len() as f64).sqrt()),
        "Earliest" => first(),
        "Latest" => last(),
        "Checked" => count(&|v| matches!(v, Val::Bool(true))),
        "Unchecked" => count(&|v| matches!(v, Val::Bool(false))),
        "Empty" => count(&Val::is_empty),
        "Filled" => count(&|v| !v.is_empty()),
        "Unique" => {
            let filled: Vec<Val> = values.iter().filter(|v| !v.is_empty()).cloned().collect();
            Some(Val::Number(unique(&filled).len() as f64))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
