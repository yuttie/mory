//! The views a schema names, each some of the rows in groups with their sums, and the actions, each a
//! row to be added begun from given values. Neither changes what the rows say. The web app draws a
//! view and moried works one out for `read_table`: `frontend/src/tables.ts` is the twin of what is
//! here, held to it by `fixtures/tables/views.json`.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use serde_yaml::Value;

use super::formula::{number_text, Expression};
use super::{is_number, resolve, scalar, Column, Kind, Schema, SEPARATOR};

/// Some of the rows of a table, and how they are listed.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Arrangement {
    pub name: String,
    /// The column rows alike in are put together by: a datetime by its day.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The columns added up, for each group and for all.
    pub sum: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<Sort>,
    /// What the rows shown hold: all of these.
    #[serde(rename = "where")]
    pub filters: Vec<Filter>,
    /// The columns shown, in order: all, where none is named.
    pub columns: Vec<String>,
}

/// The order of the rows: which way it goes is said within it, so that it cannot be said of none.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sort {
    /// The column it goes by: not `key`, which in a table is the column its rows are named by.
    pub by: String,
    pub descending: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Filter {
    pub column: String,
    /// One of these.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub any: Vec<String>,
    /// Or a day no longer ago than this many, today counted as the first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_days: Option<u32>,
}

/// What a new row is begun with, for its reader to go over the fields of `edit`. Every action begins
/// it as one: a column under `set` holds what is given there, and any other its default, or nothing.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Action {
    pub name: String,
    /// The table the row is added to, where it is another than the action's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub into: Option<String>,
    pub set: Vec<Setting>,
    /// The columns to go over before it is added: all, where none is named.
    pub edit: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Setting {
    pub column: String,
    /// The text of the cell, `=today` and `=now` for when the action is taken, or a formula of the
    /// row it is taken of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Or the column whose cell it is in that row, as it is recorded there: what `=weight` alone asks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Which of the table's `derived` holds it for each row.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub derived: Option<usize>,
    #[serde(skip)]
    pub expression: Option<Expression>,
}

/// How many days `last 10d` or `last 2w` goes back.
fn last_days(text: &str) -> Option<u32> {
    let amount = text.strip_prefix("last ")?.trim();
    let (count, days) = amount.strip_suffix('d').map(|count| (count, 1)).or_else(|| amount.strip_suffix('w').map(|count| (count, 7)))?;
    let all = count.bytes().all(|byte| byte.is_ascii_digit()) && !count.is_empty() && count.len() <= 4;
    all.then(|| count.parse::<u32>().ok()).flatten().map(|count| count * days).filter(|days| *days > 0)
}

/// Reads the views and the actions under `table`, into `schema`, whose columns are read already.
/// One that does not read whole is left out, and said to be.
pub(super) fn read(note: &str, table: &Value, schema: &mut Schema) {
    for (key, what) in [("views", "view"), ("actions", "action"), ("row_actions", "row action")] {
        let entries = match table.get(key) {
            None | Some(Value::Null) => continue,
            Some(Value::Mapping(entries)) => entries,
            Some(_) => {
                schema.problems.push(format!("{key} is not read: name each {what} under it."));
                continue;
            },
        };
        for (name, declared) in entries {
            let Some(name) = scalar(name).filter(|name| !name.trim().is_empty()) else {
                schema.problems.push(format!("The name of a {what} is not text."));
                continue;
            };
            let read = match key {
                "views" => view(&name, declared, schema).map(|view| schema.views.push(view)),
                "actions" => action(note, &name, declared, schema, false).map(|action| schema.actions.push(action)),
                _ => action(note, &name, declared, schema, true).map(|action| schema.row_actions.push(action)),
            };
            if let Err(why) = read {
                schema.problems.push(format!("The {what} {name} is not read: {why}."));
            }
        }
    }
}

/// The columns `key` names, as a list or one alone.
fn names(declared: &Value, key: &str) -> Result<Vec<String>, String> {
    let names = match declared.get(key) {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Sequence(names)) => names.iter().map(scalar).collect::<Option<Vec<_>>>(),
        Some(name) => scalar(name).map(|name| vec![name]),
    };
    names.ok_or_else(|| format!("its {key} names no columns"))
}

/// The columns `key` chooses among all, which it is left out for: a list of none would read as none.
fn chosen(declared: &Value, key: &str) -> Result<Vec<String>, String> {
    let chosen = names(declared, key)?;
    if chosen.is_empty() && declared.get(key).is_some_and(Value::is_sequence) {
        return Err(format!("its {key} is an empty list: leave it out for all the columns"));
    }
    Ok(chosen)
}

fn only(declared: &Value, known: &[&str]) -> Result<(), String> {
    let keys = match declared {
        Value::Null => return Ok(()),
        Value::Mapping(keys) => keys,
        _ => return Err(format!("it is no mapping of {}", known.join(", "))),
    };
    match keys.iter().map(|(key, _)| scalar(key).unwrap_or_default()).find(|key| !known.contains(&key.as_str())) {
        Some(unknown) => Err(format!("it has no key {unknown}: it takes {}", known.join(", "))),
        None => Ok(()),
    }
}

fn column<'a>(schema: &'a Schema, name: &str) -> Result<&'a Column, String> {
    schema.columns.iter().find(|column| column.name == name).ok_or_else(|| format!("the table has no field {name}"))
}

fn view(name: &str, declared: &Value, schema: &Schema) -> Result<Arrangement, String> {
    only(declared, &["group", "sum", "sort", "where", "columns"])?;
    let one = |key: &str| match declared.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => scalar(value).map(Some).ok_or_else(|| format!("its {key} names no column")),
    };
    let mut view = Arrangement {
        name: name.to_owned(),
        group: one("group")?,
        sum: names(declared, "sum")?,
        sort: declared.get("sort").filter(|sort| !sort.is_null()).map(sort).transpose()?,
        filters: Vec::new(),
        columns: chosen(declared, "columns")?,
    };
    for name in view.group.iter().chain(&view.sum).chain(view.sort.as_ref().map(|sort| &sort.by)).chain(&view.columns) {
        column(schema, name)?;
    }
    for name in &view.sum {
        summed(column(schema, name)?)?;
        // A sum is shown under its column.
        if !view.columns.is_empty() && !view.columns.contains(name) {
            return Err(format!("its sum of {name} has no place to be shown: add {name} to its columns too"));
        }
    }
    match declared.get("where") {
        None | Some(Value::Null) => {},
        Some(Value::Mapping(filters)) => {
            for (name, wanted) in filters {
                let name = scalar(name).ok_or("its where names no column")?;
                let field = column(schema, &name)?;
                let any = match wanted {
                    Value::Sequence(values) => values.iter().map(scalar).collect::<Option<Vec<_>>>().filter(|values| !values.is_empty()),
                    // Nothing is what a cell left empty holds.
                    Value::Null => Some(vec![String::new()]),
                    value => scalar(value).map(|value| vec![value]),
                };
                let any = any.ok_or_else(|| format!("its where says no value of {name}, nor a list of them"))?;
                view.filters.push(match &any[..] {
                    [text] if (matches!(field.kind, Kind::Date | Kind::Datetime) || field.formula.is_some()) && text.starts_with("last ") => Filter {
                        column: name,
                        last_days: Some(last_days(text).ok_or_else(|| format!("\"{text}\" is no time: write last 10d, or last 2w"))?),
                        any: Vec::new(),
                    },
                    // What no cell of the column may hold is not asked for, as it is not `set`: the view would
                    // list nothing, and nobody say why. What a formula comes to is not known here.
                    _ => match any.iter().find_map(|text| field.fault(text).filter(|_| !text.is_empty() && field.formula.is_none())) {
                        Some(why) => return Err(format!("its where asks of {name} what it does not take: {why}")),
                        None => Filter { column: name, any, last_days: None },
                    },
                });
            }
        },
        Some(_) => return Err("its where is no mapping of columns to values".to_owned()),
    }
    Ok(view)
}

/// The order a view's `sort` asks for: a column alone, from the least, or a mapping of it and which way.
fn sort(declared: &Value) -> Result<Sort, String> {
    if let Some(by) = scalar(declared) {
        return Ok(Sort { by, descending: false });
    }
    only(declared, &["by", "descending"]).map_err(|why| format!("in its sort, {why}"))?;
    Ok(Sort {
        by: declared.get("by").and_then(scalar).ok_or("its sort names no column under by")?,
        descending: match declared.get("descending") {
            None | Some(Value::Null) => false,
            Some(value) => value.as_bool().ok_or("the descending of its sort is neither true nor false")?,
        },
    })
}

/// Whether a column can be added up. What a formula holds is known only with the tables it reaches,
/// and asked again then.
pub fn summed(column: &Column) -> Result<(), String> {
    match column.kind {
        Kind::Integer | Kind::Number => Ok(()),
        _ => Err(format!("{} holds no number to add up", column.name)),
    }
}

/// Whether a column holds the days `last 10d` looks back over, asked of a formula as `summed` is.
pub fn dated(column: &Column) -> Result<(), String> {
    match column.kind {
        Kind::Date | Kind::Datetime => Ok(()),
        _ => Err(format!("{} holds no day to look back to", column.name)),
    }
}

fn action(note: &str, name: &str, declared: &Value, schema: &Schema, of_row: bool) -> Result<Action, String> {
    only(declared, if of_row { &["into", "set", "edit"] } else { &["set", "edit"] })?;
    let into = match declared.get("into") {
        None | Some(Value::Null) => None,
        Some(link) => {
            let into = link.as_str().and_then(|link| resolve(note, link)).filter(|path| path.ends_with(".csv") && super::paths_of(path).is_some());
            Some(into.ok_or("its into names no .csv file")?)
        },
    };
    let writable = |name: &str| -> Result<(), String> {
        match column(schema, name)?.formula {
            Some(_) => Err(format!("{name} is worked out, so nothing is written there")),
            None => Ok(()),
        }
    };
    let edit = chosen(declared, "edit")?;
    if into.is_none() {
        edit.iter().try_for_each(|name| writable(name))?;
    }
    let mut set = Vec::new();
    match declared.get("set") {
        None | Some(Value::Null) => {},
        Some(Value::Mapping(values)) => {
            for (name, value) in values {
                let name = scalar(name).ok_or("its set names no column")?;
                if into.is_none() {
                    writable(&name)?;
                }
                let text = match value {
                    Value::Null => String::new(),
                    value => scalar(value).ok_or_else(|| format!("what it sets {name} to is no value"))?,
                };
                let mut setting = Setting { column: name.clone(), text: None, from: None, derived: None, expression: None };
                if text.starts_with('=') && text != "=today" && text != "=now" {
                    if !of_row {
                        return Err(format!("{name}: only =today and =now are worked out for an action of no row"));
                    }
                    let expression = Expression::parse(&text).map_err(|why| format!("{name}: {why}"))?;
                    known(&expression, schema).map_err(|why| format!("{name}: {why}"))?;
                    match &expression {
                        // Not worked out, so that the cell keeps its spelling, as `1.50`, and whoever has the
                        // row needs no moried to begin the next.
                        Expression::Name(path) if path.len() == 1 && column(schema, &path[0]).is_ok_and(|column| column.formula.is_none() && !column.unread) => {
                            setting.from = Some(path[0].clone());
                        },
                        _ => {
                            setting.expression = Some(expression);
                            setting.text = Some(text);
                        },
                    }
                }
                else {
                    if into.is_none() {
                        taken(column(schema, &name)?, &text)?;
                    }
                    setting.text = Some(text);
                }
                set.push(setting);
            }
        },
        Some(_) => return Err("its set is no mapping of columns to values".to_owned()),
    }
    Ok(Action { name: name.to_owned(), into, set, edit })
}

/// Whether a column takes the text an action sets, by its form alone.
pub(super) fn taken(column: &Column, text: &str) -> Result<(), String> {
    let read = match text {
        "" => true,
        "=today" => column.kind == Kind::Date,
        "=now" => column.kind == Kind::Datetime,
        text => column.fault(text).is_none(),
    };
    if read && column.formula.is_none() { Ok(()) } else { Err(format!("{} does not take \"{text}\"", column.name)) }
}

/// Whether the columns of its own table a formula names are there. What the relations lead to is
/// asked as it is worked out.
pub(super) fn known(expression: &Expression, schema: &Schema) -> Result<(), String> {
    match expression.own_names().into_iter().find(|name| column(schema, name).is_err()) {
        Some(unknown) => Err(format!("the table has no field {unknown}")),
        None => Ok(()),
    }
}

/// Rows alike in the column grouped by.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Group {
    pub value: String,
    pub count: usize,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub sums: BTreeMap<String, String>,
}

fn place(columns: &[Column], name: &str) -> Option<usize> {
    columns.iter().position(|column| column.name == name)
}

/// The rows a view's `where` lets through, in the file's order.
pub fn matching(columns: &[Column], rows: &[Vec<String>], filters: &[Filter], today: chrono::NaiveDate) -> Vec<usize> {
    let filters: Vec<_> = filters.iter().filter_map(|filter| Some((place(columns, &filter.column)?, filter))).collect();
    let today_text = today.to_string();
    let from: Vec<_> = filters.iter()
        .map(|(_, filter)| filter.last_days.and_then(|days| today.checked_sub_days(chrono::Days::new(u64::from(days) - 1))).map(|day| day.to_string()))
        .collect();
    (0..rows.len())
        .filter(|row| filters.iter().zip(&from).all(|((at, filter), from)| {
            let cell = &rows[*row][*at];
            if filter.last_days.is_some() {
                let day = cell.get(..10).unwrap_or("");
                return !day.is_empty() && from.as_ref().is_none_or(|from| day >= from.as_str()) && day <= today_text.as_str();
            }
            let held = |wanted: &String| cell == wanted || (columns[*at].kind == Kind::Choices && cell.split(SEPARATOR).any(|part| part == wanted));
            // One never ticked is as unticked as one that says so.
            filter.any.iter().any(held) || (columns[*at].kind == Kind::Checkbox && cell.is_empty() && filter.any.iter().any(|wanted| wanted == "false"))
        }))
        .collect()
}

/// `rows` added up, by the names in `sum`.
pub fn sums(columns: &[Column], cells: &[Vec<String>], rows: &[usize], sum: &[String]) -> BTreeMap<String, String> {
    sum.iter()
        .filter_map(|name| Some((name, place(columns, name)?)))
        .map(|(name, at)| {
            // What a formula comes to is a number whatever its digits; a cell that does not read as
            // one is marked in the table, and adds nothing.
            let read = |cell: &String| cell.parse::<f64>().ok().filter(|_| columns[at].formula.is_some() || is_number(cell, true));
            (name.clone(), number_text(rows.iter().filter_map(|row| read(&cells[*row][at])).sum()))
        })
        .collect()
}

/// `rows` in groups, in the order each is first met.
pub fn grouped(columns: &[Column], cells: &[Vec<String>], rows: &[usize], group: &str, sum: &[String]) -> Vec<Group> {
    let Some(at) = place(columns, group) else {
        return Vec::new();
    };
    let mut order: Vec<(&str, Vec<usize>)> = Vec::new();
    let mut found: HashMap<&str, usize> = HashMap::new();
    for row in rows {
        let cell = cells[*row][at].as_str();
        let value = match columns[at].kind {
            // As it is written, whose day is the one it was recorded on wherever it is read.
            Kind::Datetime => cell.get(..10).unwrap_or(cell),
            // One never ticked is as unticked as one that says so.
            Kind::Checkbox if cell.is_empty() => "false",
            _ => cell,
        };
        let index = *found.entry(value).or_insert_with(|| {
            order.push((value, Vec::new()));
            order.len() - 1
        });
        order[index].1.push(*row);
    }
    order.into_iter()
        .map(|(value, rows)| Group { value: value.to_owned(), count: rows.len(), sums: sums(columns, cells, &rows, sum) })
        .collect()
}
