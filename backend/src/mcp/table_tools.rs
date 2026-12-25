//! The table tools: what the web app's table view does, by the same functions (`tables`).

use rmcp::{model::CallToolResult, ErrorData};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::{json_result, tool_error, tools::safe_path};
use crate::models::AppState;
use crate::tables::{Change, Changed, Column, Problem, Refused, Values, View};

/// The most rows `read_table` gives at once, and how many it gives unless told.
const MAX_ROWS: usize = 500;
const DEFAULT_ROWS: usize = 50;
/// The most problems it names: they are given with their count, and the health page has the rest.
const MAX_PROBLEMS: usize = 20;

fn failed(what: &str, error: anyhow::Error) -> CallToolResult {
    let refused = error.downcast_ref::<Refused>().is_some()
        || error.downcast_ref::<crate::models::PathConflict>().is_some()
        || error.downcast_ref::<crate::creation::Refused>().is_some();
    if refused {
        return tool_error(error.to_string());
    }
    tracing::error!("MCP could not {}: {:?}", what, error);
    tool_error(format!("Could not {what}: {error:#}"))
}

fn no_table(path: &str) -> CallToolResult {
    tool_error(format!(
        "There is no table at {path}. A table is a CSV file, or a Markdown note whose frontmatter has a \
         `table:` block; list_tables lists the ones declared.",
    ))
}

pub async fn list_tables(state: &AppState) -> Result<CallToolResult, ErrorData> {
    #[derive(Serialize)]
    struct Listed {
        path: String,
        title: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        rows: Option<usize>,
        columns: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        unread: Option<String>,
    }
    let notes = state.table_notes().await.map_err(|error| ErrorData::internal_error(error.to_string(), None))?;
    let tables: Vec<Listed> = notes
        .into_iter()
        .map(|note| {
            let path = note.path.to_string_lossy().into_owned();
            match state.table(&path) {
                Ok(table) => Listed {
                    title: note.title,
                    rows: table.as_ref().map(|table| table.rows.len()),
                    columns: table.iter().flat_map(|table| &table.columns).map(|column| column.name.clone()).collect(),
                    unread: None,
                    path,
                },
                Err(e) => Listed { title: note.title, rows: None, columns: Vec::new(), unread: Some(e.to_string()), path },
            }
        })
        .collect();
    json_result(&serde_json::json!({ "tables": tables }))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadArgs {
    /// The table's note or its CSV file, from the repository's root: `log/purchases.md`.
    pub path: String,
    /// Only the rows whose cells hold exactly these texts, by column: `{"day": "2026-12-20"}`.
    #[serde(default, rename = "where")]
    pub matching: Option<Values>,
    /// Only the rows whose text in some cell contains this, in either case.
    #[serde(default)]
    pub containing: Option<String>,
    /// How many of the rows to pass over, counting from the last. 0 unless given.
    #[serde(default)]
    pub offset: Option<usize>,
    /// How many rows to give, 50 unless given and at most 500.
    #[serde(default)]
    pub limit: Option<usize>,
}

pub async fn read_table(state: &AppState, args: ReadArgs) -> Result<CallToolResult, ErrorData> {
    // As read_note takes one: a link names a file from the root by a leading slash.
    let path = args.path.trim().trim_start_matches('/');
    let table = match state.table(path) {
        Ok(Some(table)) => table,
        Ok(None) => return Ok(no_table(path)),
        Err(e) => return Ok(failed(&format!("read {path}"), e)),
    };
    match rows_asked_for(&table, &args) {
        Ok(rows) => json_result(&rows),
        Err(why) => Ok(tool_error(why)),
    }
}

#[derive(Debug, Serialize)]
struct Rows<'a> {
    path: &'a str,
    csv: &'a str,
    version: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    key: Option<&'a str>,
    columns: &'a [Column],
    /// How many rows matched, of which `rows` are some.
    matched: usize,
    total: usize,
    rows: Vec<Row<'a>>,
    problem_count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    problems: Vec<&'a Problem>,
}

#[derive(Debug, Serialize)]
struct Row<'a> {
    row: usize,
    /// The cells that hold something.
    values: BTreeMap<&'a str, &'a str>,
}

fn rows_asked_for<'a>(table: &'a View, args: &ReadArgs) -> Result<Rows<'a>, String> {
    let mut wanted = Vec::new();
    for (name, value) in args.matching.iter().flatten() {
        let place = table.columns.iter().position(|column| column.name == *name);
        wanted.push((place.ok_or_else(|| format!("{} has no column {name}.", table.csv))?, value.0.as_str()));
    }
    let containing = args.containing.as_deref().map(str::to_lowercase);
    let matched: Vec<usize> = (0..table.rows.len())
        .filter(|row| {
            let cells = &table.rows[*row];
            wanted.iter().all(|(place, value)| cells[*place] == *value)
                && containing.as_ref().is_none_or(|text| cells.iter().any(|cell| cell.to_lowercase().contains(text)))
        })
        .collect();
    let limit = args.limit.unwrap_or(DEFAULT_ROWS).min(MAX_ROWS);
    // The last rows are the ones just recorded, which is what is mostly asked about; they are
    // still given in the file's order.
    let end = matched.len().saturating_sub(args.offset.unwrap_or(0));
    let rows = matched[end.saturating_sub(limit)..end]
        .iter()
        .map(|row| Row {
            row: *row,
            values: table.columns
                .iter()
                .zip(&table.rows[*row])
                .filter(|(_, cell)| !cell.is_empty())
                .map(|(column, cell)| (column.name.as_str(), cell.as_str()))
                .collect(),
        })
        .collect();
    Ok(Rows {
        path: table.note.as_deref().unwrap_or(&table.csv),
        csv: &table.csv,
        version: &table.version,
        key: table.key.as_deref(),
        columns: &table.columns,
        matched: matched.len(),
        total: table.rows.len(),
        rows,
        problem_count: table.problem_count,
        problems: table.problems.iter().take(MAX_PROBLEMS).collect(),
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddArgs {
    /// The table's note or its CSV file.
    pub path: String,
    /// The `version` read_table gave, or the one the last change of the table answered with.
    pub version: String,
    /// The rows to add, each its values by column.
    pub rows: Vec<Values>,
    /// The commit message.
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RowUpdate {
    /// The row's number, as read_table gave it with `version`.
    pub row: usize,
    /// The cells to change, by column. An empty text empties one.
    pub values: Values,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateArgs {
    /// The table's note or its CSV file.
    pub path: String,
    /// The `version` read_table gave with the row numbers.
    pub version: String,
    pub updates: Vec<RowUpdate>,
    /// The commit message.
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteArgs {
    /// The table's note or its CSV file.
    pub path: String,
    /// The `version` read_table gave with the row numbers.
    pub version: String,
    /// The numbers of the rows to delete, as read_table gave them with `version`.
    pub rows: Vec<usize>,
    /// The commit message.
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoteArgs {
    /// The table's note or its CSV file.
    pub path: String,
    /// The `version` read_table gave with the row number.
    pub version: String,
    /// The row's number.
    pub row: usize,
    /// The column of the type `note` that is to name the note.
    pub column: String,
    /// The commit message.
    #[serde(default)]
    pub message: Option<String>,
}

pub async fn add_rows(state: &AppState, args: AddArgs) -> Result<CallToolResult, ErrorData> {
    let changes: Vec<_> = args.rows.into_iter().map(|values| Change::Add { values }).collect();
    change(state, &args.path, &args.version, &changes, args.message.as_deref()).await
}

pub async fn update_rows(state: &AppState, args: UpdateArgs) -> Result<CallToolResult, ErrorData> {
    let changes: Vec<_> = args.updates.into_iter().map(|update| Change::Update { row: update.row, values: update.values }).collect();
    change(state, &args.path, &args.version, &changes, args.message.as_deref()).await
}

pub async fn delete_rows(state: &AppState, args: DeleteArgs) -> Result<CallToolResult, ErrorData> {
    let changes: Vec<_> = args.rows.into_iter().map(|row| Change::Delete { row }).collect();
    change(state, &args.path, &args.version, &changes, args.message.as_deref()).await
}

pub async fn add_note(state: &AppState, args: NoteArgs) -> Result<CallToolResult, ErrorData> {
    let made = Change::Note { row: args.row, column: args.column };
    change(state, &args.path, &args.version, &[made], args.message.as_deref()).await
}

async fn change(state: &AppState, path: &str, version: &str, changes: &[Change], message: Option<&str>) -> Result<CallToolResult, ErrorData> {
    if changes.is_empty() {
        return Ok(tool_error("Name at least one row."));
    }
    let path = match safe_path(path) {
        Ok(path) => path,
        Err(message) => return Ok(tool_error(message)),
    };
    match state.change_table(&path, version, changes, message).await {
        Ok(Some(changed)) => json_result(&answer(&changed)),
        Ok(None) => Ok(no_table(&path)),
        Err(e) => Ok(failed(&format!("change {path}"), e)),
    }
}

fn answer(changed: &Changed) -> serde_json::Value {
    let mut answer = serde_json::json!({
        "csv": changed.csv,
        "version": changed.version,
        "commit": changed.commit.map(|commit| commit.to_string()),
    });
    if changed.commit.is_none() {
        answer["note"] = "The table said all of this already, so nothing was committed.".into();
    }
    if !changed.others.is_empty() {
        answer["also_changed"] = changed.others.clone().into();
    }
    if !changed.notes.is_empty() {
        answer["notes_made"] = changed.notes.clone().into();
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::Kind;

    #[test]
    fn the_last_rows_that_match_are_given_with_their_numbers() {
        let column = |name: &str| Column {
            name: name.to_owned(), kind: Kind::Text, required: false, options: Vec::new(), to: None, unit: None,
            step: None, multiline: false, default: None, declared: true, unread: false,
        };
        let table = View {
            note: None, csv: "a.csv".to_owned(), title: None, version: "v".to_owned(), key: None,
            columns: vec![column("day"), column("item")],
            rows: (0..10).map(|row| vec![format!("d{}", row % 2), format!("Item {row}")]).collect(),
            problems: Vec::new(), problem_count: 0, suggestion: None,
        };
        let ask = |json: serde_json::Value| serde_json::from_value::<ReadArgs>(json).unwrap();
        let numbers = |args: ReadArgs| -> Vec<usize> { rows_asked_for(&table, &args).unwrap().rows.iter().map(|row| row.row).collect() };
        assert_eq!(numbers(ask(serde_json::json!({ "path": "a.csv", "limit": 3 }))), [7, 8, 9]);
        assert_eq!(numbers(ask(serde_json::json!({ "path": "a.csv", "limit": 2, "offset": 1, "where": { "day": "d1" } }))), [5, 7]);
        assert_eq!(numbers(ask(serde_json::json!({ "path": "a.csv", "containing": "item 4" }))), [4]);
        let unknown = rows_asked_for(&table, &ask(serde_json::json!({ "path": "a.csv", "where": { "size": 1 } })));
        assert_eq!(unknown.unwrap_err(), "a.csv has no column size.");
    }
}
