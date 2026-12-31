//! The table tools: what the web app's table view does, by the same functions (`tables`).

use rmcp::{model::CallToolResult, ErrorData};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::{json_result, tool_error, tools::safe_path};
use crate::models::AppState;
use crate::tables::arrangement::{self, Action, Arrangement, Group};
use crate::tables::{Change, Changed, Column, Kind, Problem, Refused, Values, View};

/// The most rows `read_table` gives at once, and how many it gives unless told.
const MAX_ROWS: usize = 500;
const DEFAULT_ROWS: usize = 50;
/// The most groups it gives: more than a year of days.
const MAX_GROUPS: usize = 400;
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
    /// Only the rows whose text in some cell contains this, in either case. The path of an image is
    /// not looked in.
    #[serde(default)]
    pub containing: Option<String>,
    /// Only the rows of a view the table declares, with its groups and sums. The other arguments
    /// narrow it further.
    #[serde(default)]
    pub view: Option<String>,
    /// Put the rows alike in this column together, a datetime by its day, and give each group's
    /// count and sums under `groups`.
    #[serde(default)]
    pub group: Option<String>,
    /// The columns to add up over all the rows matched, and in each group.
    #[serde(default)]
    pub sum: Option<Vec<String>>,
    /// How many of the rows to pass over, counting from the last. 0 unless given.
    #[serde(default)]
    pub offset: Option<usize>,
    /// How many rows to give, 50 unless given and at most 500. With 0, the groups and sums alone.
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
    let today = chrono::Utc::now().with_timezone(&crate::urgency::local_zone()).date_naive();
    match rows_asked_for(&table, &args, today) {
        Ok(rows) => json_result(&rows),
        Err(why) => Ok(tool_error(why)),
    }
}

#[derive(Debug, Serialize)]
struct Rows<'a> {
    path: &'a str,
    csv: &'a str,
    /// Every CSV file the rows are in, in their order, where there are several.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    files: Vec<&'a str>,
    version: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    key: Option<&'a str>,
    columns: &'a [Column],
    /// How many rows matched, of which `rows` are some.
    matched: usize,
    total: usize,
    rows: Vec<Row<'a>>,
    /// The sums over every row matched.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    sums: BTreeMap<String, String>,
    /// The last of the groups of the rows matched, `group_count` of them in all.
    #[serde(skip_serializing_if = "Option::is_none")]
    groups: Option<Vec<Group>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    group_count: Option<usize>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    views: &'a [Arrangement],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    actions: &'a [Action],
    #[serde(skip_serializing_if = "Vec::is_empty")]
    row_actions: Vec<Action>,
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

/// Row actions without where the web app finds what their formulas come to, which is not given here.
fn as_declared(actions: &[Action]) -> Vec<Action> {
    let mut actions = actions.to_vec();
    actions.iter_mut().flat_map(|action| &mut action.set).for_each(|setting| setting.derived = None);
    actions
}

fn rows_asked_for<'a>(table: &'a View, args: &ReadArgs, today: chrono::NaiveDate) -> Result<Rows<'a>, String> {
    let view = args.view.as_ref().map(|name| {
        table.views.iter().find(|view| view.name == *name).ok_or_else(|| {
            let known: Vec<_> = table.views.iter().map(|view| view.name.as_str()).collect();
            format!("{} has no view {name}. Its views: {}.", table.csv, if known.is_empty() { "none".to_owned() } else { known.join(", ") })
        })
    }).transpose()?;
    let group = args.group.as_ref().or_else(|| view?.group.as_ref());
    let sum = args.sum.as_deref().or_else(|| Some(&view?.sum[..])).unwrap_or_default();
    for name in group.into_iter().chain(sum) {
        let column = table.columns.iter().find(|column| column.name == *name).ok_or_else(|| format!("{} has no column {name}.", table.csv))?;
        if sum.contains(name) {
            arrangement::summed(column).map_err(|why| format!("{why}."))?;
        }
    }
    let mut wanted = Vec::new();
    for (name, value) in args.matching.iter().flatten() {
        let place = table.columns.iter().position(|column| column.name == *name);
        wanted.push((place.ok_or_else(|| format!("{} has no column {name}.", table.csv))?, value.0.as_str()));
    }
    let containing = args.containing.as_deref().map(str::to_lowercase);
    // As in the web app, which shows the image rather than its path.
    let texts: Vec<usize> = (0..table.columns.len()).filter(|place| table.columns[*place].kind != Kind::Image).collect();
    let matched: Vec<usize> = arrangement::matching(&table.columns, &table.rows, view.map_or(&[], |view| &view.filters), today)
        .into_iter()
        .filter(|row| {
            let cells = &table.rows[*row];
            wanted.iter().all(|(place, value)| cells[*place] == *value)
                && containing.as_ref().is_none_or(|text| texts.iter().any(|place| cells[*place].to_lowercase().contains(text)))
        })
        .collect();
    let groups = group.map(|group| arrangement::grouped(&table.columns, &table.rows, &matched, group, sum));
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
        files: if table.files.len() > 1 { table.files.iter().map(|(path, _)| path.as_str()).collect() } else { Vec::new() },
        version: &table.version,
        key: table.key.as_deref(),
        columns: &table.columns,
        matched: matched.len(),
        total: table.rows.len(),
        rows,
        sums: arrangement::sums(&table.columns, &table.rows, &matched, sum),
        group_count: groups.as_ref().map(Vec::len),
        groups: groups.map(|mut groups| groups.split_off(groups.len().saturating_sub(MAX_GROUPS))),
        views: &table.views,
        actions: &table.actions,
        row_actions: as_declared(&table.row_actions),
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

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActionArgs {
    /// The note or the CSV file of the table that declares the action.
    pub path: String,
    /// The `version` read_table gave with the row numbers.
    pub version: String,
    /// For an action with `into`, and needed there: the `version` read_table gave of the table it adds
    /// the row to, or the one the last change of that table answered with.
    #[serde(default)]
    pub into_version: Option<String>,
    /// The name of one of the table's `actions`, or of its `row_actions` with `row`.
    pub action: String,
    /// The number of the row a row action is taken of.
    #[serde(default)]
    pub row: Option<usize>,
    /// What the new row holds in place of what the action gives it, by column: mostly the ones its
    /// `edit` lists, which its reader is to go over.
    #[serde(default)]
    pub values: Option<Values>,
    /// The commit message.
    #[serde(default)]
    pub message: Option<String>,
}

pub async fn act(state: &AppState, args: ActionArgs) -> Result<CallToolResult, ErrorData> {
    let path = match safe_path(&args.path) {
        Ok(path) => path,
        Err(message) => return Ok(tool_error(message)),
    };
    let versions = crate::tables::Versions { own: &args.version, into: args.into_version.as_deref() };
    match state.act_on_table(&path, versions, &args.action, args.row, &args.values.unwrap_or_default(), args.message.as_deref()).await {
        Ok(Some(changed)) => json_result(&answer(&changed)),
        Ok(None) => Ok(no_table(&path)),
        Err(e) => Ok(failed(&format!("take the action {} of {path}", args.action), e)),
    }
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

    #[test]
    fn the_last_rows_that_match_are_given_with_their_numbers() {
        let column = |name: &str| Column::text(name, true);
        let mut photo = column("photo");
        photo.kind = Kind::Image;
        let table = View {
            note: None, csv: "a.csv".to_owned(), title: None, version: "v".to_owned(), files: Vec::new(), key: None, search: Vec::new(),
            columns: vec![column("day"), column("item"), photo],
            rows: (0..10).map(|row| vec![format!("d{}", row % 2), format!("Item {row}"), format!("photos/item {}.png", row / 2)]).collect(),
            views: Vec::new(), actions: Vec::new(), row_actions: Vec::new(), derived: Vec::new(),
            problems: Vec::new(), problem_count: 0, suggestion: None,
        };
        let ask = |json: serde_json::Value| serde_json::from_value::<ReadArgs>(json).unwrap();
        let numbers = |args: ReadArgs| -> Vec<usize> { rows_asked_for(&table, &args, chrono::NaiveDate::MIN).unwrap().rows.iter().map(|row| row.row).collect() };
        assert_eq!(numbers(ask(serde_json::json!({ "path": "a.csv", "limit": 3 }))), [7, 8, 9]);
        assert_eq!(numbers(ask(serde_json::json!({ "path": "a.csv", "limit": 2, "offset": 1, "where": { "day": "d1" } }))), [5, 7]);
        assert_eq!(numbers(ask(serde_json::json!({ "path": "a.csv", "containing": "item 4" }))), [4]);
        let unknown = rows_asked_for(&table, &ask(serde_json::json!({ "path": "a.csv", "where": { "size": 1 } })), chrono::NaiveDate::MIN);
        assert_eq!(unknown.unwrap_err(), "a.csv has no column size.");
    }

    #[test]
    fn rows_are_put_together_and_added_up_as_asked_or_as_a_view_does() {
        let mut number = Column::text("amount", true);
        number.kind = Kind::Number;
        let table = View {
            note: None, csv: "a.csv".to_owned(), title: None, version: "v".to_owned(), files: Vec::new(), key: None, search: Vec::new(),
            columns: vec![Column::text("day", true), number],
            rows: (0..4).map(|row| vec![format!("d{}", row % 2), row.to_string()]).collect(),
            views: vec![Arrangement { name: "daily".to_owned(), group: Some("day".to_owned()), sum: vec!["amount".to_owned()], ..Arrangement::default() }],
            actions: Vec::new(), row_actions: Vec::new(), derived: Vec::new(), problems: Vec::new(), problem_count: 0, suggestion: None,
        };
        let ask = |json: serde_json::Value| {
            let args = serde_json::from_value::<ReadArgs>(json).unwrap();
            rows_asked_for(&table, &args, chrono::NaiveDate::MIN).map(|rows| serde_json::to_value(rows).unwrap())
        };
        let view = ask(serde_json::json!({ "path": "a.csv", "view": "daily", "limit": 0 })).unwrap();
        assert_eq!(view["groups"], serde_json::json!([
            { "value": "d0", "count": 2, "sums": { "amount": "2" } },
            { "value": "d1", "count": 2, "sums": { "amount": "4" } },
        ]));
        assert_eq!((&view["sums"], &view["rows"], &view["matched"]), (&serde_json::json!({ "amount": "6" }), &serde_json::json!([]), &serde_json::json!(4)));
        let narrowed = ask(serde_json::json!({ "path": "a.csv", "view": "daily", "where": { "day": "d1" } })).unwrap();
        assert_eq!(narrowed["groups"][0]["value"], "d1");
        assert_eq!(ask(serde_json::json!({ "path": "a.csv", "view": "x" })).unwrap_err(), "a.csv has no view x. Its views: daily.");
        assert_eq!(ask(serde_json::json!({ "path": "a.csv", "sum": ["day"] })).unwrap_err(), "day holds no number to add up.");
    }
}
