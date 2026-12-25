//! Tables: records kept in a CSV file, one a line, whose columns a note of the same name says the
//! types of. `item.csv` holds the rows and the `table:` block of `item.md` the schema, so the rows
//! open in a spreadsheet and what they mean is read beside them. The web app and the table tools
//! both read a table through `read` and change one through `commit`, so what a cell may hold, and
//! what a change does to the tables that name its rows, is decided here alone.
//!
//! A row has no ID of its own: a change names the version of the file it was made of and the row's
//! place there, and is made of the row that reads the same now (`Places`). Only the cells a change
//! names are rewritten (`csv`).
//!
//! A row of another table is named by what its `key` column says, so a file read without mory still
//! says which item was bought. A key renamed is renamed wherever it is named, in the same commit.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::{Context, Result};
use git2::{Index, Oid, Repository};
use serde::{Deserialize, Serialize};
use serde_yaml::Value;

use crate::csv::{Csv, Record};
use crate::models;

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
}

impl Kind {
    const ALL: [(&'static str, Kind); 11] = [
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
    ];

    fn named(name: &str) -> Option<Kind> {
        Self::ALL.iter().find(|(known, _)| *known == name).map(|(_, kind)| *kind)
    }
}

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
    /// Whether the schema has the column: one only the file has is shown as text.
    pub declared: bool,
    /// Whether what the schema says of the column is read. Nothing is written to one it is not.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
}

impl Column {
    fn text(name: &str, declared: bool) -> Self {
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
            declared,
            unread: false,
        }
    }

    /// Why `text` is no value of the column, by its form alone: whether a row or a note it names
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
        }
    }

    /// What the column's default comes to now.
    fn default_now(&self) -> Option<String> {
        let now = || chrono::Utc::now().with_timezone(&crate::urgency::local_zone());
        Some(match self.default.as_deref()? {
            "=today" => now().format("%Y-%m-%d").to_string(),
            "=now" => now().format("%Y-%m-%d %H:%M:%S%:z").to_string(),
            literal => literal.to_owned(),
        })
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
                Column { unread: true, ..Column::text(&name, true) }
            },
        };
        schema.columns.push(column);
    }
    for unknown in table.as_mapping().into_iter().flatten().filter_map(|(key, _)| scalar(key)).filter(|key| key != "key" && key != "fields") {
        schema.problems.push(format!("table has no key {unknown}: it takes fields and key."));
    }
    match table.get("key") {
        None | Some(Value::Null) => {},
        Some(key) => match scalar(key).filter(|key| schema.columns.iter().any(|column| column.name == *key)) {
            Some(key) => schema.key = Some(key),
            None => schema.problems.push("The key names no field of the table.".to_owned()),
        },
    }
    Some(schema)
}

fn field(note: &str, name: &str, declared: &Value) -> Result<Column, String> {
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

/// The note and the CSV file of the table either names. `None` for a path that is neither.
pub fn paths_of(path: &str) -> Option<(String, String)> {
    let stem = path.strip_suffix(".csv").or_else(|| path.strip_suffix(".md"))?;
    (!stem.is_empty() && !stem.ends_with('/')).then(|| (format!("{stem}.md"), format!("{stem}.csv")))
}

/// The files a commit holds, by path, read as they are asked for.
struct Files<'a> {
    repo: &'a Repository,
    blobs: HashMap<String, Oid>,
}

impl<'a> Files<'a> {
    fn new(repo: &'a Repository, index: &Index) -> Self {
        let blobs = index.iter().filter_map(|entry| Some((String::from_utf8(entry.path).ok()?, entry.id))).collect();
        Files { repo, blobs }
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
        let schema = schema_of(path, metadata.as_ref()).or_else(|| {
            let why = metadata.as_ref()?.as_mapping().filter(|keys| keys.len() == 1)?.get("error")?.as_str()?;
            let declared = self.text(path)?.ok()?.lines().any(|line| line.starts_with("table:"));
            let problem = format!("The frontmatter of {path} does not read, so nothing is known of its columns: {why}.");
            declared.then(|| Schema { problems: vec![problem], unread: true, ..Schema::default() })
        });
        (schema, title)
    }

    /// Every note that declares a table whose CSV file is there.
    fn tables(&self) -> Vec<String> {
        let mut notes: Vec<String> = self.blobs
            .keys()
            .filter_map(|path| Some((path, path.strip_suffix(".md")?)))
            .filter(|(_, stem)| self.blobs.contains_key(&format!("{stem}.csv")))
            .map(|(path, _)| path.clone())
            .collect();
        notes.sort();
        notes
    }

    /// Whether the note at `path` declares a table, whose CSV file its first row has yet to make.
    fn declares_unmade(&self, path: &str) -> bool {
        let Some((note, csv)) = paths_of(path).filter(|(note, _)| note == path) else {
            return false;
        };
        // Most frontmatter never says the word, and such a note needs no parsing.
        let says = || self.text(path).and_then(Result::ok).is_some_and(|text| crate::mcp::frontmatter::Note::parse(&text).block.contains("table"));
        !self.blobs.contains_key(&csv)
            && says()
            && self.note(&note).0.is_some_and(|metadata| metadata.get("table").is_some())
    }
}

/// A table as it stands while changes are made to it.
struct Table {
    csv: String,
    schema: Option<Schema>,
    title: Option<String>,
    data: Csv,
    /// Whether the CSV file is there. One a note declares may not be yet: the first row makes it.
    made: bool,
    changed: bool,
}

impl Table {
    /// The table at `path`, its note's or its CSV file's. `None` where there is neither a CSV file
    /// nor a note declaring one.
    fn read(files: &Files, path: &str) -> Result<Option<Table>, Refused> {
        let Some((note, csv)) = paths_of(path) else {
            return Ok(None);
        };
        let (schema, title) = files.schema(&note);
        let data = match files.text(&csv) {
            Some(text) => text
                .and_then(|text| Csv::parse(&text))
                .and_then(|data| match twice(data.header.values()) {
                    Some(name) => Err(format!("two columns are named \"{name}\"")),
                    None => Ok(data),
                })
                .map_err(|why| Refused(format!("{csv} cannot be read as a table: {why}.")))?,
            None => match &schema {
                Some(schema) => Csv::new(&schema.columns.iter().map(|column| column.name.clone()).collect::<Vec<_>>()),
                None => return Ok(None),
            },
        };
        let made = files.blobs.contains_key(&csv);
        Ok(Some(Table { csv, schema, title, data, made, changed: false }))
    }

    /// The columns, those the schema declares first and in its order, each with its place in the
    /// file, where it has one.
    fn columns(&self) -> Vec<(Column, Option<usize>)> {
        let declared = self.schema.as_ref().map_or(&[][..], |schema| &schema.columns);
        let mut columns: Vec<_> = declared.iter().map(|column| (column.clone(), self.data.column(&column.name))).collect();
        for (place, name) in self.data.header.values().iter().enumerate() {
            if !declared.iter().any(|column| column.name == *name) {
                columns.push((Column::text(name, false), Some(place)));
            }
        }
        columns
    }

    fn key(&self) -> Option<&str> {
        self.schema.as_ref()?.key.as_deref()
    }

    fn key_place(&self) -> Option<usize> {
        self.data.column(self.key()?)
    }

    fn holds_key(&self, key: &str) -> usize {
        self.key_place().map_or(0, |place| self.data.records.iter().filter(|record| record.get(place) == key).count())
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
    /// The version of the CSV file, which a change names: `absent` until a row makes the file.
    pub version: String,
    pub key: Option<String>,
    pub columns: Vec<Column>,
    /// The rows in the file's order, each its cells in the order of `columns`.
    pub rows: Vec<Vec<String>>,
    /// What some cell or the schema holds that is not read, at most `PROBLEMS_SHOWN` of them.
    pub problems: Vec<Problem>,
    pub problem_count: usize,
    /// For a CSV file no note declares, a schema worked out from what it holds, as a note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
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
    Ok(Some(view(&files, &table)))
}

fn view(files: &Files, table: &Table) -> View {
    let columns = table.columns();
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
    let width = table.data.header.values().len();
    for (row, record) in table.data.records.iter().enumerate() {
        if record.values().len() > width {
            found(Some(row), None, format!("The row has {} cells for {width} columns.", record.values().len()));
        }
    }
    for (column, place) in &columns {
        let name = Some(column.name.as_str());
        if table.schema.as_ref().is_some_and(|schema| !schema.unread) && !column.declared {
            found(None, name, format!("The schema has no field {}, so it is read as text.", column.name));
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
            if (column.required || is_key) && !table.data.records.is_empty() {
                found(None, name, format!("No row has a {}, as the file has no column of that name.", column.name));
            }
            continue;
        };
        let mut seen = BTreeSet::new();
        for (row, record) in table.data.records.iter().enumerate() {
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
            else if column.kind == Kind::Note && !resolve(&note, text).is_some_and(|path| files.blobs.contains_key(&path)) {
                found(Some(row), name, format!("There is no note at {text}."));
            }
        }
    }
    let rows = table.data.records
        .iter()
        .map(|record| columns.iter().map(|(_, place)| place.map_or(String::new(), |place| record.get(place).to_owned())).collect())
        .collect();
    View {
        note: table.schema.is_some().then_some(note),
        csv: table.csv.clone(),
        title: table.title.clone(),
        version: files.blobs.get(&table.csv).map_or("absent".to_owned(), Oid::to_string),
        key: table.key().map(str::to_owned),
        suggestion: table.schema.is_none().then(|| suggestion(table)),
        columns: columns.into_iter().map(|(column, _)| column).collect(),
        rows,
        problems,
        problem_count: count,
    }
}

/// What the rows of the table at `to` are named by, or why that is not known.
fn keys_of(files: &Files, own: &Table, to: &str) -> Result<BTreeSet<String>, String> {
    let read;
    let table = if to == own.csv {
        own
    }
    else {
        read = Table::read(files, to).map_err(|refused| refused.0.trim_end_matches('.').to_owned())?
            .ok_or_else(|| format!("there is no table at {to}"))?;
        &read
    };
    if table.key().is_none() {
        return Err(format!("the schema of {to} says no key, the field its rows are named by"));
    }
    let Some(place) = table.key_place() else {
        return Ok(BTreeSet::new());
    };
    Ok(table.data.records.iter().map(|record| record.get(place).to_owned()).filter(|key| !key.is_empty()).collect())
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
                let view = view(&files, &table);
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

fn reading(header: &Record, record: &Record) -> Reading {
    let mut cells: Reading = header.values()
        .iter()
        .zip(record.values())
        .filter(|(_, value)| !value.is_empty())
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    cells.sort();
    cells
}

impl Places {
    fn new(then: Option<&Csv>, now: &Csv) -> Self {
        let read = |csv: &Csv| -> Vec<Reading> { csv.records.iter().map(|record| reading(&csv.header, record)).collect() };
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
    let held = files.blobs.get(&own).map(|oid| format!("\"{oid}\""));
    let current = held.as_deref().is_some_and(|held| models::same_version(version, held)) || (held.is_none() && version == "absent");
    let then = if current {
        None
    }
    else if version == "absent" {
        Some(Csv::new(table.data.header.values()))
    }
    else {
        let named = models::content_named(repo, version)
            .and_then(|content| String::from_utf8(content).ok())
            .and_then(|text| Csv::parse(&text).ok())
            // The version of the note, or of another table, is one too, but of other columns: rows
            // read there would all be new here, and one to add would be taken for one added since.
            .filter(|named| named.header.values().iter().all(|name| table.data.column(name).is_some()));
        Some(named.ok_or_else(|| Refused(format!("{version} is no version of {own}: read the table again.")))?)
    };
    let places = Places::new(then.as_ref(), &table.data);
    let mut work = Work { files: &files, tables: BTreeMap::from([(own.clone(), table)]), own: own.clone(), notes: Vec::new(), all: false };
    work.make(&places, changes)?;

    let Work { tables, notes, .. } = work;
    let mut others = Vec::new();
    for (path, table) in tables.iter().filter(|(_, table)| table.changed) {
        models::check_path(path.as_bytes())?;
        let blob = repo.blob(table.data.render().as_bytes()).context("failed to write the blob")?;
        if !table.made {
            making(&index, path)?;
        }
        index.add(&models::blob_index_entry(path.as_bytes(), blob)).with_context(|| format!("failed to stage {path}"))?;
        if *path != own {
            others.push(path.clone());
        }
    }
    for (path, content) in &notes {
        making(&index, path)?;
        let content = crate::creation::held(path, content.as_bytes(), None)?;
        let blob = repo.blob(&content).context("failed to write the blob")?;
        index.add(&models::blob_index_entry(path.as_bytes(), blob)).with_context(|| format!("failed to stage {path}"))?;
    }
    let version = |oid: Option<Oid>| oid.map_or("absent".to_owned(), |oid| oid.to_string());
    if !tables.values().any(|table| table.changed) {
        let version = version(files.blobs.get(&own).copied());
        return Ok(Some(Changed { commit: None, csv: own, version, others, notes: Vec::new() }));
    }
    let message = message.map_or_else(|| message_for(&own, changes), str::to_owned);
    let commit = models::commit_index(repo, &mut index, &head_commit, &message)?;
    let written = models::find_index_entry(&index, &own).map(|entry| entry.id);
    Ok(Some(Changed {
        commit: Some(commit),
        version: version(written),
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
        let count = self.table().data.records.len();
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
                    let empty = vec![String::new(); self.table().data.header.values().len()];
                    self.table().data.push(&empty);
                    let row = self.table().data.records.len() - 1;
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
            let place = place.or_else(|| self.table().data.column(name));
            let held = place.map_or(String::new(), |place| self.table().data.records[row].get(place).to_owned());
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
            let place = place.unwrap_or_else(|| table.data.add_column(name));
            table.data.records[row].set(place, value);
            table.changed = true;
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
            (Kind::Note, _) => {
                let there = resolve(&self.own, value).is_some_and(|path| self.files.blobs.contains_key(&path));
                if !there {
                    return Err(Refused(format!("{name}: there is no note at {value}.")));
                }
            },
            _ => {},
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
        self.naming(csv).iter().any(|(path, place)| self.tables[path].data.records.iter().any(|record| record.get(*place) == key))
    }

    /// Rename a key wherever another row names it. The column naming it may be the key of its own
    /// table, whose rows are then named by the new one too.
    fn rename(&mut self, csv: &str, from: &str, to: &str) {
        for (path, place) in self.naming(csv) {
            let table = self.tables.get_mut(&path).expect("a table naming another is held");
            let mut named = false;
            for record in table.data.records.iter_mut().filter(|record| record.get(place) == from) {
                record.set(place, to);
                named = true;
            }
            table.changed |= named;
            if named && table.key_place() == Some(place) {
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
            .filter_map(|row| Some(table.data.records[*row].get(place?).to_owned()))
            .filter(|key| !key.is_empty())
            .collect();
        for row in rows.iter().rev() {
            table.data.remove(*row);
        }
        table.changed = true;
        let gone: Vec<String> = keys.into_iter().filter(|key| self.table().holds_key(key) == 0).collect();
        if gone.is_empty() {
            return Ok(());
        }
        let naming = self.naming(&own);
        for key in gone {
            let mut named = BTreeMap::new();
            for (path, place) in &naming {
                let count = self.tables[path].data.records.iter().filter(|record| record.get(*place) == key).count();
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
        let before = Table::read(self.files, &own)?;
        let table = self.table();
        let Some(place) = table.key_place().filter(|_| table.changed) else {
            return Ok(());
        };
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for record in &table.data.records {
            *counts.entry(record.get(place)).or_default() += 1;
        }
        let shared = counts.iter().find(|(key, count)| {
            !key.is_empty() && **count > 1 && before.as_ref().is_none_or(|before| before.holds_key(key) < **count)
        });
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
        let record = &table.data.records[row];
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
        let place = place.or_else(|| table.data.column(column)).unwrap_or_else(|| table.data.add_column(column));
        table.data.records[row].set(place, &format!("/{path}"));
        table.changed = true;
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

/// The CSV files that go with a note's rename: a table's rows are found by its note's name, so the
/// two are moved together. Refused for the CSV file alone, which would leave its schema behind.
pub(crate) fn carried(repo: &Repository, index: &Index, renames: &mut Vec<(String, String)>) -> Result<(), crate::note_moves::Refused> {
    use crate::note_moves::Refused;
    let Some((from, to)) = renames.first().cloned() else {
        return Ok(());
    };
    let Some((note, csv)) = paths_of(&from) else {
        return Ok(());
    };
    let files = Files::new(repo, index);
    if !files.blobs.contains_key(&csv) {
        // One without a row yet has nothing to carry, but would find a file of its new name there.
        return match paths_of(&to) {
            Some((new_note, there)) if new_note == to && files.blobs.contains_key(&there) && files.declares_unmade(&from) => {
                Err(Refused(format!("{there} is there already, and would be taken for the rows of the table {from} declares, which has none yet.")))
            },
            _ => Ok(()),
        };
    }
    if files.schema(&note).0.is_none() {
        return Ok(());
    }
    if from == csv {
        return Err(Refused(format!("{csv} holds the rows of the table {note} declares. Move or rename that note, and the rows go with it.")));
    }
    match paths_of(&to) {
        Some((new_note, new_csv)) if new_note == to => {
            renames.push((csv, new_csv));
            Ok(())
        },
        _ => Err(Refused(format!("{from} declares a table, so its name ends with .md: the rows in {csv} are found by it."))),
    }
}

/// Have the tables go on naming what `renames` moved, in `index`, which holds it moved already:
/// the file a relation names, and the note a row does. One whose schema cannot be edited in place
/// is left, and says itself that it names no table.
pub(crate) fn follow(repo: &Repository, index: &mut Index, renames: &[(String, String)]) -> Result<()> {
    let files = Files::new(repo, index);
    // A table without a row yet has no CSV file to be moved or found by, but it names others and is
    // named as any is. Every note is read for one only as a table moves, which few renames do.
    let unmade: Vec<(String, String)> = renames.iter()
        .filter(|(_, to)| files.declares_unmade(to))
        .filter_map(|(from, to)| Some((paths_of(from)?.1, paths_of(to)?.1)))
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
        // How a link written in the old place is spelt in the new one, where it must change.
        let respelt = |link: &str| -> Option<String> {
            let named = resolve(old, link)?;
            let named = now.get(named.as_str()).map_or(named.clone(), |to| (*to).to_owned());
            (resolve(&note, link).as_deref() != Some(&named)).then(|| spelled(&note, &named, link))
        };
        let (metadata, _) = files.note(&note);
        let Some(schema) = schema_of(&note, metadata.as_ref()) else {
            continue;
        };
        let fields = metadata.as_ref().and_then(|metadata| metadata.get("table")?.get("fields")?.as_mapping());
        let edits: Vec<(&str, &str, String)> = fields
            .into_iter()
            .flatten()
            .filter_map(|(name, field)| {
                let to = field.get("to")?.as_str()?;
                Some((name.as_str()?, to, respelt(to)?))
            })
            .collect();
        if !edits.is_empty() {
            if let Some(Ok(text)) = files.text(&note) {
                match edits.iter().try_fold(text, |text, (field, from, to)| renamed_relation(&text, field, from, to)) {
                    Some(text) => written.push((note.clone(), text)),
                    None => tracing::warn!("The relations of {} were left naming where a table was", note),
                }
            }
        }
        if schema.columns.iter().any(|column| column.kind == Kind::Note) {
            if let Ok(Some(mut table)) = Table::read(&files, &note) {
                for (column, place) in table.columns() {
                    let (Kind::Note, Some(place)) = (column.kind, place) else {
                        continue;
                    };
                    for record in &mut table.data.records {
                        // A cell that names no file is no path to keep, and stays as it was written.
                        let there = |link: &String| resolve(&note, link).is_some_and(|path| files.blobs.contains_key(&path));
                        if let Some(link) = respelt(record.get(place)).filter(there) {
                            record.set(place, &link);
                            table.changed = true;
                        }
                    }
                }
                if table.changed {
                    written.push((table.csv, table.data.render()));
                }
            }
        }
    }
    for (path, text) in written {
        let blob = repo.blob(text.as_bytes()).context("failed to write the blob")?;
        index.add(&models::blob_index_entry(path.as_bytes(), blob)).with_context(|| format!("failed to stage {path}"))?;
    }
    Ok(())
}

/// The note `text` with the relation `field` naming `to` in place of `from`, and every other byte as
/// it was. `mcp::frontmatter` edits no key of a mapping in braces, which is how a field is mostly
/// written, so the name is looked for as it is spelt there, and the edit kept only if the note then
/// reads as meant. `None` where none does.
fn renamed_relation(text: &str, field: &str, from: &str, to: &str) -> Option<String> {
    let block = crate::mcp::frontmatter::Note::parse(text).block;
    let mut meant: Value = serde_yaml::from_str(&block).ok()?;
    // The listing has every name as text, where the note may have a number.
    let fields = meant.get_mut("table")?.get_mut("fields")?.as_mapping_mut()?;
    *fields.iter_mut().find(|(name, _)| scalar(name).as_deref() == Some(field))?.1.get_mut("to")? = to.into();
    // As each style of quotes spells it, and as plain text.
    let old = [serde_json::to_string(from).ok()?, format!("'{}'", from.replace('\'', "''")), from.to_owned()].map(|old| regex::escape(&old)).join("|");
    let spelt = regex::Regex::new(&format!(r#"\bto['"]?:[ \t]*({old})"#)).ok()?;
    let plain = to.chars().all(|letter| letter.is_alphanumeric() || "/._-".contains(letter));
    let new = if plain { to.to_owned() } else { serde_json::to_string(to).ok()? };
    let start = text.find(&block)?;
    let renamed = spelt.captures_iter(&block).find_map(|found| {
        let at = found.get(1)?;
        let edited = format!("{}{new}{}", &block[..at.start()], &block[at.end()..]);
        (serde_yaml::from_str::<Value>(&edited).ok()? == meant)
            .then(|| format!("{}{edited}{}", &text[..start], &text[start + block.len()..]))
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
    for (place, name) in table.data.header.values().iter().enumerate().filter(|(_, name)| !name.is_empty()) {
        let values: Vec<&str> = table.data.records.iter().map(|record| record.get(place)).filter(|value| !value.is_empty()).collect();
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
        let changed = commit(&self.repo.lock().unwrap(), path, version, changes, message)?;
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
        extract::{Path, State},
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

    /// `GET /v2/tables/<path>`: the table of a note or a CSV file, with its rows and what is wrong
    /// in them. Its ETag is of the whole answer rather than of the file, since the tables it names
    /// rows of say what is wrong in it too: a browser that holds the answer is told so in a few
    /// bytes, and shows what it holds.
    pub async fn get_table(Path(path): Path<String>, State(state): State<AppState>, headers: HeaderMap) -> Response {
        let table = match state.table(&path) {
            Ok(Some(table)) => table,
            Ok(None) => return StatusCode::NOT_FOUND.into_response(),
            Err(e) => return failed(&format!("read the table {path}"), e),
        };
        let body = match serde_json::to_vec(&table) {
            Ok(body) => body,
            Err(e) => return failed(&format!("read the table {path}"), e.into()),
        };
        let etag = format!("\"{:x}\"", Sha1::digest(&body));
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
