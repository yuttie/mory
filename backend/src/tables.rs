//! Tables: records kept in a CSV file, one a line, whose columns a note of the same name says the
//! types of. `item.csv` holds the rows and the `table:` block of `item.md` the schema, so the rows
//! open in a spreadsheet and what they mean is read beside them. The web app and the table tools
//! both read a table through `read` and change one through `commit`, so what a cell may hold, and
//! what a change does to the tables that name its rows, is decided here alone.
//!
//! A row added where the last file is full (`rows::FULL`) begins the next, `item.2.csv` after
//! `item.csv`, since a commit holds the whole of each file it changes. However many there are, the
//! table is one, and is named by `item.csv` (`Files::numbers`).
//!
//! A row has no ID of its own: a change names the version of the table it was made of and the row's
//! place there, and is made of the row that reads the same now (`Places`). Only the cells a change
//! names are rewritten (`csv`).
//!
//! A formula's column is worked out here and written nowhere: the file has what was recorded.
//!
//! A row of another table is named by what its `key` column says, so a file read without mory still
//! says which item was bought. A key renamed is renamed wherever it is named, in the same commit.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use anyhow::{Context, Result};
use git2::{Index, ObjectType, Oid, Repository};
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use sha1::{Digest, Sha1};

use crate::csv::Csv;
use crate::models;

pub mod arrangement;
mod calculation;
mod formula;
mod rows;
pub mod searched;

use arrangement::{Action, Arrangement};
use calculation::Calculation;
use formula::Expression;
use rows::{File, Row, Rows};

/// Why a change is not made, as the reader is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Text,
    Integer,
    Number,
    Date,
    Datetime,
    Checkbox,
    Choice,
    Choices,
    Relation,
    Url,
    Note,
    Image,
}

impl Kind {
    const ALL: [(&'static str, Kind); 12] = [
        ("text", Kind::Text),
        ("integer", Kind::Integer),
        ("number", Kind::Number),
        ("date", Kind::Date),
        ("datetime", Kind::Datetime),
        ("checkbox", Kind::Checkbox),
        ("choice", Kind::Choice),
        ("choices", Kind::Choices),
        ("relation", Kind::Relation),
        ("url", Kind::Url),
        ("note", Kind::Note),
        ("image", Kind::Image),
    ];

    fn named(name: &str) -> Option<Kind> {
        Self::ALL.iter().find(|(known, _)| *known == name).map(|(_, kind)| *kind)
    }

    /// What a cell names by its path, for a type that names a file of the repository.
    fn file(self) -> Option<&'static str> {
        match self {
            Kind::Note => Some("note"),
            Kind::Image => Some("image"),
            _ => None,
        }
    }
}

/// How the name of an image ends: of the types every browser draws, since it is there to be seen.
const IMAGES: [&str; 9] = [".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".svg", ".bmp", ".ico"];

/// What parts the values of a `choices` cell.
const SEPARATOR: char = ';';

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Column {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub required: bool,
    /// The values a `choice` or a `choices` takes: any, for a `choices` that lists none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// The table a `relation` names a row of, from the repository's root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub multiline: bool,
    /// What a new row holds unless it says otherwise, as the schema writes it: `=today` too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// What each row's value is worked out by, as the schema writes it. The file has no such column.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
    #[serde(skip)]
    expression: Option<Expression>,
    /// How many decimals a worked-out number is shown with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    /// Whether the schema has the column: one only the file has is shown as text.
    pub declared: bool,
    /// Whether what the schema says of the column is read. Nothing is written to one it is not.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
}

impl Column {
    pub(crate) fn text(name: &str, declared: bool) -> Self {
        Column {
            name: name.to_owned(),
            kind: Kind::Text,
            required: false,
            options: Vec::new(),
            to: None,
            unit: None,
            step: None,
            multiline: false,
            default: None,
            formula: None,
            expression: None,
            decimals: None,
            declared,
            unread: false,
        }
    }

    /// Why `text` is no value of the column, by its form alone: whether a row or a file it names
    /// is there is asked of the repository.
    fn fault(&self, text: &str) -> Option<String> {
        if text.contains('\0') {
            return Some("holds a null byte".to_owned());
        }
        match self.kind {
            Kind::Text | Kind::Relation | Kind::Note => None,
            Kind::Integer => (!is_number(text, false)).then(|| format!("\"{text}\" is not a whole number")),
            Kind::Number => (!is_number(text, true)).then(|| format!("\"{text}\" is not a number")),
            Kind::Date => crate::plans::date(text).is_err().then(|| format!("\"{text}\" is not a date as YYYY-MM-DD")),
            Kind::Datetime => (text.len() == 10 || !crate::urgency::is_written(text))
                .then(|| format!("\"{text}\" is not a datetime with its offset, as 2026-01-31 09:00:00+09:00")),
            Kind::Checkbox => (text != "true" && text != "false").then(|| format!("\"{text}\" is neither true nor false")),
            Kind::Choice => (!self.options.iter().any(|option| option == text))
                .then(|| format!("\"{text}\" is not one of {}", self.options.join(", "))),
            Kind::Choices => {
                let mut seen = BTreeSet::new();
                text.split(SEPARATOR).find_map(|part| {
                    if part.is_empty() || part.trim() != part {
                        Some(format!("\"{text}\" is not values parted by \"{SEPARATOR}\" alone"))
                    }
                    else if !seen.insert(part) {
                        Some(format!("\"{part}\" is there twice"))
                    }
                    else if !self.options.is_empty() && !self.options.iter().any(|option| option == part) {
                        Some(format!("\"{part}\" is not one of {}", self.options.join(", ")))
                    }
                    else {
                        None
                    }
                })
            },
            // Only what a click may open: a `javascript:` address would run in the web app. The parser
            // mends one without its slashes or with a line end in it, which a browser reads otherwise.
            Kind::Url => (!["http://", "https://"].iter().any(|scheme| text.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme)))
                || text.contains(char::is_whitespace)
                || url::Url::parse(text).is_err())
                .then(|| format!("\"{text}\" is not an http or https address")),
            Kind::Image => (!IMAGES.iter().any(|end| text.to_ascii_lowercase().ends_with(end)))
                .then(|| format!("\"{text}\" is not the name of an image, which ends with one of {}", IMAGES.join(", "))),
        }
    }

    /// What the column's default comes to now.
    fn default_now(&self) -> Option<String> {
        self.default.as_deref().map(at_present)
    }
}

/// What a schema gives a new cell, `=today` and `=now` being worked out.
fn at_present(text: &str) -> String {
    let now = || chrono::Utc::now().with_timezone(&crate::urgency::local_zone());
    match text {
        "=today" => now().format("%Y-%m-%d").to_string(),
        "=now" => now().format("%Y-%m-%d %H:%M:%S%:z").to_string(),
        literal => literal.to_owned(),
    }
}

/// Digits, with a sign and, where `fraction` lets them, decimals: as every reader of a CSV takes a
/// number, and no longer than JavaScript holds exactly.
fn is_number(text: &str, fraction: bool) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (whole, decimals) = match digits.split_once('.') {
        Some((whole, decimals)) if fraction => (whole, Some(decimals)),
        Some(_) => return false,
        None => (digits, None),
    };
    let all = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    all(whole) && decimals.is_none_or(all) && digits.len() <= 16
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Schema {
    pub columns: Vec<Column>,
    /// The column other tables name a row of this one by.
    pub key: Option<String>,
    /// The columns the search of the notes finds a row by: none, for a table it passes over.
    pub search: Vec<String>,
    pub views: Vec<Arrangement>,
    /// What begins a new row, and what does so from one that is there.
    pub actions: Vec<Action>,
    pub row_actions: Vec<Action>,
    /// What of it is not read, one sentence each.
    pub problems: Vec<String>,
    /// Whether the frontmatter it is in does not read, so that nothing is known of it.
    pub unread: bool,
}

fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

/// The schema the note at `note` declares, or nothing for a note with no `table:` block. A field
/// that does not read is a column all the same, so its values are still shown, but it is `unread`
/// and `problems` says why.
pub fn schema_of(note: &str, metadata: Option<&Value>) -> Option<Schema> {
    let table = metadata?.get("table")?;
    let mut schema = Schema::default();
    let Some(fields) = table.get("fields").and_then(Value::as_mapping).filter(|fields| !fields.is_empty()) else {
        schema.problems.push("table has no fields: name each column under it with its type, as `date: date`.".to_owned());
        return Some(schema);
    };
    for (name, declared) in fields {
        let Some(name) = scalar(name).filter(|name| !name.is_empty()) else {
            schema.problems.push("A field's name is not text.".to_owned());
            continue;
        };
        let column = match field(note, &name, declared) {
            Ok(column) => column,
            Err(why) => {
                schema.problems.push(format!("The field {name} is not read: {why}."));
                Column { unread: true, formula: formula_in(declared), ..Column::text(&name, true) }
            },
        };
        schema.columns.push(column);
    }
    for at in 0..schema.columns.len() {
        let known = schema.columns[at].expression.as_ref().map(|expression| arrangement::known(expression, &schema));
        if let Some(Err(why)) = known {
            let column = &mut schema.columns[at];
            column.unread = true;
            schema.problems.push(format!("The field {} is not read: {why}.", column.name));
        }
    }
    if schema.columns.iter().all(|column| column.formula.is_some()) {
        schema.problems.push("Every field is worked out, so there is nothing to record.".to_owned());
    }
    for unknown in table.as_mapping().into_iter().flatten().filter_map(|(key, _)| scalar(key)).filter(|key| !KEYS.contains(&key.as_str())) {
        schema.problems.push(format!("table has no key {unknown}: it takes {}.", KEYS.join(", ")));
    }
    match table.get("key") {
        None | Some(Value::Null) => {},
        Some(key) => match scalar(key).filter(|key| schema.columns.iter().any(|column| column.name == *key)) {
            Some(key) if schema.columns.iter().any(|column| column.name == key && column.formula.is_some()) => {
                schema.problems.push(format!("The key {key} is worked out, where one is recorded: another row could come to be named so."));
            },
            Some(key) if schema.columns.iter().any(|column| column.name == key && column.kind == Kind::Image) => {
                schema.problems.push(format!("The key {key} is an image, where a row is named by a text: a relation would show the path of a file, which changes as it is moved."));
            },
            Some(key) => {
                // Still the key: what names its rows is not lost with it.
                if fields.iter().any(|(name, field)| scalar(name).as_ref() == Some(&key) && field.get("required") == Some(&Value::Bool(false))) {
                    schema.problems.push(format!("The field {key} says it is not required, but it is the key, which every row has."));
                }
                schema.key = Some(key);
            },
            None => schema.problems.push("The key names no field of the table.".to_owned()),
        },
    }
    searched::read(table, &mut schema);
    arrangement::read(note, table, &mut schema);
    Some(schema)
}

/// What `table` takes.
const KEYS: [&str; 6] = ["fields", "key", "search", "views", "actions", "row_actions"];

/// The formula of a field, whether or not it reads.
fn formula_in(declared: &Value) -> Option<String> {
    match declared {
        Value::String(text) if text.starts_with('=') => Some(text.clone()),
        Value::Mapping(_) => declared.get("formula").map(|formula| scalar(formula).unwrap_or_default()),
        _ => None,
    }
}

/// A field worked out: a formula alone, or a mapping with one.
fn computed(name: &str, formula: &str, declared: &Value) -> Result<Column, String> {
    let mut column = Column { kind: Kind::Number, formula: Some(formula.to_owned()), ..Column::text(name, true) };
    if let Some(unknown) = declared.as_mapping().into_iter().flatten().map(|(key, _)| scalar(key).unwrap_or_default())
        .find(|key| !["formula", "unit", "decimals"].contains(&key.as_str())) {
        return Err(format!("it has no key {unknown} beside its formula"));
    }
    column.unit = match declared.get("unit") {
        None | Some(Value::Null) => None,
        Some(unit) => Some(scalar(unit).ok_or("its unit is not text")?),
    };
    column.decimals = match declared.get("decimals") {
        None | Some(Value::Null) => None,
        Some(decimals) => Some(decimals.as_u64().filter(|decimals| *decimals <= 10).ok_or("its decimals are no whole number up to 10")? as u8),
    };
    column.expression = Some(Expression::parse(formula)?);
    Ok(column)
}

fn field(note: &str, name: &str, declared: &Value) -> Result<Column, String> {
    if let Some(formula) = formula_in(declared) {
        return computed(name, &formula, declared);
    }
    let mut column = Column::text(name, true);
    let options_of = |value: &Value| -> Result<Vec<String>, String> {
        let options: Option<Vec<String>> = value.as_sequence().and_then(|list| list.iter().map(scalar).collect());
        let options = options.filter(|options| !options.is_empty()).ok_or("its options are not a list of texts")?;
        if options.iter().any(|option| option.is_empty() || option.trim() != option) {
            return Err("an option is blank, or has white space around it".to_owned());
        }
        if options.iter().collect::<BTreeSet<_>>().len() != options.len() {
            return Err("an option is there twice".to_owned());
        }
        Ok(options)
    };
    let kind_of = |name: &str| Kind::named(name).ok_or_else(|| {
        let known: Vec<_> = Kind::ALL.iter().map(|(name, _)| *name).collect();
        format!("\"{name}\" is no type: use one of {}", known.join(", "))
    });
    match declared {
        Value::String(kind) => column.kind = kind_of(kind)?,
        Value::Sequence(_) => {
            column.kind = Kind::Choice;
            column.options = options_of(declared)?;
        },
        Value::Mapping(_) => {
            let text = |key: &str| match declared.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(value) => scalar(value).map(Some).ok_or_else(|| format!("its {key} is not text")),
            };
            let flag = |key: &str| match declared.get(key) {
                None | Some(Value::Null) => Ok(false),
                Some(value) => value.as_bool().ok_or_else(|| format!("its {key} is neither true nor false")),
            };
            column.kind = kind_of(&text("type")?.ok_or("it has no type")?)?;
            column.required = flag("required")?;
            column.multiline = flag("multiline")?;
            column.unit = text("unit")?;
            if let Some(step) = declared.get("step").filter(|step| !step.is_null()) {
                column.step = Some(step.as_f64().filter(|step| step.is_finite() && *step > 0.0).ok_or("its step is not a number above 0")?);
                if column.kind == Kind::Integer && column.step.is_some_and(|step| step.fract() != 0.0) {
                    return Err("its step is no whole number, as what it steps through is".to_owned());
                }
            }
            if let Some(options) = declared.get("options").filter(|options| !options.is_null()) {
                column.options = options_of(options)?;
            }
            if let Some(to) = text("to")? {
                column.to = Some(resolve(note, &to).filter(|to| to.ends_with(".csv") && paths_of(to).is_some()).ok_or("its to names no .csv file")?);
            }
            column.default = text("default")?;
        },
        _ => return Err("give it a type, as `date`, a list of choices, or a mapping with a type".to_owned()),
    }
    if let Some(unknown) = declared.as_mapping().into_iter().flatten().find_map(|(key, _)| {
        let key = scalar(key).unwrap_or_default();
        let known = match key.as_str() {
            "type" | "required" | "default" => true,
            "multiline" => column.kind == Kind::Text,
            "unit" | "step" => matches!(column.kind, Kind::Integer | Kind::Number),
            "options" => matches!(column.kind, Kind::Choice | Kind::Choices),
            "to" => column.kind == Kind::Relation,
            _ => false,
        };
        (!known).then_some(key)
    }) {
        return Err(format!("it has no key {unknown} by its type"));
    }
    match column.kind {
        Kind::Choice if column.options.is_empty() => return Err("a choice needs its options".to_owned()),
        Kind::Choices if column.options.iter().any(|option| option.contains(SEPARATOR)) => {
            return Err(format!("an option of choices holds a \"{SEPARATOR}\", which parts the values of a cell"));
        },
        Kind::Relation if column.to.is_none() => return Err("a relation needs to, the .csv file it names a row of".to_owned()),
        _ => {},
    }
    if let Some(default) = &column.default {
        let read = match default.as_str() {
            "=today" => column.kind == Kind::Date,
            "=now" => column.kind == Kind::Datetime,
            literal => !literal.starts_with('=') && column.fault(literal).is_none(),
        };
        if !read {
            return Err(format!("its default, \"{default}\", is no value of its type"));
        }
    }
    Ok(column)
}

/// The path of the repository a schema or a cell of the table of the note at `note` names, as a
/// link in the note would: from the root after a leading `/`, and from the note's directory
/// otherwise. Nothing for one that leads out of the repository, or names no file.
fn resolve(note: &str, link: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    let link = match link.strip_prefix('/') {
        Some(rooted) => rooted,
        None => {
            if let Some((directory, _)) = note.rsplit_once('/') {
                parts.extend(directory.split('/'));
            }
            link
        },
    };
    if link.is_empty() || link.ends_with('/') {
        return None;
    }
    for part in link.split('/') {
        match part {
            "" => return None,
            "." => {},
            ".." => {
                parts.pop()?;
            },
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// How the note at `note` names the file at `path`: from the root where `like` does, and from its
/// own directory where the file is under it.
fn spelled(note: &str, path: &str, like: &str) -> String {
    let directory = note.rsplit_once('/').map_or("", |(directory, _)| directory);
    let below = if directory.is_empty() { Some(path) } else { path.strip_prefix(directory).and_then(|rest| rest.strip_prefix('/')) };
    match below {
        Some(below) if !like.starts_with('/') => below.to_owned(),
        _ => format!("/{path}"),
    }
}

/// The note of the table whose rows are at `csv`.
fn note_of(csv: &str) -> String {
    paths_of(csv).map(|(note, _)| note).unwrap_or_default()
}

/// Whether two tables are in one directory, from which each names a file alike.
fn is_beside(one: &str, other: &str) -> bool {
    let directory = |csv: &str| csv.rsplit_once('/').map(|(directory, _)| directory.to_owned());
    directory(one) == directory(other)
}

/// How the table at `to` names the file the one at `from` names by `path`.
fn named_from(from: &str, to: &str, path: &str) -> String {
    let file = if is_beside(from, to) { None } else { resolve(&note_of(from), path) };
    file.map_or_else(|| path.to_owned(), |file| spelled(&note_of(to), &file, path))
}

/// The note and the CSV file of the table either names. `None` for a path that is neither.
pub fn paths_of(path: &str) -> Option<(String, String)> {
    let stem = path.strip_suffix(".csv").or_else(|| path.strip_suffix(".md"))?;
    (!stem.is_empty() && !stem.ends_with('/')).then(|| (format!("{stem}.md"), format!("{stem}.csv")))
}

/// The path of a table's file by its number: `item.csv` is the first of `item`, and `item.2.csv` the
/// next.
fn file_path(stem: &str, number: u32) -> String {
    if number == 1 { format!("{stem}.csv") } else { format!("{stem}.{number}.csv") }
}

/// The most files a table goes on in, far more than the web app could show. A number of four digits is
/// mostly a year, given by hand to a file of its own: `budget.2026.csv` beside `budget.csv`.
const LAST_NUMBER: u32 = 999;

/// The table and the number a path is of, as `file_path` spells one after the first. `None` for any
/// other, `item.1.csv` and `item.02.csv` among them: a file has one name.
fn numbered(path: &str) -> Option<(&str, u32)> {
    let (stem, spelt) = path.strip_suffix(".csv")?.rsplit_once('.')?;
    let number = spelt.parse::<u32>().ok().filter(|number| (2..=LAST_NUMBER).contains(number) && number.to_string() == spelt)?;
    (!stem.is_empty() && !stem.ends_with('/')).then_some((stem, number))
}

/// The files a commit holds, by path, read as they are asked for.
struct Files<'a> {
    repo: &'a Repository,
    blobs: HashMap<String, Oid>,
    /// The numbers of the files named as those a table goes on in, by what comes before them.
    later: HashMap<String, BTreeSet<u32>>,
}

impl<'a> Files<'a> {
    fn new(repo: &'a Repository, index: &Index) -> Self {
        let blobs: HashMap<String, Oid> = index.iter().filter_map(|entry| Some((String::from_utf8(entry.path).ok()?, entry.id))).collect();
        let mut later: HashMap<String, BTreeSet<u32>> = HashMap::new();
        for (stem, number) in blobs.keys().filter_map(|path| numbered(path)) {
            later.entry(stem.to_owned()).or_default().insert(number);
        }
        Files { repo, blobs, later }
    }

    fn text(&self, path: &str) -> Option<Result<String, String>> {
        let blob = self.repo.find_blob(*self.blobs.get(path)?).ok()?;
        Some(String::from_utf8(blob.content().to_vec()).map_err(|_| "it is not UTF-8 text".to_owned()))
    }

    /// The metadata and the title of the note at `path`.
    fn note(&self, path: &str) -> (Option<Value>, Option<String>) {
        let Some(blob) = self.blobs.get(path).and_then(|oid| self.repo.find_blob(*oid).ok()) else {
            return (None, None);
        };
        let (metadata, title, _) = crate::extract_listing(blob.content(), "text/markdown");
        (metadata, title)
    }

    /// The schema and the title of the note at `path`. Frontmatter that does not read declares a
    /// table all the same where it has a line for one: its rows are not to be taken for a file's no
    /// note says anything of, and changed as text.
    fn schema(&self, path: &str) -> (Option<Schema>, Option<String>) {
        let (metadata, title) = self.note(path);
        let schema = schema_of(path, metadata.as_ref()).or_else(|| unread_schema(path, metadata.as_ref(), &self.text(path)?.ok()?));
        (schema, title)
    }

    /// Whether the note at `path` declares a table.
    fn declares(&self, path: &str) -> bool {
        // Most frontmatter never says the word, and such a note needs no parsing.
        let says = |oid: &Oid| self.repo.find_blob(*oid).is_ok_and(|blob| says_table(blob.content()));
        path.ends_with(".md") && self.blobs.get(path).is_some_and(says) && self.schema(path).0.is_some()
    }

    /// The files that hold the rows of the table the note at `{stem}.md` declares, by their numbers:
    /// those there are, in order, whichever is missing. One beside a note of its own name that
    /// declares a table is that table's.
    fn numbers(&self, stem: &str) -> Vec<u32> {
        let first = self.blobs.contains_key(&file_path(stem, 1)).then_some(1);
        let later = self.later.get(stem).into_iter().flatten().filter(|number| !self.declares(&format!("{stem}.{number}.md")));
        first.into_iter().chain(later.copied()).collect()
    }

    /// The table that goes on in the file at `path`, by its name: `item.csv` for `item.2.csv`. `None`
    /// for a file that is a table's first, or no table's.
    fn continued(&self, path: &str) -> Option<String> {
        let (stem, number) = numbered(path)?;
        let goes_on = self.declares(&format!("{stem}.md")) && !self.declares(&format!("{stem}.{number}.md"));
        goes_on.then(|| file_path(stem, 1))
    }

    /// The table another names by `csv`. It has one name, its first file's, whether or not that is
    /// there: a second would be a second way to say one thing, and lost once that file is.
    fn named(&self, csv: &str) -> Result<Table, String> {
        if let Some(table) = self.continued(csv) {
            return Err(format!("{csv} goes on with the rows of {table}, which is what names them"));
        }
        Table::read(self, csv)
            .map_err(|refused| refused.0.trim_end_matches('.').to_owned())?
            .ok_or_else(|| format!("there is no table at {csv}"))
    }

    /// Every note a CSV file is beside, as a table's are.
    fn tables(&self) -> Vec<String> {
        let mut notes: Vec<String> = self.blobs
            .keys()
            .filter_map(|path| Some((path, path.strip_suffix(".md")?)))
            .filter(|(_, stem)| self.blobs.contains_key(&file_path(stem, 1)) || self.later.contains_key(*stem))
            .map(|(path, _)| path.clone())
            .collect();
        notes.sort();
        notes
    }

    /// Whether the note at `path` declares a table, whose CSV file its first row has yet to make.
    fn declares_unmade(&self, path: &str) -> bool {
        self.declares(path) && path.strip_suffix(".md").is_some_and(|stem| self.numbers(stem).is_empty())
    }

    /// The file of the table after its first that is at `version`, if one is.
    fn alone<'t>(&self, table: &'t Table, version: &str) -> Option<&'t str> {
        table.rows.files().skip(1).map(|(_, path, _)| path).find(|path| self.blobs.get(*path).is_some_and(|oid| models::same_version(version, &oid.to_string())))
    }

    /// The version of the table whose files are at `paths`, by their numbers. Of one file it is that
    /// file's, and of several the ID of a Git tree of them, which is written for the rows of that
    /// version to be found by it again (`rows_at`), as a blob's are. Nothing refers to the tree, so
    /// a `git gc` may clear it away, and whoever still names it is told to read the table again.
    fn version<'p>(&self, paths: impl Iterator<Item = (u32, &'p str)>) -> String {
        let mut files: Vec<(String, Oid)> = paths.filter_map(|(number, path)| Some((format!("{number}.csv"), *self.blobs.get(path)?))).collect();
        match &files[..] {
            [] => return "absent".to_owned(),
            [(_, only)] => return only.to_string(),
            _ => files.sort(),
        }
        let mut tree = Vec::new();
        for (name, oid) in &files {
            tree.extend_from_slice(format!("100644 {name}\0").as_bytes());
            tree.extend_from_slice(oid.as_bytes());
        }
        let written = models::write_past_git(|| self.repo.odb()?.write(ObjectType::Tree, &tree));
        written
            .or_else(|e| {
                tracing::warn!("Failed to write down which files a version of a table is of: {}", e);
                Oid::hash_object(ObjectType::Tree, &tree)
            })
            .map_or("absent".to_owned(), |oid| oid.to_string())
    }
}

/// The schema the note at `path` would declare, holding `content`.
fn schema_in(path: &str, content: &[u8]) -> Option<Schema> {
    let (metadata, _, _) = crate::extract_listing(content, "text/markdown");
    schema_of(path, metadata.as_ref()).or_else(|| unread_schema(path, metadata.as_ref(), std::str::from_utf8(content).ok()?))
}

/// The schema of a note whose frontmatter does not read, where it has a `table:` block all the same.
fn unread_schema(path: &str, metadata: Option<&Value>, text: &str) -> Option<Schema> {
    let why = metadata?.as_mapping().filter(|keys| keys.len() == 1)?.get("error")?.as_str()?;
    let problem = format!("The frontmatter of {path} does not read, so nothing is known of its columns: {why}.");
    text.lines()
        .any(|line| line.starts_with("table:"))
        .then(|| Schema { problems: vec![problem], unread: true, ..Schema::default() })
}

/// Whether the frontmatter of a note says the word, without which it declares no table.
fn says_table(content: &[u8]) -> bool {
    head(content).windows(5).any(|word| word == b"table")
}

/// The note up to the fence that ends its frontmatter, with what else is on that line, or all of it
/// where there is none.
fn head(content: &[u8]) -> &[u8] {
    let fence = content.windows(4).position(|text| text == b"\n---").map_or(content.len(), |at| at + 1);
    let end = content[fence..].iter().position(|byte| *byte == b'\n').map_or(content.len(), |at| fence + at);
    &content[..end]
}

/// The rows of the version `version` names (`Files::version`), or nothing where it names none.
fn rows_at(repo: &Repository, version: &str, own: &str) -> Option<Rows> {
    let id = models::version_named(version)?;
    let oid = Oid::from_str(id.trim_matches('"')).ok()?;
    let file = |number: u32, oid: Oid| {
        let text = String::from_utf8(repo.find_blob(oid).ok()?.content().to_vec()).ok()?;
        Some(File { number, path: own.to_owned(), csv: Csv::parse(&text).ok()? })
    };
    let Ok(tree) = repo.find_tree(oid) else {
        return Some(Rows::read(vec![file(1, oid)?]));
    };
    let mut files = tree
        .iter()
        .map(|entry| file(entry.name().ok()?.strip_suffix(".csv")?.parse().ok()?, entry.id()))
        .collect::<Option<Vec<_>>>()
        .filter(|files| !files.is_empty())?;
    files.sort_by_key(|file| file.number);
    Some(Rows::read(files))
}

/// A table as it stands while changes are made to it.
struct Table {
    /// The name of its first file, which is the table's own, whether or not the file is there.
    csv: String,
    schema: Option<Schema>,
    title: Option<String>,
    rows: Rows,
}

impl Table {
    /// The table at `path`, its note's or that of any of its CSV files. `None` where there is neither
    /// a CSV file nor a note declaring one.
    fn read(files: &Files, path: &str) -> Result<Option<Table>, Refused> {
        let first = files.continued(path);
        let Some((note, csv)) = paths_of(first.as_deref().unwrap_or(path)) else {
            return Ok(None);
        };
        // A note beside a file another table goes on in, which says nothing of it.
        if files.continued(&csv).is_some() {
            return Ok(None);
        }
        let (schema, title) = files.schema(&note);
        // No note says of a file without one that another goes on with it, whatever they are named.
        let numbers = match csv.strip_suffix(".csv") {
            Some(stem) if schema.is_some() => files.numbers(stem),
            _ => files.blobs.contains_key(&csv).then_some(1).into_iter().collect(),
        };
        let stem = csv.strip_suffix(".csv").unwrap_or(&csv);
        let held = numbers
            .into_iter()
            .map(|number| {
                let path = file_path(stem, number);
                let read = files.text(&path)
                    .ok_or_else(|| "it is no file".to_owned())
                    .and_then(|text| Csv::parse(&text?))
                    .and_then(|csv| match twice(csv.header.values()) {
                        Some(name) => Err(format!("two columns are named \"{name}\"")),
                        None => Ok(csv),
                    });
                match read {
                    Ok(csv) => Ok(File { number, path, csv }),
                    Err(why) => Err(Refused(format!("{path} cannot be read as a table: {why}."))),
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        let rows = match &schema {
            _ if !held.is_empty() => Rows::read(held),
            Some(schema) => Rows::unmade(&csv, &schema.columns.iter().filter(|column| column.formula.is_none()).map(|column| column.name.clone()).collect::<Vec<_>>()),
            None => return Ok(None),
        };
        Ok(Some(Table { csv, schema, title, rows }))
    }

    /// Add a row that holds nothing yet, and give its place: to the last file, or to one begun after
    /// it where that is full. A file no note declares is no table to go on in another, and one with no
    /// number left only grows.
    fn add_row(&mut self, files: &Files) -> usize {
        if let (Some(schema), Some(last), Some(stem)) = (&self.schema, self.rows.full(), self.csv.strip_suffix(".csv")) {
            // Passing over the name of another table's file, whether or not that has a row yet.
            let next = (last + 1..=LAST_NUMBER).find(|number| !files.declares(&format!("{stem}.{number}.md")));
            if let Some(number) = next {
                // The columns of the file before it, but for one worked out, which is written nowhere:
                // all of them where that would leave none, as a file has a column at least.
                let last = self.rows.last_names().to_vec();
                let worked_out = |name: &str| schema.columns.iter().any(|column| column.name == name && column.formula.is_some());
                let written: Vec<String> = last.iter().filter(|name| !worked_out(name)).cloned().collect();
                self.rows.begin(number, file_path(stem, number), if written.is_empty() { &last } else { &written });
            }
        }
        self.rows.push()
    }

    /// The columns, those the schema declares first and in its order, each with its place among
    /// those recorded, where it is one: a column worked out is none, whatever the file holds.
    fn columns(&self) -> Vec<(Column, Option<usize>)> {
        let declared = self.schema.as_ref().map_or(&[][..], |schema| &schema.columns);
        let mut columns: Vec<_> = declared.iter()
            .map(|column| (column.clone(), if column.formula.is_some() { None } else { self.rows.column(&column.name) }))
            .collect();
        for (place, name) in self.rows.names().iter().enumerate() {
            if !declared.iter().any(|column| column.name == *name) {
                columns.push((Column::text(name, false), Some(place)));
            }
        }
        columns
    }

    fn column_named(&self, name: &str) -> Option<Column> {
        self.columns().into_iter().map(|(column, _)| column).find(|column| column.name == name)
    }

    fn key(&self) -> Option<&str> {
        self.schema.as_ref()?.key.as_deref()
    }

    fn key_place(&self) -> Option<usize> {
        self.rows.column(self.key()?)
    }

    fn holds_key(&self, key: &str) -> usize {
        self.key_place().map_or(0, |place| self.rows.iter().filter(|row| row.get(place) == key).count())
    }
}

fn twice(names: &[String]) -> Option<&str> {
    let mut seen = BTreeSet::new();
    names.iter().find(|name| !seen.insert(name.as_str())).map(String::as_str)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Problem {
    /// The row, counted from 0. Nothing for what is said of the table.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<String>,
    pub message: String,
}

/// A table as the web app and the tools are given it.
#[derive(Debug, Serialize)]
pub struct View {
    /// The note declaring the schema. Nothing for a CSV file without one.
    pub note: Option<String>,
    pub csv: String,
    pub title: Option<String>,
    /// The version of the rows, which a change names: `absent` until a row makes the file.
    pub version: String,
    /// The CSV files the rows are in, each with how many of them.
    #[serde(skip)]
    pub files: Vec<(String, usize)>,
    pub key: Option<String>,
    /// The columns the search finds a row by, the first naming it there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub search: Vec<String>,
    pub columns: Vec<Column>,
    /// The rows in the files' order, each its cells in the order of `columns`.
    pub rows: Vec<Vec<String>>,
    pub views: Vec<Arrangement>,
    pub actions: Vec<Action>,
    pub row_actions: Vec<Action>,
    /// What the row actions set by a formula, one for each, of every row.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub derived: Vec<Vec<String>>,
    /// What some cell or the schema holds that is not read, at most `PROBLEMS_SHOWN` of them.
    pub problems: Vec<Problem>,
    pub problem_count: usize,
    /// For a CSV file no note declares, a schema worked out from what it holds, as a note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
}

/// A table without the rows its reader holds already.
#[derive(Debug, Serialize)]
pub struct Partial {
    /// What is said of the table as a whole. It is little beside the rows, and always given.
    #[serde(flatten)]
    head: serde_json::Map<String, serde_json::Value>,
    files: Vec<PartialFile>,
}

/// The rows of one of a table's CSV files.
#[derive(Debug, Serialize)]
struct PartialFile {
    csv: String,
    /// A digest of `held` as it is given, by which its reader says that it holds it.
    tag: String,
    count: usize,
    /// Nothing for rows its reader holds.
    #[serde(flatten)]
    held: Option<HeldRows>,
}

#[derive(Debug, Serialize)]
struct HeldRows {
    rows: Vec<Vec<String>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    derived: Vec<Vec<String>>,
}

impl View {
    /// The table for a reader who holds the rows `holds` names, by the tags they were given with.
    ///
    /// A tag is of the rows as they are shown rather than of their file: what a formula comes to may
    /// change with a row of another file, or of another table, and the columns with the schema.
    pub fn partial(mut self, holds: &BTreeSet<&str>) -> Result<Partial, serde_json::Error> {
        let mut rows = std::mem::take(&mut self.rows).into_iter();
        let mut derived: Vec<_> = std::mem::take(&mut self.derived).into_iter().map(Vec::into_iter).collect();
        let files = std::mem::take(&mut self.files)
            .into_iter()
            .map(|(csv, count)| {
                let held = HeldRows {
                    rows: rows.by_ref().take(count).collect(),
                    derived: derived.iter_mut().map(|cells| cells.by_ref().take(count).collect()).collect(),
                };
                let mut tag = digest(&held)?;
                tag.truncate(TAG_LENGTH);
                Ok(PartialFile { held: (!holds.contains(tag.as_str())).then_some(held), csv, tag, count })
            })
            .collect::<Result<_, serde_json::Error>>()?;
        let mut head = match serde_json::to_value(&self)? {
            serde_json::Value::Object(head) => head,
            _ => serde_json::Map::new(),
        };
        head.remove("rows");
        Ok(Partial { head, files })
    }
}

impl Partial {
    /// What names the whole table, whichever of its rows are given.
    pub fn version(&self) -> Result<String, serde_json::Error> {
        digest(&(&self.head, self.files.iter().map(|file| (&file.csv, &file.tag)).collect::<Vec<_>>()))
    }
}

/// Of a digest in hexadecimal, enough to tell the files of a table from each other. A reader sends
/// one for each file it holds, in the address of what it asks for.
const TAG_LENGTH: usize = 16;

/// The digest of a value as JSON.
fn digest(value: &impl Serialize) -> Result<String, serde_json::Error> {
    let mut digest = Sha1::new();
    serde_json::to_writer(&mut digest, value)?;
    Ok(format!("{:x}", digest.finalize()))
}

/// How many problems a table is given with: a column given another type may fault every row.
pub const PROBLEMS_SHOWN: usize = 500;

/// The table at `path`, its note's or its CSV file's, as HEAD holds it. `None` where there is none.
pub fn read(repo: &Repository, path: &str) -> Result<Option<View>> {
    let (index, _) = models::head_index(repo)?;
    let files = Files::new(repo, &index);
    let Some(table) = Table::read(&files, path)? else {
        return Ok(None);
    };
    Ok(Some(view(&files, &Rc::new(table))))
}

fn view(files: &Files, table: &Rc<Table>) -> View {
    let mut columns = table.columns();
    let calculation = Calculation::new(files, table.clone());
    let note = paths_of(&table.csv).map(|(note, _)| note).unwrap_or_default();
    let mut problems: Vec<Problem> = table.schema.iter()
        .flat_map(|schema| &schema.problems)
        .map(|message| Problem { row: None, column: None, message: message.clone() })
        .collect();
    let mut count = problems.len();
    let mut found = |row: Option<usize>, column: Option<&str>, message: String| {
        count += 1;
        if problems.len() < PROBLEMS_SHOWN {
            problems.push(Problem { row, column: column.map(str::to_owned), message });
        }
    };
    for (row, record) in table.rows.iter().enumerate() {
        if let Some((cells, width)) = record.beyond() {
            found(Some(row), None, format!("The row has {cells} cells for {width} columns."));
        }
    }
    // Which file has a column, where there are several: one of them may be another table's, or of none.
    let the_file = |column: &str| table.rows.file_with(column).filter(|_| table.rows.files().count() > 1);
    let mut worked_out: HashMap<String, Vec<String>> = HashMap::new();
    for (column, _) in &mut columns {
        let name = column.name.clone();
        if column.formula.is_some() && table.rows.column(&name).is_some() {
            let file = the_file(&name).unwrap_or("The file");
            found(None, Some(&name), format!("{file} has a column {name}, which the schema works out: what it holds there is not read."));
        }
        let Some(expression) = column.expression.as_ref().filter(|_| !column.unread) else {
            continue;
        };
        match calculation.kind(&table.csv, &name).and_then(|kind| Ok((kind, calculation.work_out(&table.csv, expression)?))) {
            Ok((kind, cells)) => {
                // A row or a file is found from the table that names it, and its name only shown here.
                column.kind = if kind == Kind::Relation || kind.file().is_some() { Kind::Text } else { kind };
                worked_out.insert(name, cells.iter().map(calculation::Value::shown).collect());
            },
            Err(why) => found(None, Some(&name), format!("{name} is not worked out: {why}.")),
        }
    }
    let arranged = arranged(table, &columns, &calculation, &mut found);
    // A file a new row begins with, which is refused as it is added where none is there.
    let absent = |csv: &str, column: &Column, path: &str| column.kind.file()
        .filter(|_| !path.is_empty() && !resolve(&note_of(csv), path).is_some_and(|path| files.blobs.contains_key(&path)));
    for column in columns.iter().map(|(column, _)| column) {
        if let Some((path, file)) = column.default.as_ref().and_then(|path| Some((path, absent(&table.csv, column, path)?))) {
            found(None, Some(&column.name), format!("There is no {file} at {path}, the default of {}, so a new row that names no other is refused.", column.name));
        }
    }
    for action in arranged.actions.iter().chain(&arranged.row_actions) {
        let into = action.into.as_ref().unwrap_or(&table.csv);
        // What a formula comes to differs from row to row.
        for setting in action.set.iter().filter(|setting| setting.derived.is_none()) {
            let column = calculation.table(into).ok().and_then(|there| there.column_named(&setting.column));
            if let Some((path, file)) = setting.text.as_ref().zip(column).and_then(|(path, column)| Some((path, absent(into, &column, path)?))) {
                found(None, action.into.is_none().then_some(setting.column.as_str()), format!("There is no {file} at {path}, which the action {} sets {} to.", action.name, setting.column));
            }
        }
    }
    for (column, place) in &columns {
        let name = Some(column.name.as_str());
        if table.schema.as_ref().is_some_and(|schema| !schema.unread) && !column.declared {
            let holder = the_file(&column.name).map_or(String::new(), |file| format!(" which {file} has,"));
            found(None, name, format!("The schema has no field {},{holder} so it is read as text.", column.name));
        }
        let named = match (column.kind, &column.to) {
            (Kind::Relation, Some(to)) => match keys_of(files, table, to) {
                Ok(keys) => Some(keys),
                Err(why) => {
                    found(None, name, format!("The rows {} names are not known: {why}.", column.name));
                    None
                },
            },
            _ => None,
        };
        let is_key = table.key() == name;
        let Some(place) = *place else {
            if (column.required || is_key) && table.rows.len() > 0 {
                found(None, name, format!("No row has a {}, as the file has no column of that name.", column.name));
            }
            continue;
        };
        let mut seen = BTreeSet::new();
        for (row, record) in table.rows.iter().enumerate() {
            let text = record.get(place);
            if text.is_empty() {
                if column.required || is_key {
                    found(Some(row), name, format!("{} is empty.", column.name));
                }
                continue;
            }
            if is_key && !seen.insert(text) {
                found(Some(row), name, format!("\"{text}\" names another row already."));
            }
            if is_key && text.trim() != text {
                found(Some(row), name, format!("\"{text}\" has white space around it, which no relation is written with."));
            }
            if let Some(fault) = column.fault(text) {
                found(Some(row), name, format!("{fault}."));
            }
            else if named.as_ref().is_some_and(|keys| !keys.contains(text)) {
                found(Some(row), name, format!("\"{text}\" is no row of {}.", column.to.as_deref().unwrap_or_default()));
            }
            else if let Some(file) = column.kind.file().filter(|_| !resolve(&note, text).is_some_and(|path| files.blobs.contains_key(&path))) {
                found(Some(row), name, format!("There is no {file} at {text}."));
            }
        }
    }
    let rows = table.rows
        .iter()
        .enumerate()
        .map(|(row, record)| {
            columns.iter()
                .map(|(column, place)| match place {
                    Some(place) => record.get(*place).to_owned(),
                    None => worked_out.get(&column.name).map_or(String::new(), |cells| cells[row].clone()),
                })
                .collect()
        })
        .collect();
    View {
        note: table.schema.is_some().then_some(note),
        csv: table.csv.clone(),
        title: table.title.clone(),
        version: files.version(table.rows.files().map(|(number, path, _)| (number, path))),
        files: table.rows.files().filter(|(_, path, _)| files.blobs.contains_key(*path)).map(|(_, path, count)| (path.to_owned(), count)).collect(),
        key: table.key().map(str::to_owned),
        search: table.schema.as_ref().map_or_else(Vec::new, |schema| schema.search.clone()),
        suggestion: table.schema.is_none().then(|| suggestion(table)),
        columns: columns.into_iter().map(|(column, _)| column).collect(),
        rows,
        views: arranged.views,
        actions: arranged.actions,
        row_actions: arranged.row_actions,
        derived: arranged.derived,
        problems,
        problem_count: count,
    }
}

#[derive(Default)]
struct Arranged {
    views: Vec<Arrangement>,
    actions: Vec<Action>,
    row_actions: Vec<Action>,
    derived: Vec<Vec<String>>,
}

/// Told of a problem: its row and its column, where it is of one.
type Found<'a> = dyn FnMut(Option<usize>, Option<&str>, String) + 'a;

/// The views and the actions of a table that can be taken, now that the tables they reach are there
/// to be asked; `found` is told why another cannot.
fn arranged(table: &Table, columns: &[(Column, Option<usize>)], calculation: &Calculation, found: &mut Found) -> Arranged {
    let mut arranged = Arranged::default();
    let Some(schema) = &table.schema else {
        return arranged;
    };
    for view in &schema.views {
        let held = |name: &String| columns.iter().map(|(column, _)| column).find(|column| column.name == *name);
        let summed = view.sum.iter().filter_map(held).try_for_each(arrangement::summed);
        let mut dated = view.filters.iter().filter(|filter| filter.last_days.is_some()).filter_map(|filter| held(&filter.column));
        match summed.and_then(|()| dated.try_for_each(arrangement::dated)) {
            Ok(()) => arranged.views.push(view.clone()),
            Err(why) => found(None, None, format!("The view {} is not read: {why}.", view.name)),
        }
    }
    arranged.actions.clone_from(&schema.actions);
    for action in &schema.row_actions {
        let mut derived = Vec::new();
        let made = action.set.iter().map(|setting| {
            let mut setting = setting.clone();
            if let Some(into) = &action.into {
                let there = calculation.table(into)?;
                let column = there.column_named(&setting.column).ok_or_else(|| format!("{into} has no column {}", setting.column))?;
                // What a formula comes to is held to its column as the row is added.
                let text = if setting.expression.is_some() { None } else { setting.text.as_deref() };
                arrangement::taken(&column, text.unwrap_or_default())?;
                // The cell as it is, but for a path, which would name another file from there, or none.
                let named = |name: &String| columns.iter().find(|(column, _)| column.name == *name && column.kind.file().is_some())?.1;
                let path = setting.from.as_ref().filter(|_| !is_beside(&table.csv, into)).and_then(|from| Some((from.clone(), named(from)?)));
                if let Some((from, place)) = path {
                    setting.from = None;
                    setting.text = Some(if from.chars().all(|letter| letter.is_alphanumeric() || letter == '_') { format!("={from}") } else { format!("=`{from}`") });
                    setting.derived = Some(arranged.derived.len() + derived.len());
                    derived.push(table.rows.iter().map(|row| named_from(&table.csv, into, row.get(place))).collect());
                }
            }
            if let Some(expression) = &setting.expression {
                let cells = calculation.work_out(&table.csv, expression).map_err(|why| format!("{}: {why}", setting.column))?;
                let is_path = calculation.kind_of(&table.csv, expression).is_ok_and(|kind| kind.file().is_some());
                let into = action.into.as_deref().filter(|_| is_path).unwrap_or(&table.csv);
                setting.derived = Some(arranged.derived.len() + derived.len());
                derived.push(cells.iter().map(|cell| named_from(&table.csv, into, &cell.shown())).collect());
            }
            Ok(setting)
        }).collect::<Result<Vec<_>, String>>();
        let edited = action.into.as_ref().map_or(Ok(()), |into| {
            let there = calculation.table(into)?;
            action.edit.iter().try_for_each(|name| match there.column_named(name) {
                Some(column) if column.formula.is_none() => Ok(()),
                _ => Err(format!("{into} has no column {name} to write")),
            })
        });
        match edited.and(made) {
            Ok(set) => {
                arranged.derived.extend(derived);
                arranged.row_actions.push(Action { set, ..action.clone() });
            },
            Err(why) => found(None, None, format!("The row action {} is not read: {why}.", action.name)),
        }
    }
    arranged
}

/// What the rows of the table at `to` are named by, or why that is not known.
fn keys_of(files: &Files, own: &Table, to: &str) -> Result<BTreeSet<String>, String> {
    let read;
    let table = if to == own.csv {
        own
    }
    else {
        read = files.named(to)?;
        &read
    };
    if table.key().is_none() {
        return Err(format!("the schema of {to} says no key, the field its rows are named by"));
    }
    let Some(place) = table.key_place() else {
        return Ok(BTreeSet::new());
    };
    Ok(table.rows.iter().map(|row| row.get(place).to_owned()).filter(|key| !key.is_empty()).collect())
}

/// What is wrong in the tables `notes` declare, for the health page: each note with its problems,
/// those without any left out.
pub fn problems(repo: &Repository, notes: &[String]) -> Result<Vec<(String, Vec<Problem>, usize)>> {
    let (index, _) = models::head_index(repo)?;
    let files = Files::new(repo, &index);
    let mut faulty = Vec::new();
    for note in notes {
        let (problems, count) = match Table::read(&files, note) {
            Ok(None) => continue,
            Ok(Some(table)) => {
                let view = view(&files, &Rc::new(table));
                (view.problems, view.problem_count)
            },
            Err(Refused(message)) => (vec![Problem { row: None, column: None, message }], 1),
        };
        if count > 0 {
            faulty.push((note.clone(), problems, count));
        }
    }
    Ok(faulty)
}

/// A value of a cell as a change gives it: text, or a number, a flag or a list as a model writes
/// one, each put as the file spells it.
#[derive(Debug, Clone, PartialEq, Eq, schemars::JsonSchema)]
#[schemars(transparent)]
pub struct Cell(#[schemars(with = "serde_json::Value")] pub String);

impl<'de> Deserialize<'de> for Cell {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        fn plain(value: &serde_json::Value) -> Option<String> {
            match value {
                serde_json::Value::Null => Some(String::new()),
                serde_json::Value::String(text) => Some(text.clone()),
                serde_json::Value::Number(number) => Some(number.to_string()),
                serde_json::Value::Bool(flag) => Some(flag.to_string()),
                _ => None,
            }
        }
        let value = serde_json::Value::deserialize(deserializer)?;
        // Joined with the rest, it would be read back as two values.
        if value.as_array().into_iter().flatten().any(|item| item.as_str().is_some_and(|text| text.contains(SEPARATOR))) {
            return Err(serde::de::Error::custom(format!("a value of a list holds a \"{SEPARATOR}\", which parts the values of a cell")));
        }
        let text = match &value {
            serde_json::Value::Array(items) => items
                .iter()
                .map(plain)
                .collect::<Option<Vec<_>>>()
                .map(|items| items.join(&SEPARATOR.to_string())),
            value => plain(value),
        };
        text.map(Cell).ok_or_else(|| serde::de::Error::custom("a cell holds a text, a number, true or false, or a list of texts"))
    }
}

pub type Values = BTreeMap<String, Cell>;

/// One change to a table. A row is named by its place in the version the change was made of.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Change {
    /// Add a row after the others. A column left out takes its default; one given empty is left so.
    Add { values: Values },
    /// Change the cells named, and no others.
    Update { row: usize, values: Values },
    Delete { row: usize },
    /// Make a note for a row, under the table's note, and name it in a `note` column.
    Note { row: usize, column: String },
}

/// What some changes to a table came to.
#[derive(Debug, Clone, PartialEq)]
pub struct Changed {
    /// The commit made, or nothing where the table already said all of it.
    pub commit: Option<Oid>,
    pub csv: String,
    pub version: String,
    /// The other tables written, where a key they name was renamed.
    pub others: Vec<String>,
    /// The notes made.
    pub notes: Vec<String>,
}

/// Where the rows of the version a change was made of are now. A row is the one that reads the
/// same; of several alike, the one in the same place among them, while as many are there. Changes
/// to other rows are so neither in the way nor undone, and one to the row itself is not undone
/// unseen.
struct Places {
    /// None where the file is at the version named, and every row is where it was.
    moved: Option<Moved>,
}

struct Moved {
    then: Vec<Reading>,
    then_at: HashMap<Reading, Vec<usize>>,
    now_at: HashMap<Reading, Vec<usize>>,
}

/// A row by the columns it has values in, whatever order the file has them in.
type Reading = Vec<(String, String)>;

fn reading(row: Row) -> Reading {
    let mut cells: Reading = row.held().map(|(name, value)| (name.to_owned(), value.to_owned())).collect();
    cells.sort();
    cells
}

impl Places {
    fn new(then: Option<&Rows>, now: &Rows) -> Self {
        let read = |rows: &Rows| -> Vec<Reading> { rows.iter().map(reading).collect() };
        let by_reading = |readings: &[Reading]| {
            let mut places: HashMap<Reading, Vec<usize>> = HashMap::new();
            for (place, reading) in readings.iter().enumerate() {
                places.entry(reading.clone()).or_default().push(place);
            }
            places
        };
        Places {
            moved: then.map(|then| {
                let then = read(then);
                Moved { then_at: by_reading(&then), now_at: by_reading(&read(now)), then }
            }),
        }
    }

    /// The row's place now: `None` where it was changed or deleted since.
    fn now(&self, row: usize) -> Option<usize> {
        let Some(moved) = &self.moved else {
            return Some(row);
        };
        let reading = moved.then.get(row)?;
        let then = &moved.then_at[reading];
        let now = moved.now_at.get(reading)?;
        (then.len() == now.len()).then(|| now[then.iter().position(|place| *place == row).unwrap_or(0)])
    }

    /// How many rows reading so were put there since: where the change being made would make as
    /// many, it was made already, and its answer lost.
    fn made_since(&self, reading: &Reading) -> usize {
        let count = |places: &HashMap<Reading, Vec<usize>>| places.get(reading).map_or(0, Vec::len);
        self.moved.as_ref().map_or(0, |moved| count(&moved.now_at).saturating_sub(count(&moved.then_at)))
    }

    /// How the row read in the version named.
    fn then(&self, row: usize) -> Option<&Reading> {
        self.moved.as_ref()?.then.get(row)
    }
}

/// Make `changes` to the table at `path` in one commit, or none of them, each to a row of the
/// version `version` names: the one way a table is changed, for the web app and the table tools
/// alike. `None` where there is no table.
///
/// Read from HEAD and written under the one lock the caller holds. A change made again after its
/// answer was lost finds itself made, and writes nothing.
pub(crate) fn commit(
    repo: &Repository,
    path: &str,
    version: &str,
    changes: &[Change],
    message: Option<&str>,
) -> Result<Option<Changed>> {
    let (mut index, head_commit) = models::head_index(repo)?;
    let files = Files::new(repo, &index);
    let Some(table) = Table::read(&files, path)? else {
        return Ok(None);
    };
    if let Some(schema) = table.schema.as_ref().filter(|schema| schema.unread) {
        return Err(Refused(format!("{} Mend it first.", schema.problems.join(" "))).into());
    }
    let own = table.csv.clone();
    let held = files.version(table.rows.files().map(|(number, path, _)| (number, path)));
    let current = if held == "absent" { version == held } else { models::same_version(version, &held) };
    let then = if current {
        None
    }
    else if version == "absent" {
        Some(Rows::unmade(&own, table.rows.names()))
    }
    else {
        // Of a table of one file that file's version is its own, so a later one's would be taken for how
        // the table once was, and a row to add that reads as one of another file for one added since.
        if let Some(path) = files.alone(&table, version) {
            return Err(Refused(format!("{version} is the version of {path} alone, and not of the table {own}: read the table again.")).into());
        }
        let named = rows_at(repo, version, &own)
            // The version of the note, or of another table, is one too, but of other columns: rows
            // read there would all be new here, and one to add would be taken for one added since.
            .filter(|named| named.names().iter().all(|name| table.rows.column(name).is_some()));
        Some(named.ok_or_else(|| Refused(format!("{version} is no version of {own}: read the table again.")))?)
    };
    let places = Places::new(then.as_ref(), &table.rows);
    let mut work = Work { files: &files, tables: BTreeMap::from([(own.clone(), table)]), own: own.clone(), notes: Vec::new(), all: false };
    work.make(&places, changes)?;

    let Work { tables, notes, .. } = work;
    let mut others = Vec::new();
    for table in tables.values().filter(|table| table.rows.is_changed()) {
        for (path, made, text) in table.rows.written() {
            models::check_path(path.as_bytes())?;
            let blob = models::write_blob(repo, text.as_bytes())?;
            if !made {
                making(&index, path)?;
            }
            index.add(&models::blob_index_entry(path.as_bytes(), blob)).with_context(|| format!("failed to stage {path}"))?;
        }
        if table.csv != own {
            others.push(table.csv.clone());
        }
    }
    for (path, content) in &notes {
        making(&index, path)?;
        let content = crate::creation::held(path, content.as_bytes(), None)?;
        let blob = models::write_blob(repo, &content)?;
        index.add(&models::blob_index_entry(path.as_bytes(), blob)).with_context(|| format!("failed to stage {path}"))?;
    }
    if !tables.values().any(|table| table.rows.is_changed()) {
        return Ok(Some(Changed { commit: None, csv: own, version: held, others, notes: Vec::new() }));
    }
    let message = message.map_or_else(|| message_for(&own, changes), str::to_owned);
    let commit = models::commit_index(repo, &mut index, &head_commit, &message)?;
    Ok(Some(Changed {
        commit: Some(commit),
        version: Files::new(repo, &index).version(tables[&own].rows.files().map(|(number, path, _)| (number, path))),
        csv: own,
        others,
        notes: notes.into_iter().map(|(path, _)| path).collect(),
    }))
}

/// Whether a change may make the file at `path`, as every other write asks: staging it would take
/// away a file named as the directory it goes in, and one in the task tree is read as a task.
fn making(index: &Index, path: &str) -> Result<()> {
    if crate::task_moves::saving(path).is_err() {
        return Err(Refused(format!("{path} was not made: a file there is read as a task. Declare the table in a note outside {}.", crate::tasks::TASKS_DIR)).into());
    }
    match models::path_taken(index, path.as_bytes()) {
        Some(taken) => Err(models::conflict(path.as_bytes(), &taken).into()),
        None => Ok(()),
    }
}

/// The versions an action is taken over: of the table that declares it, whose row it may be of, and
/// of the one it adds the row to, where that is another.
#[derive(Debug, Clone, Copy)]
pub struct Versions<'a> {
    pub own: &'a str,
    pub into: Option<&'a str>,
}

/// Add the row an action begins, as the web app's reader who changes nothing but `values` of it
/// would: one of `actions`, or a row action of the row at `row` in the version named. `None` where
/// there is no table.
pub(crate) fn act(
    repo: &Repository,
    path: &str,
    versions: Versions,
    action: &str,
    row: Option<usize>,
    values: &Values,
    message: Option<&str>,
) -> Result<Option<Changed>> {
    let Some(table) = read(repo, path)? else {
        return Ok(None);
    };
    let actions = if row.is_some() { &table.row_actions } else { &table.actions };
    let Some(taken) = actions.iter().find(|known| known.name == action) else {
        let (kind, of) = if row.is_some() { ("row action", "a row") } else { ("action", "no row") };
        let known: Vec<_> = actions.iter().map(|action| action.name.as_str()).collect();
        let known = if known.is_empty() { "none".to_owned() } else { known.join(", ") };
        return Err(Refused(format!("{path} has no {kind} {action}. The ones taken with {of}: {known}.")).into());
    };
    if !models::same_version(versions.own, &table.version) {
        return Err(Refused(format!("The table is no longer at {}, so nothing was added. Read it again.", versions.own)).into());
    }
    let to = taken.into.as_ref().unwrap_or(&table.csv);
    // Another table's is for whoever asks to name, as for any row added there: this one stays at its
    // version, so a call made again after its answer was lost could not be told from a second row.
    let version = match versions.into {
        _ if *to == table.csv => &table.version,
        Some(version) => version,
        None => return Err(Refused(format!("{action} adds a row to {to}, so name that table's version too, as into_version. read_table gives it.")).into()),
    };
    let cells = row.map(|row| table.rows.get(row).ok_or_else(|| Refused(format!("There is no row {row}.")))).transpose()?;
    let mut begun = Values::new();
    for setting in &taken.set {
        let held = |name: &String| table.columns.iter().zip(cells?).find(|(column, _)| column.name == *name).map(|(_, cell)| cell.clone());
        let text = match (&setting.from, setting.derived, row) {
            (Some(from), ..) => held(from).unwrap_or_default(),
            (_, Some(derived), Some(row)) => table.derived[derived][row].clone(),
            _ => at_present(setting.text.as_deref().unwrap_or_default()),
        };
        begun.insert(setting.column.clone(), Cell(text));
    }
    begun.extend(values.clone());
    // A column it says nothing of takes its default, as in any row added.
    commit(repo, to, version, &[Change::Add { values: begun }], message)
}

fn message_for(csv: &str, changes: &[Change]) -> String {
    let rows = |count: usize| if count == 1 { "a row".to_owned() } else { format!("{count} rows") };
    let every = |is: fn(&Change) -> bool| changes.iter().all(is);
    let count = changes.len();
    if every(|change| matches!(change, Change::Add { .. })) {
        format!("Add {} to {csv}", rows(count))
    }
    else if every(|change| matches!(change, Change::Update { .. })) {
        format!("Change {} of {csv}", rows(count))
    }
    else if every(|change| matches!(change, Change::Delete { .. })) {
        format!("Delete {} from {csv}", rows(count))
    }
    else if every(|change| matches!(change, Change::Note { .. })) {
        format!("Add a note to {} of {csv}", rows(count))
    }
    else {
        format!("Change {csv}")
    }
}

fn taken(csv: &str, key: &str) -> Refused {
    Refused(format!("\"{key}\" is in {csv} already, and a key names one row."))
}

/// The tables some changes are being made to.
struct Work<'a> {
    files: &'a Files<'a>,
    tables: BTreeMap<String, Table>,
    /// The CSV file of the table the changes name.
    own: String,
    /// The notes to make, each with its text.
    notes: Vec<(String, String)>,
    /// Whether every table there is has been read, to know which name a row of this one.
    all: bool,
}

const CHANGED_SINCE: &str = "The row was changed or deleted since the table was read, so nothing was done. Read it again, and make the change to what it holds now.";

impl Work<'_> {
    fn table(&mut self) -> &mut Table {
        self.tables.get_mut(&self.own).expect("the table changed is always held")
    }

    fn make(&mut self, places: &Places, changes: &[Change]) -> Result<(), Refused> {
        // Every row is found before any is changed, since each is named by where it was.
        let mut deleted = BTreeSet::new();
        let count = self.table().rows.len();
        let find = |row: usize| -> Result<Option<usize>, Refused> {
            match places.now(row) {
                Some(place) if place < count => Ok(Some(place)),
                Some(_) => Err(Refused(format!("There is no row {row}."))),
                None if places.then(row).is_none() => Err(Refused(format!("There is no row {row}."))),
                None => Ok(None),
            }
        };
        let mut added = Vec::new();
        for change in changes {
            if let Change::Add { values } = change {
                let values = self.completed(values)?;
                let mut reading: Reading = values.iter().filter(|(_, value)| !value.is_empty()).cloned().collect();
                reading.sort();
                added.push((values, reading));
            }
        }
        // Rows sent together are added together, so of a change made again all are there since.
        // Where only some are, another change added those, and these are more rows like them.
        let mut alike: BTreeMap<&Reading, usize> = BTreeMap::new();
        for (_, reading) in &added {
            *alike.entry(reading).or_default() += 1;
        }
        let again = alike.iter().all(|(reading, count)| places.made_since(reading) >= *count);
        let mut added = added.into_iter();
        for change in changes {
            match change {
                Change::Add { .. } => {
                    let (values, reading) = added.next().expect("each row to add was read above");
                    if again {
                        continue;
                    }
                    if reading.is_empty() {
                        return Err(Refused("The row holds nothing, so it was not added.".to_owned()));
                    }
                    let files = self.files;
                    let row = self.table().add_row(files);
                    self.write(row, &values)?;
                },
                Change::Update { row, values } => {
                    let values = self.given(values)?;
                    match find(*row)? {
                        Some(place) => self.write(place, &values)?,
                        None => {
                            let mut made: BTreeMap<String, String> = places.then(*row).cloned().unwrap_or_default().into_iter().collect();
                            made.extend(values);
                            if places.made_since(&made.into_iter().filter(|(_, value)| !value.is_empty()).collect()) == 0 {
                                return Err(Refused(CHANGED_SINCE.to_owned()));
                            }
                        },
                    }
                },
                Change::Delete { row } => {
                    deleted.insert(find(*row)?.ok_or_else(|| Refused(CHANGED_SINCE.to_owned()))?);
                },
                Change::Note { row, column } => {
                    let place = find(*row)?.ok_or_else(|| Refused(CHANGED_SINCE.to_owned()))?;
                    self.note(place, column)?;
                },
            }
        }
        self.delete(&deleted)?;
        self.check_keys()
    }

    /// The values given, by the columns they are for, in the table's order, spelt as the file has
    /// them: white space around anything but a text is no part of it, nor is any around a key,
    /// which a relation then could not name.
    fn given(&mut self, values: &Values) -> Result<Vec<(String, String)>, Refused> {
        let columns = self.table().columns();
        let key = self.table().key().map(str::to_owned);
        if let Some(unknown) = values.keys().find(|name| !columns.iter().any(|(column, _)| column.name == **name)) {
            return Err(Refused(format!(
                "{} has no column {unknown}. It has {}.",
                self.own,
                columns.iter().map(|(column, _)| column.name.as_str()).collect::<Vec<_>>().join(", "),
            )));
        }
        if let Some((column, _)) = columns.iter().find(|(column, _)| column.formula.is_some() && values.contains_key(&column.name)) {
            return Err(Refused(format!("{} is worked out by its formula, so nothing is written there.", column.name)));
        }
        Ok(columns
            .into_iter()
            .filter_map(|(column, _)| {
                let Cell(text) = values.get(&column.name)?;
                let kept = column.kind == Kind::Text && key.as_deref() != Some(&column.name);
                let text = if kept { text.as_str() } else { text.trim() };
                Some((column.name, text.to_owned()))
            })
            .collect())
    }

    /// The values of a new row: those given, and the defaults of the columns left out.
    fn completed(&mut self, values: &Values) -> Result<Vec<(String, String)>, Refused> {
        let mut completed = self.given(values)?;
        let key = self.table().key().map(str::to_owned);
        for (column, _) in self.table().columns() {
            if !values.contains_key(&column.name) {
                if let Some(default) = column.default_now() {
                    completed.push((column.name.clone(), default));
                }
            }
            let empty = !completed.iter().any(|(name, value)| *name == column.name && !value.is_empty());
            if empty && (column.required || key.as_deref() == Some(&column.name)) {
                return Err(Refused(format!("{} is required.", column.name)));
            }
        }
        Ok(completed)
    }

    fn write(&mut self, row: usize, values: &[(String, String)]) -> Result<(), Refused> {
        let columns = self.table().columns();
        for (name, value) in values {
            let Some((column, place)) = columns.iter().find(|(column, _)| column.name == *name) else {
                continue;
            };
            // Asked again, since a column written for the first time gets its place then.
            let place = place.or_else(|| self.table().rows.column(name));
            let held = place.map_or(String::new(), |place| self.table().rows.get(row).get(place).to_owned());
            if held == *value {
                continue;
            }
            self.check(column, value)?;
            let own = self.own.clone();
            if !held.is_empty() && self.table().key() == Some(name) && self.table().holds_key(&held) == 1 {
                // Another row of this change may be about to leave the key, but which of the two
                // each row naming it means would be lost by then.
                if self.table().holds_key(value) > 0 && (self.names(&own, &held) || self.names(&own, value)) {
                    return Err(taken(&own, value));
                }
                self.rename(&own, &held, value);
            }
            let table = self.table();
            let place = place.unwrap_or_else(|| table.rows.add_column(name));
            table.rows.set(row, place, value);
        }
        Ok(())
    }

    fn check(&mut self, column: &Column, value: &str) -> Result<(), Refused> {
        let name = &column.name;
        if column.unread {
            return Err(Refused(format!("What the schema says of {name} is not read, so nothing is written there. Mend the schema first.")));
        }
        if value.is_empty() {
            let needed = column.required || self.table().key() == Some(name);
            return if needed { Err(Refused(format!("{name} is required."))) } else { Ok(()) };
        }
        if let Some(fault) = column.fault(value) {
            return Err(Refused(format!("{name}: {fault}.")));
        }
        match (column.kind, &column.to) {
            (Kind::Relation, Some(to)) => {
                let known = keys_of(self.files, self.table(), to).map_err(|why| Refused(format!("{name}: {why}.")))?;
                if !known.contains(value) {
                    return Err(Refused(format!("{name}: \"{value}\" is no row of {to}. Add it there first.")));
                }
            },
            _ => {
                let there = || resolve(&self.own, value).is_some_and(|path| self.files.blobs.contains_key(&path));
                if let Some(file) = column.kind.file().filter(|_| !there()) {
                    return Err(Refused(format!("{name}: there is no {file} at {value}.")));
                }
            },
        }
        Ok(())
    }

    /// Read every other table, to find the ones that name a row of one. One that does not read
    /// cannot be asked, nor written, so it is left to its own problems.
    fn read_all(&mut self) {
        if std::mem::replace(&mut self.all, true) {
            return;
        }
        for note in self.files.tables() {
            if let Ok(Some(table)) = Table::read(self.files, &note) {
                if table.schema.is_some() {
                    self.tables.entry(table.csv.clone()).or_insert(table);
                }
            }
        }
    }

    /// The columns that name a row of the table at `csv`: each by its table and its place there.
    fn naming(&mut self, csv: &str) -> Vec<(String, usize)> {
        self.read_all();
        self.tables
            .iter()
            .flat_map(|(path, table)| {
                table.columns()
                    .into_iter()
                    .filter(|(column, _)| column.kind == Kind::Relation && column.to.as_deref() == Some(csv))
                    .filter_map(|(_, place)| Some((path.clone(), place?)))
            })
            .collect()
    }

    /// Whether a row names the one of the table at `csv` whose key is `key`.
    fn names(&mut self, csv: &str, key: &str) -> bool {
        self.naming(csv).iter().any(|(path, place)| self.tables[path].rows.iter().any(|row| row.get(*place) == key))
    }

    /// Rename a key wherever another row names it. The column naming it may be the key of its own
    /// table, whose rows are then named by the new one too.
    fn rename(&mut self, csv: &str, from: &str, to: &str) {
        for (path, place) in self.naming(csv) {
            let table = self.tables.get_mut(&path).expect("a table naming another is held");
            let named: Vec<usize> = table.rows.iter().enumerate().filter(|(_, row)| row.get(place) == from).map(|(row, _)| row).collect();
            for row in &named {
                table.rows.set(*row, place, to);
            }
            if !named.is_empty() && table.key_place() == Some(place) {
                self.rename(&path, from, to);
            }
        }
    }

    /// Delete the rows at `rows`, unless one is still named by another: that row would be left
    /// naming nothing.
    fn delete(&mut self, rows: &BTreeSet<usize>) -> Result<(), Refused> {
        if rows.is_empty() {
            return Ok(());
        }
        let own = self.own.clone();
        let table = self.table();
        let place = table.key_place();
        let keys: BTreeSet<String> = rows.iter()
            .filter_map(|row| Some(table.rows.get(*row).get(place?).to_owned()))
            .filter(|key| !key.is_empty())
            .collect();
        for row in rows.iter().rev() {
            table.rows.remove(*row);
        }
        let gone: Vec<String> = keys.into_iter().filter(|key| self.table().holds_key(key) == 0).collect();
        if gone.is_empty() {
            return Ok(());
        }
        let naming = self.naming(&own);
        for key in gone {
            let mut named = BTreeMap::new();
            for (path, place) in &naming {
                let count = self.tables[path].rows.iter().filter(|row| row.get(*place) == key).count();
                if count > 0 {
                    *named.entry(path.clone()).or_insert(0) += count;
                }
            }
            if !named.is_empty() {
                let by: Vec<String> = named.iter()
                    .map(|(path, count)| format!("{count} {} of {path}", if *count == 1 { "row" } else { "rows" }))
                    .collect();
                return Err(Refused(format!("\"{key}\" is named by {}, so it was not deleted.", by.join(" and "))));
            }
        }
        Ok(())
    }

    /// Refuse a key two rows share, if this change is what made it so: a file that held two alike
    /// already can still be changed, and mended.
    fn check_keys(&mut self) -> Result<(), Refused> {
        let own = self.own.clone();
        let files = self.files;
        let table = self.table();
        let Some(place) = table.key_place().filter(|_| table.rows.is_changed()) else {
            return Ok(());
        };
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for row in table.rows.iter() {
            *counts.entry(row.get(place)).or_default() += 1;
        }
        counts.retain(|key, count| !key.is_empty() && *count > 1);
        if counts.is_empty() {
            return Ok(());
        }
        let before = Table::read(files, &own)?;
        let shared = counts.iter().find(|(key, count)| before.as_ref().is_none_or(|before| before.holds_key(key) < **count));
        match shared {
            Some((key, _)) => Err(taken(&own, key)),
            None => Ok(()),
        }
    }

    /// Make a note for the row, under the table's own, and name it in `column`.
    fn note(&mut self, row: usize, column: &str) -> Result<(), Refused> {
        let columns = self.table().columns();
        let Some((_, place)) = columns.iter().find(|(known, _)| known.name == column && known.kind == Kind::Note) else {
            return Err(Refused(format!("{} has no column {column} of the type note.", self.own)));
        };
        let table = self.table();
        let record = table.rows.get(row);
        if place.is_some_and(|place| !record.get(place).is_empty()) {
            return Err(Refused("The row has a note already.".to_owned()));
        }
        // Named by its key, or by the first text it holds: a row needs no name of its own.
        let named = table.key_place()
            .into_iter()
            .chain(columns.iter().filter(|(column, _)| matches!(column.kind, Kind::Text | Kind::Relation)).filter_map(|(_, place)| *place))
            .map(|place| record.get(place).trim())
            .find(|text| !text.is_empty())
            .map(|text| text.lines().next().unwrap_or_default().to_owned())
            .unwrap_or_else(|| "Note".to_owned());
        let stem = self.own.strip_suffix(".csv").unwrap_or(&self.own).to_owned();
        let name = file_name(&named);
        let path = (1..)
            .map(|count| if count == 1 { format!("{stem}/{name}.md") } else { format!("{stem}/{name} {count}.md") })
            .find(|path| !self.files.blobs.contains_key(path) && !self.notes.iter().any(|(made, _)| made == path))
            .expect("some name is free");
        let table = self.table();
        let place = place.or_else(|| table.rows.column(column)).unwrap_or_else(|| table.rows.add_column(column));
        table.rows.set(row, place, &format!("/{path}"));
        self.notes.push((path, format!("# {}\n", named.replace('#', "\\#"))));
        Ok(())
    }
}

/// `text` as a file can be named on any system, and short enough for one.
fn file_name(text: &str) -> String {
    let name: String = text
        .chars()
        .map(|letter| if letter.is_control() || "/\\:*?\"<>|".contains(letter) { '-' } else { letter })
        .take(60)
        .collect();
    let name = name.trim().trim_matches('.').trim();
    if name.is_empty() { "Note".to_owned() } else { name.to_owned() }
}

/// The CSV files that go with a note's rename: a table's rows are found by its note's name, so they
/// are moved together. Refused for a CSV file alone, which would leave its schema behind, and where
/// the note's new name would have it take other files for its rows.
pub(crate) fn carried(repo: &Repository, index: &Index, renames: &mut Vec<(String, String)>) -> Result<(), crate::note_moves::Refused> {
    use crate::note_moves::Refused;
    let Some((from, to)) = renames.first().cloned() else {
        return Ok(());
    };
    let files = Files::new(repo, index);
    let first = files.continued(&from);
    let Some((note, csv)) = paths_of(first.as_deref().unwrap_or(&from)).filter(|(note, _)| files.declares(note)) else {
        return Ok(());
    };
    if from != note {
        return Err(Refused(format!("{from} holds rows of the table {note} declares. Move or rename that note, and the rows go with it.")));
    }
    let numbers = csv.strip_suffix(".csv").map_or(Vec::new(), |stem| files.numbers(stem));
    let Some((_, new_csv)) = paths_of(&to).filter(|(new_note, _)| *new_note == to) else {
        return if numbers.is_empty() {
            Ok(())
        }
        else {
            Err(Refused(format!("{from} declares a table, so its name ends with .md: the rows in {csv} are found by it.")))
        };
    };
    let (Some(stem), Some(new_stem)) = (csv.strip_suffix(".csv"), new_csv.strip_suffix(".csv")) else {
        return Ok(());
    };
    // One of a number the table has too is in the way of that file, and refused as it is renamed.
    if let Some(number) = files.numbers(new_stem).into_iter().find(|number| !numbers.contains(number)) {
        let yet = if numbers.is_empty() { ", which has none yet" } else { "" };
        return Err(Refused(format!("{} is there already, and would be taken for the rows of the table {from} declares{yet}.", file_path(new_stem, number))));
    }
    // Nor is one of its files left beside a note that would have it for a table of its own, but for the
    // one being renamed, which is gone from there.
    let own = |number: &u32| *number > 1 && Some(format!("{new_stem}.{number}.md")).is_some_and(|note| note != from && files.declares(&note));
    if let Some(number) = numbers.iter().copied().find(own) {
        return Err(Refused(format!("{new_stem}.{number}.md declares a table of its own, and would take the rows of {} for it.", file_path(stem, number))));
    }
    renames.extend(numbers.into_iter().map(|number| (file_path(stem, number), file_path(new_stem, number))));
    Ok(())
}

/// Refuse to leave the note at `path` holding `content`, or gone for none, where the CSV file beside it
/// would come to be another table's: `item.2.md` given a `table:` block, or losing it, beside the
/// `item.2.csv` that the table of `item.md` goes on in without one. Its rows would leave the one table
/// or join the other, with nothing said of it.
pub(crate) fn keeping(repo: &Repository, index: &Index, path: &str, content: Option<&[u8]>) -> Result<(), crate::note_moves::Refused> {
    let Some((_, csv)) = paths_of(path).filter(|(note, csv)| note == path && models::find_index_entry(index, csv).is_some()) else {
        return Ok(());
    };
    let Some((stem, _)) = numbered(&csv) else {
        return Ok(());
    };
    let files = Files::new(repo, index);
    let declared = content.is_some_and(|content| schema_in(path, content).is_some());
    if !files.declares(&format!("{stem}.md")) || files.declares(path) == declared {
        return Ok(());
    }
    let first = file_path(stem, 1);
    Err(crate::note_moves::Refused(if declared {
        format!("{csv} holds rows of the table {first}, so {path} cannot declare a table of its own: they would be taken for its rows. Give the note another name.")
    }
    else {
        format!("{path} says that {csv} is a table of its own, and without that its rows would be taken for rows of {first}. Rename the note first, which takes the file along, or delete the file.")
    }))
}

/// Have the tables go on naming what `renames` moved, in `index`, which holds it moved already:
/// the file a relation names, and the note or the image a row does. What of a schema cannot be edited
/// in place is left, and says itself that it names no table.
pub(crate) fn follow(repo: &Repository, index: &mut Index, renames: &[(String, String)]) -> Result<()> {
    let files = Files::new(repo, index);
    // A table whose first file is not there, as before its first row, has none to be moved by, but it
    // names others and is named as any is. Every note is read for one only as a table moves, which few
    // renames do.
    let unmade: Vec<(String, String)> = renames.iter()
        .filter(|(_, to)| files.declares(to))
        .filter_map(|(from, to)| Some((paths_of(from)?.1, paths_of(to)?.1)))
        .filter(|(from, _)| !renames.iter().any(|(moved, _)| moved == from))
        .collect();
    let now: HashMap<&str, &str> = renames.iter().chain(&unmade).map(|(from, to)| (from.as_str(), to.as_str())).collect();
    let then: HashMap<&str, &str> = renames.iter().map(|(from, to)| (to.as_str(), from.as_str())).collect();
    let mut notes = files.tables();
    if now.keys().any(|from| from.ends_with(".csv")) {
        notes.extend(files.blobs.keys().filter(|path| files.declares_unmade(path)).cloned());
    }
    let mut written = Vec::new();
    for note in notes {
        let old = then.get(note.as_str()).copied().unwrap_or(&note);
        // How a link written from the note `old` is spelt from `new`, where it must change.
        let respelt_from = |old: &str, new: &str, link: &str| -> Option<String> {
            let named = resolve(old, link)?;
            let named = now.get(named.as_str()).map_or(named.clone(), |to| (*to).to_owned());
            (resolve(new, link).as_deref() != Some(&named)).then(|| spelled(new, &named, link))
        };
        let respelt = |link: &str| respelt_from(old, &note, link);
        let is_from = |note: &str, link: &str| resolve(note, link).is_some_and(|path| files.blobs.contains_key(&path));
        let there = |link: &str| is_from(&note, link);
        let (metadata, _) = files.note(&note);
        let Some(schema) = schema_of(&note, metadata.as_ref()) else {
            continue;
        };
        let fields = metadata.as_ref().and_then(|metadata| metadata.get("table")?.get("fields")?.as_mapping());
        let mut edits: Vec<(Vec<&str>, String, String)> = fields
            .into_iter()
            .flatten()
            .filter_map(|(name, field)| {
                let to = field.get("to")?.as_str()?;
                Some((vec!["fields", name.as_str()?, "to"], to.to_owned(), respelt(to)?))
            })
            .collect();
        let entries = |key: &str| metadata.as_ref().and_then(|metadata| metadata.get("table")?.get(key)?.as_mapping()).into_iter().flatten();
        // What a new row begins with, and what a view asks for, of a column that names files. One that
        // names no file is no path to keep, and a name the column does not take would leave it unread.
        let followed = |schema: &Schema, old: &str, new: &str, column: &str, path: &str| -> Option<String> {
            let column = schema.columns.iter().find(|known| known.name == column && known.kind.file().is_some())?;
            respelt_from(old, new, path).filter(|now| is_from(new, now) && column.fault(now).is_none())
        };
        edits.extend(entries("fields").filter_map(|(name, field)| {
            let (name, path) = (name.as_str()?, field.get("default")?.as_str()?);
            Some((vec!["fields", name, "default"], path.to_owned(), followed(&schema, old, &note, name, path)?))
        }));
        for (key, values) in [("actions", "set"), ("row_actions", "set"), ("views", "where")] {
            for (name, of) in entries(key).filter_map(|(name, of)| Some((name.as_str()?, of))) {
                // An action into another table sets the columns of that one, by paths from there.
                let other = of.get("into").and_then(Value::as_str).filter(|_| key == "row_actions").and_then(|into| {
                    let before = resolve(old, into)?;
                    let after = now.get(before.as_str()).map_or(before.clone(), |to| (*to).to_owned());
                    let after = note_of(&after);
                    Some((schema_of(&after, files.note(&after).0.as_ref())?, note_of(&before), after))
                });
                let (schema, old, new) = match &other {
                    Some((schema, old, new)) => (schema, old.as_str(), new.as_str()),
                    None if of.get("into").is_some_and(|into| !into.is_null()) => continue,
                    None => (&schema, old, note.as_str()),
                };
                for (column, value) in of.get(values).and_then(Value::as_mapping).into_iter().flatten().filter_map(|(column, value)| Some((column.as_str()?, value))) {
                    // A view may ask for any of several.
                    let paths = value.as_sequence().map_or(std::slice::from_ref(value), Vec::as_slice).iter().filter_map(Value::as_str);
                    edits.extend(paths.filter_map(|path| Some((vec![key, name, values, column], path.to_owned(), followed(schema, old, new, column, path)?))));
                }
            }
        }
        let mut formulas: Vec<(Vec<&str>, &str)> = Vec::new();
        for (name, field) in entries("fields").filter_map(|(name, field)| Some((name.as_str()?, field))) {
            formulas.extend(field.as_str().map(|formula| (vec!["fields", name], formula)));
            formulas.extend(field.get("formula").and_then(Value::as_str).map(|formula| (vec!["fields", name, "formula"], formula)));
        }
        for (name, action) in entries("row_actions").filter_map(|(name, action)| Some((name.as_str()?, action))) {
            if let Some((into, now)) = action.get("into").and_then(Value::as_str).and_then(|into| Some((into, respelt(into)?))) {
                edits.push((vec!["row_actions", name, "into"], into.to_owned(), now));
            }
            let set = action.get("set").and_then(Value::as_mapping).into_iter().flatten();
            formulas.extend(set.filter_map(|(column, value)| Some((vec!["row_actions", name, "set", column.as_str()?], value.as_str()?))));
        }
        for (place, formula) in formulas {
            let Ok(expression) = Expression::parse(formula) else {
                continue;
            };
            // A link is quoted in a formula, by either mark, so only whole ones are found. It keeps its
            // mark, unless the new name holds that one: a formula escapes neither.
            let now = expression.links().into_iter().fold(formula.to_owned(), |formula, link| match respelt(link) {
                Some(now) => [['"', '\''], ['\'', '"']].iter().fold(formula, |formula, marks| match marks.iter().find(|mark| !now.contains(**mark)) {
                    Some(mark) => formula.replace(&format!("{0}{link}{0}", marks[0]), &format!("{mark}{now}{mark}")),
                    None => formula,
                }),
                None => formula,
            });
            if now != formula {
                edits.push((place, formula.to_owned(), now));
            }
        }
        if !edits.is_empty() {
            if let Some(Ok(text)) = files.text(&note) {
                // Each by itself: a formula over several lines is found nowhere, and keeps no relation back.
                let edited = edits.iter().fold(text, |text, (place, from, to)| respelt_in(&text, place, from, to).unwrap_or_else(|| {
                    tracing::warn!("The table of {} was left naming where another was, at {}", note, place.join("."));
                    text
                }));
                written.push((note.clone(), edited));
            }
        }
        if schema.columns.iter().any(|column| column.kind.file().is_some()) {
            if let Ok(Some(mut table)) = Table::read(&files, &note) {
                for (column, place) in table.columns() {
                    let (Some(_), Some(place)) = (column.kind.file(), place) else {
                        continue;
                    };
                    for row in 0..table.rows.len() {
                        // A cell that names no file is no path to keep, and stays as it was written.
                        if let Some(link) = respelt(table.rows.get(row).get(place)).filter(|link| there(link)) {
                            table.rows.set(row, place, &link);
                        }
                    }
                }
                written.extend(table.rows.written().map(|(path, _, text)| (path.to_owned(), text)));
            }
        }
    }
    for (path, text) in written {
        let blob = models::write_blob(repo, text.as_bytes())?;
        index.add(&models::blob_index_entry(path.as_bytes(), blob)).with_context(|| format!("failed to stage {path}"))?;
    }
    Ok(())
}

/// The note `text` with the value `from` at `place` under `table` being `to`, and every other byte
/// as it was. `mcp::frontmatter` edits no key of a mapping in braces, which is how a field is mostly
/// written, so the value is looked for as it is spelt after its key, and the edit kept only if the
/// note then reads as meant. `None` where none does.
fn respelt_in(text: &str, place: &[&str], from: &str, to: &str) -> Option<String> {
    let block = crate::mcp::frontmatter::Note::parse(text).block;
    let mut meant: Value = serde_yaml::from_str(&block).ok()?;
    let mut value = meant.get_mut("table")?;
    for step in place {
        // The listing has every name as text, where the note may have a number.
        value = value.as_mapping_mut()?.iter_mut().find(|(name, _)| scalar(name).as_deref() == Some(*step))?.1;
    }
    let is_listed = value.is_sequence();
    match value.as_sequence_mut() {
        Some(items) => *items.iter_mut().find(|item| item.as_str() == Some(from))? = to.into(),
        None => *value = to.into(),
    }
    // As each style of quotes spells it, and as plain text.
    let single = |text: &str| format!("'{}'", text.replace('\'', "''"));
    let double = |text: &str| serde_json::to_string(text).ok();
    let old = [double(from)?, single(from), from.to_owned()].map(|old| regex::escape(&old)).join("|");
    let before = if is_listed { r"[\[,\s]".to_owned() } else { format!(r#"{}['"]?[ \t]*:[ \t]*"#, regex::escape(place.last()?)) };
    let spelt = regex::Regex::new(&format!("(?m){before}({old})")).ok()?;
    let plain = to.chars().all(|letter| letter.is_alphanumeric() || "/._-".contains(letter));
    let start = text.find(&block)?;
    let renamed = spelt.captures_iter(&block).find_map(|found| {
        let at = found.get(1)?;
        // Quoted as it was, but for a plain name that needs quotes now, or needs none. A formula
        // plain before stays so: only a name in it changed.
        let new = match at.as_str().chars().next() {
            _ if plain => to.to_owned(),
            Some('\'') => single(to),
            Some('=') => to.to_owned(),
            _ => double(to)?,
        };
        [Some(new), double(to)].into_iter().flatten().find_map(|new| {
            let edited = format!("{}{new}{}", &block[..at.start()], &block[at.end()..]);
            (serde_yaml::from_str::<Value>(&edited).ok()? == meant)
                .then(|| format!("{}{edited}{}", &text[..start], &text[start + block.len()..]))
        })
    });
    renamed
}

/// A note declaring the table a CSV file without one holds, each column's type worked out from its
/// values: a start to be read over, since a file says nothing of what its columns mean.
fn suggestion(table: &Table) -> String {
    // A text of several lines would be written as a block, which is no key and no item of a list.
    let quoted = |text: &str| {
        let plain = serde_yaml::to_string(text).ok().filter(|_| !text.contains(char::is_control));
        plain.map_or_else(|| serde_json::to_string(text).unwrap_or_default(), |text| text.trim_end_matches('\n').to_owned())
    };
    let mut note = "---\ntable:\n    fields:\n".to_owned();
    // A column without a name, as pandas writes the index of its rows, is one no field can declare.
    for (place, name) in table.rows.names().iter().enumerate().filter(|(_, name)| !name.is_empty()) {
        let values: Vec<&str> = table.rows.iter().map(|row| row.get(place)).filter(|value| !value.is_empty()).collect();
        let fits = |kind: Kind| {
            let column = Column { kind, ..Column::text(name, true) };
            !values.is_empty() && values.iter().all(|value| column.fault(value).is_none())
        };
        let distinct: BTreeSet<&str> = values.iter().copied().collect();
        let kind = [Kind::Checkbox, Kind::Integer, Kind::Number, Kind::Date, Kind::Datetime, Kind::Url].into_iter().find(|kind| fits(*kind));
        let few = distinct.len() <= 12 && values.len() >= 5 * distinct.len() && distinct.iter().all(|value| value.trim() == *value && !value.contains(char::is_control) && value.chars().count() <= 20);
        let declared = match kind {
            Some(kind) => Kind::ALL.iter().find(|(_, known)| *known == kind).map_or("text", |(name, _)| name).to_owned(),
            None if few && !distinct.is_empty() => {
                // Flow style, where a comma or a bracket needs quotes a plain scalar does not, and
                // so does more beside them, such as a colon it begins with.
                let plain = |value: &str| value.chars().all(|letter| letter.is_alphanumeric() || " /._-".contains(letter));
                let options: Vec<String> = distinct.iter()
                    .map(|value| if plain(value) { quoted(value) } else { serde_json::to_string(value).unwrap_or_default() })
                    .collect();
                format!("[{}]", options.join(", "))
            },
            None => "text".to_owned(),
        };
        note.push_str(&format!("        {}: {declared}\n", quoted(name)));
    }
    let stem = table.csv.strip_suffix(".csv").unwrap_or(&table.csv);
    note.push_str(&format!("---\n\n# {}\n", stem.rsplit('/').next().unwrap_or(stem)));
    note
}

impl models::AppState {
    /// The table at `path` as `read` gives it.
    pub fn table(&self, path: &str) -> Result<Option<View>> {
        read(&self.repo.lock().unwrap(), path)
    }

    /// Change a table as `commit` does: the one change the web app and the table tools both make.
    pub async fn change_table(&self, path: &str, version: &str, changes: &[Change], message: Option<&str>) -> Result<Option<Changed>> {
        let changed = models::changed(&self.repo, |repo| commit(repo, path, version, changes, message))?;
        if changed.as_ref().is_some_and(|changed| changed.commit.is_some()) {
            self.nudge_cache().await;
        }
        Ok(changed)
    }

    /// Take an action of a table as `act` does.
    pub async fn act_on_table(&self, path: &str, versions: Versions<'_>, action: &str, row: Option<usize>, values: &Values, message: Option<&str>) -> Result<Option<Changed>> {
        let changed = models::changed(&self.repo, |repo| act(repo, path, versions, action, row, values, message))?;
        if changed.as_ref().is_some_and(|changed| changed.commit.is_some()) {
            self.nudge_cache().await;
        }
        Ok(changed)
    }

    /// The notes that declare a table, as the listing has them, whether or not a row was added yet.
    pub async fn table_notes(&self) -> Result<Vec<models::ListEntry>> {
        let (_, mut entries) = self.get_entries(None).await?;
        entries.retain(|entry| {
            entry.path.extension().is_some_and(|extension| extension == "md")
                && entry.metadata.as_ref().is_some_and(|metadata| metadata.get("table").is_some())
        });
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(entries)
    }
}

pub mod routes {
    use axum::{
        extract::{Path, Query, State},
        http::{header, HeaderMap, StatusCode},
        response::{IntoResponse, Response},
        Json,
    };
    use serde::Deserialize;
    use sha1::{Digest, Sha1};

    use crate::models::{self, AppState};

    /// A failure as it is answered: 409 with why for what is refused, which the reader can mend.
    fn failed(what: &str, error: anyhow::Error) -> Response {
        let refused = error.downcast_ref::<super::Refused>().is_some()
            || error.downcast_ref::<models::PathConflict>().is_some()
            || error.downcast_ref::<crate::creation::Refused>().is_some();
        if refused {
            tracing::info!("Refused to {}: {:#}", what, error);
            return (StatusCode::CONFLICT, error.to_string()).into_response();
        }
        tracing::error!("Failed to {}: {:?}", what, error);
        StatusCode::INTERNAL_SERVER_ERROR.into_response()
    }

    #[derive(Debug, Deserialize)]
    pub struct Reader {
        /// The tags of the rows the reader holds, parted by commas: blank, where it holds none.
        holds: Option<String>,
    }

    /// `GET /v2/tables/<path>`: the table of a note or a CSV file, with its rows and what is wrong
    /// in them. Its ETag is of the whole answer rather than of the file, since the tables it names
    /// rows of say what is wrong in it too: a browser that holds the answer is told so in a few
    /// bytes, and shows what it holds.
    ///
    /// Asked with `holds`, it is given by its files, without the rows of one the reader holds as they
    /// are now: a change writes one file of many, and the rest need not be sent again. A web app from
    /// before that asks without, and is given every row in one list, as it was.
    pub async fn get_table(
        Path(path): Path<String>,
        Query(reader): Query<Reader>,
        State(state): State<AppState>,
        headers: HeaderMap,
    ) -> Response {
        let table = match state.table(&path) {
            Ok(Some(table)) => table,
            Ok(None) => return StatusCode::NOT_FOUND.into_response(),
            Err(e) => return failed(&format!("read the table {path}"), e),
        };
        let answer = match &reader.holds {
            Some(holds) => table.partial(&holds.split(',').collect()).and_then(|partial| Ok((partial.version()?, serde_json::to_vec(&partial)?))),
            None => serde_json::to_vec(&table).map(|body| (format!("{:x}", Sha1::digest(&body)), body)),
        };
        let (version, body) = match answer {
            Ok(answer) => answer,
            Err(e) => return failed(&format!("read the table {path}"), e.into()),
        };
        let etag = format!("\"{version}\"");
        let named = [(header::ETAG, etag.clone()), (header::ACCESS_CONTROL_EXPOSE_HEADERS, "ETag".to_owned())];
        if crate::v2::holds_version(&headers, &etag) {
            return (StatusCode::NOT_MODIFIED, named).into_response();
        }
        (named, [(header::CONTENT_TYPE, "application/json")], body).into_response()
    }

    /// `GET /v2/tables`: what is wrong in the tables the notes declare, for the health page.
    pub async fn get_problems(State(state): State<AppState>) -> Response {
        let found = match state.table_notes().await {
            Ok(notes) => {
                let notes: Vec<String> = notes.iter().map(|note| note.path.to_string_lossy().into_owned()).collect();
                super::problems(&state.repo.lock().unwrap(), &notes)
            },
            Err(e) => Err(e),
        };
        match found {
            Ok(found) => Json(serde_json::json!({
                "tables": found
                    .into_iter()
                    .map(|(note, problems, count)| serde_json::json!({ "note": note, "problems": problems, "problem_count": count }))
                    .collect::<Vec<_>>(),
            })).into_response(),
            Err(e) => failed("check the tables", e),
        }
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct TableChanges {
        pub path: String,
        /// The version of the CSV file the changes were made of, `absent` for one not made yet.
        pub version: String,
        pub changes: Vec<super::Change>,
    }

    /// `POST /v2/table-changes`: change a table, all of the changes in one commit or none.
    pub async fn post_changes(State(state): State<AppState>, Json(body): Json<TableChanges>) -> Response {
        match state.change_table(&body.path, &body.version, &body.changes, None).await {
            Ok(Some(changed)) => Json(serde_json::json!({
                "commit": changed.commit.map(|commit| commit.to_string()),
                "version": changed.version,
                "others": changed.others,
                "notes": changed.notes,
            })).into_response(),
            Ok(None) => StatusCode::NOT_FOUND.into_response(),
            Err(e) => failed(&format!("change the table {}", body.path), e),
        }
    }
}

#[cfg(test)]
mod tests;
