//! The tools themselves, kept apart from the router so each one reads as what it does.

use rmcp::{model::CallToolResult, ErrorData};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{json_result, tool_error};
use crate::models::AppState;
use crate::search::{run_search, validate_search_request, SearchRequest};
use crate::tasks::{
    check_tree_naming, date_texts, task_of, task_status_of, TASKS_DIR, STATUS_KINDS,
};

/// The largest note this will return in one call.
///
/// Notes are prose and nothing like this large, but the repository also holds images and the
/// occasional generated file, and a tool must not be able to spend a whole context window by
/// being pointed at one.
pub(crate) const MAX_NOTE_BYTES: usize = 256 * 1024;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SearchArgs {
    /// The query. Bare words match anywhere; `path:`, `title:` and `body:` restrict a term;
    /// `+` requires and `-` excludes; `"a phrase"` matches words in order.
    pub query: String,
    /// `text` (default), `semantic`, `hybrid`, or `grep`.
    #[serde(default)]
    pub mode: Option<String>,
    /// How many results to return, 1 to 100. Defaults to 20.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// One result, trimmed to what a model actually uses.
///
/// The full HTTP response carries index status, blob and passage identities and per-source
/// scores; none of that helps a model decide what to read next, and all of it costs tokens.
#[derive(Debug, Serialize)]
struct Hit {
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    start_line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    end_line: Option<usize>,
    snippet: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    row: Option<crate::search::RowHit>,
}

#[derive(Debug, Serialize)]
struct SearchOutput {
    /// Which modes actually ran. It can differ from what was asked for -- a hybrid search on a
    /// server without embeddings runs text only -- and `warnings` says why.
    executed_modes: Vec<String>,
    /// The commit the results describe, so a caller can tell two searches apart.
    commit: String,
    hits: Vec<Hit>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<String>,
}

pub async fn search_notes(
    state: &AppState,
    args: SearchArgs,
) -> Result<CallToolResult, ErrorData> {
    let mode = match args.mode.as_deref().unwrap_or("text") {
        "text" => crate::search::query::SearchMode::Text,
        "semantic" => crate::search::query::SearchMode::Semantic,
        "hybrid" => crate::search::query::SearchMode::Hybrid,
        "grep" => crate::search::query::SearchMode::Grep,
        other => {
            return Ok(tool_error(format!(
                "{other:?} is not a search mode. Use text, semantic, hybrid or grep.",
            )))
        },
    };

    let request = SearchRequest {
        query: args.query,
        mode,
        limit: args.limit.unwrap_or(20),
    };
    // The same bounds the HTTP endpoint applies, reported as something the model can correct
    // rather than as a server fault.
    if let Err(failure) = validate_search_request(&request) {
        return Ok(tool_error(failure.message));
    }

    match run_search(state, request).await {
        Ok(response) => json_result(&SearchOutput {
            executed_modes: response
                .executed_modes
                .iter()
                .map(|mode| format!("{mode:?}").to_lowercase())
                .collect(),
            commit: response.commit,
            hits: response
                .hits
                .into_iter()
                .map(|hit| Hit {
                    path: hit.path,
                    title: hit.title,
                    start_line: hit.start_line,
                    end_line: hit.end_line,
                    snippet: hit.snippet,
                    row: hit.row,
                })
                .collect(),
            warnings: response
                .warnings
                .into_iter()
                .map(|warning| warning.message)
                .collect(),
        }),
        // A busy index or a malformed query is the caller's to retry or rephrase, so it is a
        // tool-level error carrying the same stable code the HTTP API returns.
        Err(failure) => Ok(tool_error(format!("{} ({})", failure.message, failure.code))),
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReadArgs {
    /// The exact repository path, as a search result reported it: `ideas/draft.md`.
    pub path: String,
}

#[derive(Debug, Serialize)]
struct ReadOutput {
    path: String,
    content: String,
    /// Present only when the note was longer than this tool will return in one call: how many
    /// of its bytes `content` holds, which a cut at a character boundary can leave short of the
    /// limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    truncated_at_bytes: Option<usize>,
    /// Which version of the note `content` is, for `update_note` to replace that one and no
    /// other, and for the task and event tools to change what it holds of a task or an event.
    /// Given for a note cut short too: those tools change only what they are given, which is no
    /// sign the note was read whole, and need a version for every note the web app can change,
    /// while `update_note` does not replace one cut short whatever version it names.
    version: String,
}

pub async fn read_note(state: &AppState, args: ReadArgs) -> Result<CallToolResult, ErrorData> {
    let path = args.path.trim().trim_start_matches('/');
    if path.is_empty() {
        return Ok(tool_error("A path is required."));
    }

    let Some((blob, bytes)) = crate::find_entry_blob(state, path).await else {
        return Ok(tool_error(format!(
            "No file at {path:?}. Paths are exact and relative to the repository root; \
             use search_notes to find one.",
        )));
    };

    match read_of(path, blob, &bytes) {
        Ok(read) => json_result(&read),
        Err(what) => Ok(tool_error(format!("{what} This tool reads notes."))),
    }
}

/// What read_note gives of the file `bytes` at `path`, the blob `blob`, or what it is where it is
/// not text.
fn read_of(path: &str, blob: git2::Oid, bytes: &[u8]) -> Result<ReadOutput, String> {
    if let Some(what) = not_text(path, bytes) {
        return Err(what);
    }

    let truncated = is_cut_short(bytes.len());
    // `not_text` has checked it is UTF-8.
    let text = std::str::from_utf8(bytes).unwrap_or_default();
    let content = if truncated { within_limit(text) } else { text }.to_owned();

    let truncated_at_bytes = truncated.then_some(content.len());
    Ok(ReadOutput {
        path: path.to_owned(),
        content,
        truncated_at_bytes,
        version: blob.to_string(),
    })
}

/// What a file is, when read_note returns none of it because it is not text.
///
/// Reading an image as text would produce a page of replacement characters and teach the model
/// nothing, so it is told what the file is instead.
fn not_text(path: &str, bytes: &[u8]) -> Option<String> {
    let mime = crate::guess_mime_from_path(path);
    if mime.starts_with("image/") || mime.starts_with("video/") || mime.starts_with("audio/") {
        return Some(format!("{path:?} is {mime}, not text."));
    }
    if std::str::from_utf8(bytes).is_err() {
        return Some(format!("{path:?} is not UTF-8 text."));
    }
    None
}

/// Whether read_note hands over less than the whole of a file of `len` bytes.
pub(crate) fn is_cut_short(len: usize) -> bool {
    len > MAX_NOTE_BYTES
}

/// Refuses calendar settings that moried or the web app would not read whole.
///
/// A value either leaves out does nothing where it is, so a commit that writes one would report a
/// setting made that is not: a subscription moried skips is never fetched, an alarm that is not
/// one never rings, and a key the web app does not know is gone on its next save.
fn check_settings(path: &str, content: &str) -> Result<(), String> {
    if path != crate::v2::CALENDARS_PATH {
        return Ok(());
    }
    let unread = crate::calendar_config::unread(content)
        .map_err(|reason| format!("{path:?} would not be read: {reason}."))?;
    if unread.is_empty() {
        return Ok(());
    }
    let lines: Vec<_> = unread.iter().map(|unread| format!("- {}: {}", unread.at, unread.message)).collect();
    Err(format!(
        "{path:?} would hold values moried or the web app does not read, so nothing was written:\n{}\n\
         A subscription has a text id and url, a text name and color if any, and enabled true or \
         false; alarms follow the alarm grammar; colours and names are text.",
        lines.join("\n"),
    ))
}

/// Refuses to replace a file that `read_note` does not return whole.
///
/// update_note takes the whole file back, and read_note hands over no more than `MAX_NOTE_BYTES`
/// of one, so a file replaced from what was read of a longer one would lose the rest, which the
/// model never saw. Of an image, or a file in another encoding, it hands over nothing, and text
/// written over one would replace a file the model never saw at all.
fn check_read_whole(path: &str, bytes: &[u8]) -> Result<(), String> {
    if let Some(what) = not_text(path, bytes) {
        return Err(format!(
            "{what} read_note returns none of it, so it cannot have been read, and replacing it \
             with text would delete it. Use the web app for it.",
        ));
    }
    let len = bytes.len();
    if !is_cut_short(len) {
        return Ok(());
    }
    // The task and event tools are offered first, though their own fallback is this tool: for
    // what they cannot do, only the web app remains.
    Err(format!(
        "{path:?} is {len} bytes, more than the {} KiB read_note returns, so it cannot have been \
         read whole, and replacing it with what was read would delete the rest. For a task or an \
         event, use the task and event tools, which change only what they are given; for an edit \
         they cannot make, or anything else in it, use the web app.",
        MAX_NOTE_BYTES / 1024,
    ))
}

/// As much of `text` as `MAX_NOTE_BYTES` holds, cut at the last character boundary within it.
///
/// Counted in bytes, not characters: a note in Japanese, at three bytes a character, would
/// otherwise run to three times the limit.
fn within_limit(text: &str) -> &str {
    &text[..text.floor_char_boundary(MAX_NOTE_BYTES)]
}

// ---------------------------------------------------------------------------------------------
// Listing
// ---------------------------------------------------------------------------------------------

/// The default and maximum page for every listing tool.
///
/// A repository may hold thousands of files. Handing a model all of them costs a large part of a
/// context window and tells it almost nothing, so a page is the only shape offered.
const DEFAULT_PAGE: usize = 50;
const MAX_PAGE: usize = 500;

fn page_size(requested: Option<usize>) -> usize {
    requested.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListNotesArgs {
    /// Only paths starting with this, e.g. `.tasks/` or `projects/`. Omit for the whole
    /// repository.
    #[serde(default)]
    pub path_prefix: Option<String>,
    /// How many to return, 1 to 500. Defaults to 50.
    #[serde(default)]
    pub limit: Option<usize>,
    /// How many to skip. Pass the `next_offset` of the previous call to continue.
    #[serde(default)]
    pub offset: Option<usize>,
}

#[derive(Debug, Serialize)]
struct NoteSummary {
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    /// Last modified, as Git attributes it.
    modified: String,
    size: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    /// Present when the note carries a `task:` block, so a listing says which notes are tasks
    /// without a second call.
    #[serde(skip_serializing_if = "Option::is_none")]
    task_status: Option<String>,
}

#[derive(Debug, Serialize)]
struct ListOutput<T> {
    commit: String,
    total: usize,
    items: Vec<T>,
    /// Absent when this page was the last.
    #[serde(skip_serializing_if = "Option::is_none")]
    next_offset: Option<usize>,
}

/// The `tags:` list, ignoring anything that is not a list of strings.
///
/// Frontmatter is whatever the file said, so a malformed value means "no tags here" rather than
/// an error that would lose the rest of the listing.
fn tags_of(metadata: Option<&serde_yaml::Value>) -> Vec<String> {
    metadata
        .and_then(|value| value.get("tags"))
        .and_then(|tags| tags.as_sequence())
        .map(|tags| {
            tags.iter()
                .filter_map(|tag| tag.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn summarize(entry: &crate::models::ListEntry) -> NoteSummary {
    NoteSummary {
        path: entry.path.to_string_lossy().into_owned(),
        title: entry.title.clone(),
        modified: entry.time.to_rfc3339(),
        size: entry.size,
        tags: tags_of(entry.metadata.as_ref()),
        task_status: task_status_of(entry.metadata.as_ref()),
    }
}

pub async fn list_notes(
    state: &AppState,
    args: ListNotesArgs,
) -> Result<CallToolResult, ErrorData> {
    let (commit, mut entries) = match state.get_entries(None).await {
        Ok(listing) => listing,
        Err(e) => {
            tracing::error!("MCP list_notes could not read the listing: {:?}", e);
            return Err(ErrorData::internal_error(
                "the note listing could not be read".to_owned(),
                None,
            ));
        },
    };

    if let Some(prefix) = args.path_prefix.as_deref().map(|p| p.trim_start_matches('/')) {
        entries.retain(|entry| entry.path.to_string_lossy().starts_with(prefix));
    }
    // Newest first: a model asking "what is here" almost always wants what was touched last.
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.time));

    let total = entries.len();
    let offset = args.offset.unwrap_or(0).min(total);
    let limit = page_size(args.limit);
    let items = entries[offset..].iter().take(limit).map(summarize).collect::<Vec<_>>();
    let next_offset = (offset + items.len() < total).then_some(offset + items.len());

    json_result(&ListOutput { commit: commit.to_string(), total, items, next_offset })
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListTasksArgs {
    /// Only tasks in this state: `backlog`, `todo`, `in_progress`, `waiting`, `blocked`,
    /// `on_hold`, `done` or `canceled`. Omit for every state.
    #[serde(default)]
    pub status: Option<String>,
    /// Only tasks carrying this tag.
    #[serde(default)]
    pub tag: Option<String>,
    /// How many to return, 1 to 500. Defaults to 50.
    #[serde(default)]
    pub limit: Option<usize>,
    /// How many to skip. Pass the `next_offset` of the previous call to continue.
    #[serde(default)]
    pub offset: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
struct TaskSummary {
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    /// The `task:` block as `canonical_task` reads it: as declared, but for the keys an older
    /// task model wrote. A note in the tree whose `task:` is not a mapping has it as written, and
    /// one without any has null (`task_summaries`).
    task: serde_json::Value,
    urgency: crate::urgency::Urgency,
    #[serde(skip_serializing_if = "Option::is_none")]
    progress: Option<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    /// The version of the note the task was listed at, spelt as read_note gives one, for a change
    /// made of what this listed to name, as a board in the web app names the version it drew a
    /// task at (`TaskNode.version`).
    #[serde(skip_serializing_if = "String::is_empty")]
    version: String,
}

pub async fn task_settings(state: &AppState) -> Result<(crate::urgency::Settings, Vec<String>), ErrorData> {
    let Some(text) = note_text(state, ".mory/tasks.yaml").await? else {
        return Ok((crate::urgency::Settings::default(), vec![]));
    };
    match serde_yaml::from_str(&text) {
        Ok(value) => Ok(crate::urgency::read_settings(&value)),
        Err(error) => Ok((crate::urgency::Settings::default(), vec![format!("Invalid task settings: {error}")])),
    }
}

/// A `task:` block as the web app reads it, so a model is not shown measures the task model no
/// longer has: `urgency`, `progress` and `scheduled_dates` dropped, `start_at` read as
/// `available_from` where that is unset, and a numeric importance read by its name or, where it
/// has none, dropped. Everything else is as declared.
fn canonical_task(block: &serde_yaml::Mapping) -> serde_json::Value {
    let mut task = serde_json::to_value(block).unwrap_or(serde_json::json!({}));
    if let Some(map) = task.as_object_mut() {
        for key in ["urgency", "progress", "scheduled_dates"] {
            map.remove(key);
        }
        if let Some(start) = map.remove("start_at") {
            let available = map.entry("available_from").or_insert(serde_json::Value::Null);
            if available.is_null() {
                *available = start;
            }
        }
        match block.get("importance").and_then(crate::urgency::importance) {
            Some(level) => { map.insert("importance".into(), level.into()); },
            None => { map.remove("importance"); },
        }
    }
    task
}

fn derived_task(index: usize, entries: &[crate::models::ListEntry], hierarchy: &crate::tasks::TaskHierarchy, settings: &crate::urgency::Settings, now: chrono::DateTime<chrono::Utc>, zone: chrono_tz::Tz) -> (crate::urgency::Urgency, Option<f64>) {
    let entry = &entries[index];
    let descendants = hierarchy.descendants(index);
    let own = |entry: &crate::models::ListEntry| crate::urgency::calculate(
        entry.metadata.as_ref().and_then(|root| root.get("task")).unwrap_or(&serde_yaml::Value::Null),
        &tags_of(entry.metadata.as_ref()), settings, now, zone,
    );
    let mut urgency = own(entry);
    if !crate::tasks::is_over(task_status_of(entry.metadata.as_ref()).as_deref()) {
        for &child_index in &descendants {
            let child = &entries[child_index];
            if !crate::tasks::is_over(task_status_of(child.metadata.as_ref()).as_deref()) {
                let derived = own(child);
                if crate::urgency::compare(&derived, &urgency).is_lt() {
                    urgency = crate::urgency::Urgency { actionable: urgency.actionable, short_window: urgency.short_window, ..derived };
                }
            }
        }
    }
    let progress = if descendants.is_empty() { None } else {
        let leaves = descendants.iter().copied().filter(|&child| hierarchy.children[child].is_empty()).map(|child| &entries[child]).filter(|child| task_status_of(child.metadata.as_ref()).as_deref() != Some("canceled")).collect::<Vec<_>>();
        let done = leaves.iter().filter(|child| task_status_of(child.metadata.as_ref()).as_deref() == Some("done")).count();
        Some(if leaves.is_empty() { 0.0 } else { done as f64 / leaves.len() as f64 * 100.0 })
    };
    (urgency, progress)
}

/// The tasks `list_tasks` lists, before they are sorted and paged: every note in the task tree, as
/// the web app's tree and `TaskHierarchy` count them, by the path alone. One without a `task:`
/// mapping is listed too, with `task` as written -- null where there is none -- rather than left
/// out while the tree still shows it; a status filter matches only a status the note writes.
fn task_summaries(
    entries: &[crate::models::ListEntry],
    args: &ListTasksArgs,
    settings: &crate::urgency::Settings,
    now: chrono::DateTime<chrono::Utc>,
    zone: chrono_tz::Tz,
) -> Vec<(chrono::DateTime<chrono::FixedOffset>, TaskSummary)> {
    let hierarchy = crate::tasks::TaskHierarchy::new(entries);
    let mut tasks = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        if !hierarchy.valid[index] { continue; }
        let task = match task_of(entry) {
            Some((_, block)) => canonical_task(block),
            None => entry.metadata.as_ref()
                .and_then(|root| root.get("task"))
                .and_then(|value| serde_json::to_value(value).ok())
                .unwrap_or(serde_json::Value::Null),
        };
        if let Some(wanted) = args.status.as_deref() {
            if task_status_of(entry.metadata.as_ref()).as_deref() != Some(wanted) {
                continue;
            }
        }
        let tags = tags_of(entry.metadata.as_ref());
        if let Some(wanted) = args.tag.as_deref() {
            if !tags.iter().any(|tag| tag == wanted) {
                continue;
            }
        }
        let (urgency, progress) = derived_task(index, entries, &hierarchy, settings, now, zone);
        tasks.push((
            entry.time,
            TaskSummary {
                path: entry.path.to_string_lossy().into_owned(),
                title: entry.title.clone(),
                task,
                urgency,
                progress,
                tags,
                version: entry.version.trim_matches('"').to_owned(),
            },
        ));
    }
    tasks
}

pub async fn list_tasks(
    state: &AppState,
    args: ListTasksArgs,
) -> Result<CallToolResult, ErrorData> {
    if let Some(status) = args.status.as_deref() {
        if !STATUS_KINDS.contains(&status) {
            return Ok(tool_error(format!(
                "{status:?} is not a task status. Use one of: {}.",
                STATUS_KINDS.join(", "),
            )));
        }
    }

    let (commit, entries) = match state.get_entries(Some(".tasks/*")).await {
        Ok(listing) => listing,
        Err(e) => {
            tracing::error!("MCP list_tasks could not read the listing: {:?}", e);
            return Err(ErrorData::internal_error(
                "the task listing could not be read".to_owned(),
                None,
            ));
        },
    };

    let (settings, warnings) = task_settings(state).await?;
    let mut tasks = task_summaries(&entries, &args, &settings, chrono::Utc::now(), crate::urgency::local_zone());
    tasks.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
    let total = tasks.len();
    let offset = args.offset.unwrap_or(0).min(total);
    let limit = page_size(args.limit);
    let items = tasks[offset..]
        .iter()
        .take(limit)
        .map(|(_, task)| task)
        .cloned()
        .collect::<Vec<_>>();
    let next_offset = (offset + items.len() < total).then_some(offset + items.len());

    #[derive(Serialize)]
    struct TaskOutput {
        #[serde(flatten)]
        listing: ListOutput<TaskSummary>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        warnings: Vec<String>,
    }
    json_result(&TaskOutput { listing: ListOutput { commit: commit.to_string(), total, items, next_offset }, warnings })
}

// ---------------------------------------------------------------------------------------------
// Calendar
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EventsArgs {
    /// The first day of the window, `YYYY-MM-DD`.
    pub start: String,
    /// The last day of the window, `YYYY-MM-DD`.
    pub end: String,
    /// The IANA zone the days are taken in and the occurrences are given in, such as
    /// `Asia/Tokyo`. Defaults to moried's own. It changes how a time is written, never which
    /// moment it is: one a note writes without an offset is read in moried's zone whatever this
    /// says, as update_event reads it. A whole day is its own date in any zone.
    #[serde(default)]
    pub tz: Option<String>,
}

/// moried's reading of the notes, shown in the zone a calendar tool was asked for or in moried's
/// own; `Err` names one that is not a zone.
fn view_of(tz: Option<&str>) -> Result<crate::agenda::View, String> {
    let reader = crate::note_events::Reader { zone: crate::urgency::local_zone(), now: chrono::Utc::now() };
    let zone = match tz.map(str::trim).filter(|tz| !tz.is_empty()) {
        None => reader.zone,
        Some(name) => name
            .parse::<chrono_tz::Tz>()
            .map_err(|_| format!("{name} is not an IANA time zone, such as Asia/Tokyo."))?,
    };
    Ok(crate::agenda::View { reader, zone })
}

/// An `alarms:` list as the notes hold it, checked by `alarms::check_list` and written as given.
pub fn alarm_list(alarms: &[String]) -> Result<serde_yaml::Value, String> {
    let list = crate::alarms::check_list(alarms)?;
    Ok(serde_yaml::Value::Sequence(list.into_iter().map(serde_yaml::Value::String).collect()))
}

/// The `YYYY-MM-DD` every event value begins with, whatever else it carries.
///
/// Filtering on the date rather than the instant means an event within a few hours of a window
/// edge can fall on the wrong side of it. That is the honest resolution available here: the
/// window itself is given in bare dates, and taking offsets into account would imply a precision
/// the request does not have.
fn leading_date(value: &str) -> Option<chrono::NaiveDate> {
    let trimmed = value.trim();
    let head = trimmed.get(..10)?;
    chrono::NaiveDate::parse_from_str(head, "%Y-%m-%d").ok()
}

#[derive(Debug, Serialize)]
struct EventSummary {
    path: String,
    /// The key this event has in the note's `events:` map.
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    note_title: Option<String>,
    /// Where each of its occurrences that starts inside the window starts, as the calendar draws
    /// it: what its rule generates, adjusted by its exclusions and overrides, and what it lists.
    occurrences_in_window: Vec<String>,
    /// True when this event carries a `repeat` rule.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    recurs: bool,
    /// The `events:` entry exactly as the note declares it.
    declaration: serde_json::Value,
    /// The version of the note the event was listed at, spelt as read_note gives one, for a
    /// change of the event made of what this listed to name.
    #[serde(skip_serializing_if = "String::is_empty")]
    version: String,
}

/// One of a task's dates, which the web app draws on the calendar as an event of its own.
#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct TaskDateSummary {
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    /// `due_by` or `deadline`.
    pub(crate) field: &'static str,
    /// The value exactly as the task declares it.
    pub(crate) date: String,
    /// The task's `status.kind`. A done or canceled task's dates are still listed, as the calendar
    /// still draws them, so this is what tells a date that stands from one that is settled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) status: Option<String>,
}

#[derive(Debug, Serialize)]
struct EventsOutput {
    commit: String,
    window: (String, String),
    events: Vec<EventSummary>,
    /// Always present, even when empty, so "no deadlines this week" is an answer rather than a
    /// field the caller has to wonder about.
    task_dates: Vec<TaskDateSummary>,
    /// The event categories `.mory/calendars.yaml` configures, keyed by id, exactly as declared.
    /// Always present, for the same reason as `task_dates`.
    categories: serde_json::Value,
    /// The `alarms:` block of `.mory/calendars.yaml`, exactly as declared: when an event rings
    /// where its note and its category say nothing, and a task's dates where it says nothing.
    alarms: serde_json::Value,
    /// Why `categories` and `alarms` are both empty when the file could not be read, so an
    /// unreadable file is not mistaken for one that configures none: `{}` is what both look like.
    #[serde(skip_serializing_if = "Option::is_none")]
    categories_error: Option<String>,
    /// Said once per call rather than trusted to the tool description: how the categories and the
    /// alarms apply is in no single field, and `declaration` is the note as written, with none of
    /// it applied.
    note: &'static str,
}

/// Every task due date and deadline whose day falls inside the window.
///
/// The web app's calendar and home page draw these as events, derived by `taskDatesFromEntries`
/// in `frontend/src/events.ts`; without them here, a model asked what is coming up this week
/// would miss every deadline in it. The same rules apply: only a note on a path the task tree
/// accepts, one entry per field holding a date, and a finished task's dates kept. There is nothing
/// to expand -- a task has at most one of each -- so no expander is at stake.
pub(crate) fn task_dates_in_window(
    entries: &[crate::models::ListEntry],
    from: chrono::NaiveDate,
    to: chrono::NaiveDate,
) -> Vec<TaskDateSummary> {
    let mut dates = Vec::new();
    for entry in entries {
        // A `task:` block on any other path is not in the task tree, and the calendar skips it.
        let Some((path, task)) = task_of(entry) else {
            continue;
        };

        for (field, date) in date_texts(task) {
            // A value that is not a date is a task without that date, never an error that would
            // lose the rest of the week.
            let Some(day) = leading_date(date) else {
                continue;
            };
            if day < from || to < day {
                continue;
            }
            dates.push((day, TaskDateSummary {
                path: path.clone().into_owned(),
                title: entry.title.clone(),
                field: field.key(),
                date: date.to_owned(),
                status: task_status_of(entry.metadata.as_ref()),
            }));
        }
    }

    dates.sort_by(|(a_day, a), (b_day, b)| {
        a_day
            .cmp(b_day)
            .then_with(|| a.date.cmp(&b.date))
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.field.cmp(b.field))
    });
    dates.into_iter().map(|(_, summary)| summary).collect()
}

/// The `categories:` and `alarms:` blocks of the calendar configuration, as declared, and why they
/// are both empty if the file could not be read.
///
/// A block the file does not have, or one that is not a mapping, is `{}`, which is also what a file
/// that could not be read leaves, so the reason is returned beside them for the two not to be mixed
/// up. Handed over as declared rather than applied to each event: resolving a nested id and
/// filling in a template here would be a second copy of what `frontend/src/events.ts` does, in
/// another language and with nothing comparing the two.
fn config_blocks(
    config: anyhow::Result<crate::v2::CalendarConfig>,
) -> (serde_json::Value, serde_json::Value, Option<String>) {
    let declared = |block: Option<&serde_yaml::Mapping>| {
        block
            .and_then(|block| serde_json::to_value(block).ok())
            .unwrap_or_else(|| serde_json::json!({}))
    };
    match config {
        Ok(config) => (declared(config.categories()), declared(config.alarms()), None),
        Err(e) => (serde_json::json!({}), serde_json::json!({}), Some(format!("{e:#}"))),
    }
}

/// Every event with an occurrence that starts in the days `[from, to]`, with those occurrences, in
/// the order of the first.
///
/// Expanded as the calendar expands them, and through the same function the agenda and the alarms
/// use, so this lists no occurrence the calendar does not draw, and misses none it does. The events
/// are named as `note_events` names them, so a numeric key or a list of events is listed too.
fn events_in_window(
    entries: &[crate::models::ListEntry],
    from: chrono::NaiveDate,
    to: chrono::NaiveDate,
    view: &crate::agenda::View,
) -> Vec<EventSummary> {
    let (window_from, window_to) = view.days(from, to);
    let (look_from, look_to) = view.reach(from, to);
    let mut starts: std::collections::HashMap<(String, String), Vec<crate::note_events::Start>> =
        std::collections::HashMap::new();
    for occurrence in crate::note_events::occurrences(entries, look_from, look_to, &view.reader) {
        if (window_from..=window_to).contains(&view.begins(occurrence.start)) {
            starts.entry((occurrence.path, occurrence.event)).or_default().push(occurrence.start);
        }
    }

    let mut events = Vec::new();
    for entry in entries {
        let path = entry.path.to_string_lossy().into_owned();
        for (name, event) in crate::note_events::declared_events(entry) {
            let Some(mut in_window) = starts.remove(&(path.clone(), name.clone())) else {
                continue;
            };
            in_window.sort_by_key(|start| view.begins(*start));
            let first = view.begins(in_window[0]);
            let Ok(declaration) = serde_json::to_value(event) else {
                tracing::debug!("Skipping an unreadable event in {}", entry.path.display());
                continue;
            };
            events.push((first, EventSummary {
                path: path.clone(),
                recurs: event.get("repeat").is_some_and(|value| !value.is_null()),
                name,
                note_title: entry.title.clone(),
                occurrences_in_window: in_window.into_iter().map(|start| agenda_time(start, view)).collect(),
                declaration,
                version: entry.version.trim_matches('"').to_owned(),
            }));
        }
    }

    events.sort_by(|(a_first, a), (b_first, b)| {
        a_first.cmp(b_first).then_with(|| a.path.cmp(&b.path)).then_with(|| a.name.cmp(&b.name))
    });
    events.into_iter().map(|(_, event)| event).collect()
}

pub async fn list_events(
    state: &AppState,
    args: EventsArgs,
) -> Result<CallToolResult, ErrorData> {
    let (Some(from), Some(to)) = (leading_date(&args.start), leading_date(&args.end)) else {
        return Ok(tool_error("start and end must both be dates, as YYYY-MM-DD."));
    };
    if to < from {
        return Ok(tool_error("The window ends before it starts."));
    }
    let view = match view_of(args.tz.as_deref()) {
        Ok(view) => view,
        Err(message) => return Ok(tool_error(message)),
    };

    let (commit, entries) = match state.get_entries(None).await {
        Ok(listing) => listing,
        Err(e) => {
            tracing::error!("MCP list_events could not read the listing: {:?}", e);
            return Err(ErrorData::internal_error(
                "the note listing could not be read".to_owned(),
                None,
            ));
        },
    };

    let events = events_in_window(&entries, from, to, &view);

    let task_dates = task_dates_in_window(&entries, from, to);

    let (categories, alarms, categories_error) =
        config_blocks(crate::v2::read_calendar_config(state).await);

    json_result(&EventsOutput {
        commit: commit.to_string(),
        window: (from.to_string(), to.to_string()),
        events,
        task_dates,
        categories,
        alarms,
        categories_error,
        note: "Each event is listed with every occurrence of it that starts inside the window, as \
               the calendar draws it: what a `repeat` rule generates, less its exclusions and with \
               its overrides applied, and what it lists. An event none of whose occurrences starts \
               in the window is not listed. `task_dates` holds each task due_by and deadline \
               inside the window, which the calendar draws as events too; one whose `status` is \
               done or canceled is settled. An event's `category` names an entry of `categories`, \
               which the calendar draws it with: that entry's `color` unless the event sets its \
               own, and its `name` template, in which `{{name}}` stands for the event's name. A \
               nested id such as `meeting/1on1` takes what it does not set from `meeting`. \
               `declaration` is the note as written, with none of this applied. An occurrence \
               rings at its own `alarms`, which an override or an instance may set, else its \
               event's, else its category's, else the global `alarms.timed` or `alarms.all_day`, \
               else at its start if it is timed and never if it is all-day; `[]` silences. A \
               task's date rings at the task's own `task.alarms` for it, which `list_tasks` \
               returns under `task`, else the global `alarms.due_by` or `alarms.deadline`, else \
               never.",
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ImportedEventsArgs {
    /// The first day of the window, `YYYY-MM-DD`.
    pub start: String,
    /// The last day of the window, `YYYY-MM-DD`.
    pub end: String,
    /// Also return `series`: the whole definition of each series an occurrence belongs to -- its
    /// rule, exclusions and overrides -- which writing a note that claims the series needs. Off
    /// unless asked for.
    #[serde(default)]
    pub include_series: Option<bool>,
}

/// What `list_imported_events` returns: the endpoint's response, with `series` only on request.
///
/// The web app needs `series` to convert an event into a note, and the endpoint returns it with
/// every window. A model asking what is on rarely does, and it can be most of the response: it
/// repeats every overridden occurrence's description, for the whole life of the series, whatever
/// the window.
#[derive(Serialize)]
struct ImportedEventsOutput<'a> {
    calendars: &'a [crate::v2::CalendarReport],
    events: &'a [crate::ical::ImportedEvent],
    #[serde(skip_serializing_if = "Option::is_none")]
    series: Option<&'a std::collections::BTreeMap<String, crate::ical::SeriesDefinition>>,
    truncated: bool,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    configuration_errors: &'a [String],
}

impl<'a> ImportedEventsOutput<'a> {
    fn of(response: &'a crate::v2::ImportedEventsResponse, include_series: bool) -> Self {
        // Taken apart whole, so that a field the endpoint gains fails to build here rather than
        // being left out of the tool without anyone deciding it should be.
        let crate::v2::ImportedEventsResponse { calendars, events, series, truncated, configuration_errors } =
            response;
        Self {
            calendars,
            events,
            series: include_series.then_some(series),
            truncated: *truncated,
            configuration_errors,
        }
    }
}

pub async fn list_imported_events(
    state: &AppState,
    args: ImportedEventsArgs,
) -> Result<CallToolResult, ErrorData> {
    let (from, to) = match crate::ical::parse_window(&args.start, &args.end) {
        Ok(window) => window,
        Err(e) => return Ok(tool_error(format!("{e:#}"))),
    };

    match crate::v2::imported_events(state, from, to).await {
        Ok(response) => json_result(&ImportedEventsOutput::of(&response, args.include_series.unwrap_or(false))),
        Err(e) => {
            tracing::error!("MCP list_imported_events failed: {:?}", e);
            Ok(tool_error(format!(
                "The subscribed calendars could not be read: {e:#}",
            )))
        },
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AgendaArgs {
    /// The first day of the window, `YYYY-MM-DD`.
    pub start: String,
    /// The last day of the window, `YYYY-MM-DD`, included.
    pub end: String,
    /// The IANA zone the days are taken in and every time is given in, such as `Asia/Tokyo`.
    /// Defaults to moried's own. It changes how a time is written, never which moment it is: one
    /// a note writes without an offset is read in moried's zone whatever this says, as update_event
    /// reads it. A whole day is its own date in any zone.
    #[serde(default)]
    pub tz: Option<String>,
    /// Also return each imported event's description, as `note`, its link, as `url`, and its
    /// `uid` and `recurrence_id`. Off unless asked for: the descriptions are mostly meeting
    /// invitations, often in HTML.
    #[serde(default)]
    pub details: Option<bool>,
}

/// The longest window one call covers, which bounds what a call can make moried expand.
const MAX_AGENDA_DAYS: i64 = 366;

#[derive(Serialize)]
struct AgendaItem {
    start: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    end: Option<String>,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    location: Option<String>,
    #[serde(flatten)]
    source: AgendaSource,
}

#[derive(Serialize)]
#[serde(tag = "source", rename_all = "snake_case")]
enum AgendaSource {
    Note {
        path: String,
        event: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        category: Option<String>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        finished: bool,
    },
    Imported {
        calendar: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        calendar_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        uid: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        recurrence_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        url: Option<String>,
    },
    Task {
        path: String,
        field: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        status: Option<String>,
    },
}

#[derive(Serialize)]
struct AgendaCalendar {
    id: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
struct AgendaOutput {
    commit: String,
    window: (String, String),
    tz: String,
    items: Vec<AgendaItem>,
    calendars: Vec<AgendaCalendar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    calendars_error: Option<String>,
    /// The subscriptions left out because they could not be read, which `calendars` does not name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    configuration_errors: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

/// A start or an end as the agenda gives it: a bare date for a whole day, and otherwise the
/// instant with the view's offset, as every datetime in the notes is written.
fn agenda_time(start: crate::note_events::Start, view: &crate::agenda::View) -> String {
    match start {
        crate::note_events::Start::Date(date) => date.to_string(),
        time => view.begins(time).with_timezone(&view.zone).format("%Y-%m-%d %H:%M:%S%:z").to_string(),
    }
}

pub async fn list_agenda(state: &AppState, args: AgendaArgs) -> Result<CallToolResult, ErrorData> {
    // Four digits of year, as the message says: `chrono` also reads `-262143-01-01`, so near the
    // first day it holds that looking a month back from it overflows.
    let day = |text: &str| {
        Some(text.trim())
            .filter(|text| text.len() == 10)
            .and_then(|text| chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").ok())
    };
    let (Some(from), Some(to)) = (day(&args.start), day(&args.end)) else {
        return Ok(tool_error("start and end must both be dates, as YYYY-MM-DD."));
    };
    if to < from {
        return Ok(tool_error("The window ends before it starts."));
    }
    if (to - from).num_days() >= MAX_AGENDA_DAYS {
        return Ok(tool_error(format!("A window covers at most {MAX_AGENDA_DAYS} days; ask for less.")));
    }
    let view = match view_of(args.tz.as_deref()) {
        Ok(view) => view,
        Err(message) => return Ok(tool_error(message)),
    };

    let agenda = match crate::agenda::agenda(state, from, to, &view).await {
        Ok(agenda) => agenda,
        Err(e) => {
            tracing::error!("MCP list_agenda could not read the listing: {:?}", e);
            return Err(ErrorData::internal_error("the note listing could not be read".to_owned(), None));
        },
    };

    let names: std::collections::HashMap<&str, &str> =
        agenda.calendars.iter().map(|calendar| (calendar.id.as_str(), calendar.name.as_str())).collect();
    let items = agenda
        .items
        .iter()
        .map(|item| AgendaItem {
            start: agenda_time(item.start, &view),
            end: item.end.map(|end| agenda_time(end, &view)),
            name: item.name.clone(),
            location: item.location.clone(),
            source: match &item.source {
                crate::agenda::Source::Note { path, event, category, finished } => AgendaSource::Note {
                    path: path.clone(),
                    event: event.clone(),
                    category: category.clone(),
                    finished: *finished,
                },
                crate::agenda::Source::Imported { calendar, uid, recurrence_id, note, url } => {
                    let details = args.details.unwrap_or(false);
                    let detail = |value: &Option<String>| value.clone().filter(|_| details);
                    AgendaSource::Imported {
                        calendar: calendar.clone(),
                        calendar_name: names.get(calendar.as_str()).map(|name| (*name).to_owned()),
                        uid: details.then(|| uid.clone()),
                        recurrence_id: details.then(|| recurrence_id.clone()),
                        note: detail(note),
                        url: detail(url),
                    }
                },
                crate::agenda::Source::Task { path, field, status } => AgendaSource::Task {
                    path: path.clone(),
                    field: field.key(),
                    status: status.clone(),
                },
            },
        })
        .collect();

    json_result(&AgendaOutput {
        commit: agenda.commit.to_string(),
        window: (from.to_string(), to.to_string()),
        tz: view.zone.name().to_owned(),
        items,
        calendars: agenda
            .calendars
            .iter()
            .map(|calendar| AgendaCalendar {
                id: calendar.id.clone(),
                name: calendar.name.clone(),
                description: calendar.description.clone(),
                error: calendar.error.clone(),
            })
            .collect(),
        calendars_error: agenda.calendars_error,
        configuration_errors: agenda.configuration_errors,
        truncated: agenda.truncated,
    })
}

// ---------------------------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------------------------

/// Legacy YAML held together by anchors and aliases (`&a1` / `*a1`), which a naive
/// parse-and-serialize round-trip silently expands into independent copies. Nothing here writes it;
/// it is readable through `read_note` like any other file.
const READ_ONLY_PATHS: [&str; 1] = [".mory/tasks-v1.yaml"];

/// Check a path a tool was asked to touch, and return it in its canonical spelling.
///
/// Traversal is refused rather than normalised away: a caller that wrote `../` meant something,
/// and quietly writing somewhere else would be worse than saying no.
pub fn safe_path(path: &str) -> Result<String, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("A path is required.".to_owned());
    }
    if path.starts_with('/') {
        return Err(format!(
            "{path:?} is absolute. Paths are relative to the repository root.",
        ));
    }
    if path.contains('\\') {
        return Err(format!("{path:?} must use / as its separator."));
    }
    for component in path.split('/') {
        if component.is_empty() {
            return Err(format!("{path:?} has an empty path component."));
        }
        if component == "." || component == ".." {
            return Err(format!("{path:?} must not contain . or .. components."));
        }
    }
    if path.contains('\0') {
        return Err(format!("{path:?} contains a null byte."));
    }
    if READ_ONLY_PATHS.contains(&path) {
        return Err(format!(
            "{path:?} is read-only through MCP. It is legacy YAML using anchors and aliases \
             that a rewrite would silently expand into independent copies.",
        ));
    }
    Ok(path.to_owned())
}

/// `safe_path`, plus the naming rules for a path content is about to *land* on.
///
/// Only destinations are held to this. A file already named outside the convention has already
/// broken the task tree, and the tools that would repair it -- renaming it to a conforming name,
/// or deleting it -- must not be the ones refused.
pub fn writable_path(path: &str) -> Result<String, String> {
    let path = safe_path(path)?;
    if let Some(rest) = path.strip_prefix(TASKS_DIR) {
        check_tree_naming(rest)?;
    }
    Ok(path)
}

/// What `create_note` and `update_note` answer with: a `WriteOutput`, and the version of the note
/// they left, for the next `update_note` of it to name without reading it back first.
#[derive(Debug, Serialize)]
struct NoteWritten {
    path: String,
    commit: String,
    message: String,
    version: String,
    /// The note as written, where moried wrote other than it was sent: with the `created_at` it
    /// gives a new note, or the one the note had put back. What the next update_note replaces.
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
}

impl NoteWritten {
    /// From what the commit holds, as `AppState::written` reads it: the blob's ID is what
    /// `read_note` gives as a note's version, and the content is not always what was `sent`.
    fn new(path: String, commit: git2::Oid, message: String, sent: &str, (version, written): (git2::Oid, Vec<u8>)) -> Self {
        let content = String::from_utf8(written).ok().filter(|written| written != sent);
        Self { path, commit: commit.to_string(), message, version: version.to_string(), content }
    }

    /// The answer for the save that made `commit`.
    fn of(state: &AppState, path: String, commit: git2::Oid, message: String, sent: &str) -> Result<CallToolResult, ErrorData> {
        let written = state.written(commit, &path)
            .map_err(|error| ErrorData::internal_error(error.to_string(), None))?;
        json_result(&Self::new(path, commit, message, sent, written))
    }
}

#[derive(Debug, Serialize)]
pub struct WriteOutput {
    pub path: String,
    /// The commit this write made, so a caller can point at it afterwards.
    pub commit: String,
    pub message: String,
}

/// A note's text at HEAD, or `None` when there is no such file.
///
/// Non-UTF-8 is an `Err`, not a `None`: it is a real failure of an operation that named an
/// existing path, and the difference matters to the caller.
pub async fn note_text(state: &AppState, path: &str) -> Result<Option<String>, ErrorData> {
    Ok(note_to_edit(state, path).await?.map(|(text, _)| text))
}

/// A note's text, with the blob it was read from in the form `AppState::save_note_checked` takes,
/// so that a write made from it is refused if the note changed in between.
pub async fn note_to_edit(state: &AppState, path: &str) -> Result<Option<(String, String)>, ErrorData> {
    let Some((oid, bytes)) = crate::find_entry_blob(state, path).await else {
        return Ok(None);
    };
    String::from_utf8(bytes)
        .map(|text| Some((text, format!("\"{oid}\""))))
        .map_err(|_| ErrorData::invalid_params(format!("{path} is not UTF-8 text"), None))
}

/// What an edit made in place answers with: a `WriteOutput`, and the version of the note it left,
/// for the next change to name, as the web app's saves and task changes answer with theirs
/// (`task_changes::Written`). The text is left out: a task or event tool changes only what it
/// names, and `read_note` gives the rest, with the version `update_note` takes.
#[derive(Debug, Serialize)]
pub struct EditWritten {
    #[serde(flatten)]
    pub written: WriteOutput,
    /// The note's version after the change, spelt as `read_note` gives one.
    pub version: String,
}

/// Commit an edited note and report where it landed, with the version it left (`EditWritten`):
/// only if the note is still the blob `expected` names (or still `absent`), so that a save the
/// web app made after the tool read the note is not overwritten by an edit of the version before
/// it.
pub async fn write_note(
    state: &AppState,
    path: &str,
    content: &str,
    message: &str,
    expected: &str,
) -> Result<CallToolResult, ErrorData> {
    match state.save_note_checked(path, content.as_bytes(), message, expected).await {
        Ok(Some(commit)) => {
            let (version, _) = state.written(commit, path)
                .map_err(|error| ErrorData::internal_error(error.to_string(), None))?;
            json_result(&EditWritten {
                written: WriteOutput { path: path.to_owned(), commit: commit.to_string(), message: message.to_owned() },
                version: version.to_string(),
            })
        },
        Ok(None) => Ok(tool_error(format!(
            "{path:?} changed while this edit was being made, so nothing was committed. Make the \
             call again to apply it to the note as it is now.",
        ))),
        Err(e) => {
            tracing::error!("MCP could not write {}: {:?}", path, e);
            Ok(tool_error(format!("{path:?} could not be written: {e:#}")))
        },
    }
}

/// Why `create_note` does not make the file at `path`, if another tool is the one to: a note
/// under `.tasks/` is a task, which has a shape a note written free-hand is not held to, so only
/// `create_task`, which checks every value of one, makes it. `update_note` still replaces a task
/// whole: it is the way to mend one the task tools refuse to edit.
///
/// The save would refuse it as well (`task_moves::saving`), which decides it here too. This says
/// so before anything is read, and in a model's terms: it can pass its `path` to `create_task`.
pub fn made_by_another_tool(path: &str) -> Option<String> {
    crate::task_moves::saving(path).is_err().then(|| format!(
        "{path:?} is in the task tree, so a note there is a task. Make one with create_task, \
         which takes its title, body, tags, status, dates and the rest as arguments and checks \
         each. It names the file itself, at the top of the tree; to put the task under another, \
         pass it a `path` as it describes one.",
    ))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UploadFileArgs {
    /// Where the file goes, from the repository's root, with its extension: `figures/plot.png`.
    pub path: String,
    /// The file's bytes in base64 (RFC 4648, the standard alphabet), all of them, exactly.
    pub content_base64: String,
    /// The commit message.
    pub message: String,
}

#[derive(Debug, Serialize)]
struct FileUploaded {
    path: String,
    /// `None` when the repository already held this file there, so nothing was committed.
    #[serde(skip_serializing_if = "Option::is_none")]
    commit: Option<String>,
    message: String,
    bytes: usize,
    /// How a note names the file, wherever the note is.
    link: String,
}

/// Puts a file that is not a note in the repository, committed as the web app's upload commits
/// one (`AppState::save_files`): only where nothing is, and never over something else.
pub async fn upload_file(
    state: &AppState,
    args: UploadFileArgs,
) -> Result<CallToolResult, ErrorData> {
    let path = match safe_path(&args.path) {
        Ok(path) => path,
        Err(message) => return Ok(tool_error(message)),
    };
    if let Some(why) = crate::uploads::misplaced(&path) {
        return Ok(tool_error(why));
    }
    let bytes = match crate::uploads::decode(&args.content_base64) {
        Ok(bytes) => bytes,
        Err(why) => return Ok(tool_error(format!("{why} Nothing was written."))),
    };
    if let Err(why) = crate::uploads::check(&path, &bytes) {
        return Ok(tool_error(why));
    }
    let files = [(path.clone().into_bytes(), bytes)];
    let (commit, outcomes) = match state.save_files(&files, Some(&args.message)).await {
        Ok(saved) => saved,
        Err(e) => {
            tracing::error!("MCP upload_file failed for {}: {:?}", path, e);
            return Ok(tool_error(format!("{path:?} could not be written: {e:#}")));
        },
    };
    match outcomes.first() {
        // The reason says what to do instead, which is not the same for every refusal.
        Some(crate::models::Uploaded::Refused(why)) => Ok(tool_error(format!("Nothing was written: {why}"))),
        Some(outcome) => json_result(&FileUploaded {
            link: crate::uploads::link_of(&path),
            path,
            commit: commit.map(|commit| commit.to_string()),
            message: match outcome {
                crate::models::Uploaded::Written => args.message,
                _ => "The repository already held this file there, so nothing was committed.".to_owned(),
            },
            bytes: files[0].1.len(),
        }),
        None => Err(ErrorData::internal_error("the upload reported nothing".to_owned(), None)),
    }
}

/// Where `create_note` writes a new note: the path asked for, held to the rules for a destination,
/// else `<uuid>.md` at the root.
fn new_note_path(path: Option<&str>) -> Result<String, String> {
    // UUIDv4, as the web app's `crypto.randomUUID()` names a new note.
    let Some(path) = path else {
        return Ok(format!("{}.md", uuid::Uuid::new_v4()));
    };
    // Before the naming rules of the task tree, which a note there would only be told to follow
    // to be refused on its next call.
    if let Some(why) = made_by_another_tool(&safe_path(path)?) {
        return Err(why);
    }
    writable_path(path)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CreateNoteArgs {
    /// The full Markdown source, YAML frontmatter included.
    pub content: String,
    /// The commit message. Say what changed and why.
    pub message: String,
    /// Where to put it. Omit for `<uuid>.md` at the repository root, which is what the web app
    /// does. A path under `.tasks/` is refused: a note there is a task, which create_task makes.
    #[serde(default)]
    pub path: Option<String>,
}

/// Refuse a note declaring a table by a schema not read whole: its table would look made, and take
/// no value in the fields left out. `update_note` writes one, as it does whatever it is given.
fn check_table(path: &str, content: &str) -> Result<(), String> {
    let (metadata, _, _) = crate::extract_listing(content.as_bytes(), "text/markdown");
    let problems = crate::tables::schema_of(path, metadata.as_ref()).map_or_else(Vec::new, |schema| schema.problems);
    if problems.is_empty() || !path.ends_with(".md") {
        return Ok(());
    }
    Err(format!("The table {path} declares would not be read whole, so nothing was written. {}", problems.join(" ")))
}

pub async fn create_note(
    state: &AppState,
    args: CreateNoteArgs,
) -> Result<CallToolResult, ErrorData> {
    let path = match new_note_path(args.path.as_deref()) {
        Ok(path) => path,
        Err(message) => return Ok(tool_error(message)),
    };

    // Creating over an existing note would be a silent overwrite; update_note is the tool that
    // says it is replacing something.
    if crate::find_entry_blob(state, &path).await.is_some() {
        return Ok(tool_error(format!(
            "{path:?} already exists. Use update_note to replace its content.",
        )));
    }

    if let Err(message) = check_settings(&path, &args.content).and_then(|()| check_table(&path, &args.content)) {
        return Ok(tool_error(message));
    }
    // moried gives a note its `created_at` as it commits one, and refuses a note that brings its
    // own: `creation::held`, which every save goes through.
    match state.save_note_checked(&path, args.content.as_bytes(), &args.message, "absent").await {
        Ok(Some(commit)) => NoteWritten::of(state, path, commit, args.message, &args.content),
        Ok(None) => Ok(tool_error(format!(
            "{path:?} was created while this call was being made. Use update_note to replace its \
             content.",
        ))),
        Err(e) if e.downcast_ref::<crate::creation::Refused>().is_some() => Ok(tool_error(e.to_string())),
        Err(e) => {
            tracing::error!("MCP create_note failed for {}: {:?}", path, e);
            Ok(tool_error(format!("{path:?} could not be written: {e:#}")))
        },
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdateNoteArgs {
    /// The exact repository path of the note to replace.
    pub path: String,
    /// The full Markdown source that replaces it, frontmatter included. This is not a patch:
    /// read the note first and send back the whole file.
    pub content: String,
    /// The `version` read_note gave with the content this replaces, or the one create_note or
    /// update_note gave when it last wrote the note. A note that has changed since is not
    /// replaced.
    pub version: String,
    /// The commit message. Say what changed and why.
    pub message: String,
}

pub async fn update_note(
    state: &AppState,
    args: UpdateNoteArgs,
) -> Result<CallToolResult, ErrorData> {
    // `safe_path`, not `writable_path`: the name is already whatever it is, and refusing to edit
    // the content of a badly-named note would help nobody.
    let path = match safe_path(&args.path) {
        Ok(path) => path,
        Err(message) => return Ok(tool_error(message)),
    };
    let Some((_, current)) = crate::find_entry_blob(state, &path).await else {
        return Ok(tool_error(format!(
            "No file at {path:?}. Use create_note to make one, or search_notes to find the path.",
        )));
    };
    if let Err(message) = check_read_whole(&path, &current) {
        return Ok(tool_error(message));
    }
    if let Err(message) = check_settings(&path, &args.content) {
        return Ok(tool_error(message));
    }

    // A note whose frontmatter does not read would be written as it is, as the web app's editor
    // may leave one: sent by a model, it is a mistake to say rather than a draft to keep.
    if crate::creation::applies(&path) {
        if let Some(why) = crate::creation::fault(&args.content) {
            return Ok(tool_error(format!("{path:?} was not written: {why}.")));
        }
    }

    // Only over the version the caller read. This replaces the whole file, so over any other it
    // would take back whatever had been saved since -- in the web app, by another tool -- without
    // either side being told.
    let expected = match version_to_replace(&path, &args.version) {
        Ok(expected) => expected,
        Err(message) => return Ok(tool_error(message)),
    };
    match state.save_note_checked(&path, args.content.as_bytes(), &args.message, &expected).await {
        Ok(Some(commit)) => NoteWritten::of(state, path, commit, args.message, &args.content),
        Ok(None) => Ok(tool_error(format!(
            "{path:?} is not at that version: it has changed since it was read, or the version \
             is not one read_note gave for it. Nothing was written. Read it again with read_note, \
             make the change to what it holds now, and send that with the version read_note \
             gives.",
        ))),
        Err(e) if e.downcast_ref::<crate::creation::Refused>().is_some() => Ok(tool_error(e.to_string())),
        Err(e) => {
            tracing::error!("MCP update_note failed for {}: {:?}", path, e);
            Ok(tool_error(format!("{path:?} could not be written: {e:#}")))
        },
    }
}

/// The version update_note replaces the note at `path` over, as the checked save takes it: the
/// blob's ID, however it is spelt, and never the `absent` a save of a new file names. A blank one
/// names none, and is refused as the task and event tools refuse one, rather than as a version
/// the note has left.
fn version_to_replace(path: &str, version: &str) -> Result<String, String> {
    crate::models::version_named(version).ok_or_else(|| format!(
        "{path:?} was not replaced: name the `version` read_note gave for it, so that a change \
         made there since, in the web app or by another tool, is not undone unseen. Read it with \
         read_note and pass that version. Nothing was written.",
    ))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeleteNoteArgs {
    /// The exact repository path of the note to delete.
    pub path: String,
    /// The `version` read_note gave for the note, if you read it: one changed since is then
    /// left, rather than deleted with a change you have not seen.
    pub version: Option<String>,
    /// The commit message. Say why it went.
    pub message: String,
}

pub async fn delete_note(
    state: &AppState,
    args: DeleteNoteArgs,
) -> Result<CallToolResult, ErrorData> {
    // Deleting a file named outside the convention is one of the two ways to repair a broken
    // task tree, so the naming rules must not stand in its way.
    let path = match safe_path(&args.path) {
        Ok(path) => path,
        Err(message) => return Ok(tool_error(message)),
    };

    // As given: the deletion reads it as every door does, and a blank one names no version the
    // note is at, rather than none, which would delete it unchecked.
    match state.delete_note(&path, &args.message, args.version.as_deref()).await {
        Ok(Some(commit)) => json_result(&WriteOutput {
            path,
            commit: commit.to_string(),
            message: args.message,
        }),
        Ok(None) => Ok(tool_error(format!("No file at {path:?}, so nothing was deleted."))),
        Err(e) if e.downcast_ref::<crate::models::Stale>().is_some() => Ok(tool_error(format!(
            "{path:?} is not at that version: it has changed since it was read, or the version \
             is not one read_note gave for it. Nothing was deleted. Read it again with read_note, \
             and delete it with the version that gives if it should still go.",
        ))),
        Err(e) if e.downcast_ref::<crate::note_moves::Refused>().is_some() => Ok(tool_error(e.to_string())),
        Err(e) => {
            tracing::error!("MCP delete_note failed for {}: {:?}", path, e);
            Ok(tool_error(format!("{path:?} could not be deleted: {e:#}")))
        },
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RenameNoteArgs {
    /// The repository path of the file to rename.
    pub path: String,
    /// Its new name, with its extension, in the directory it is in: a name alone, without a
    /// slash (`scheme.md`). A task keeps the UUID its file name ends with, so renaming one means
    /// changing only the readable prefix before it.
    pub name: String,
    /// The commit message. Omit for "Rename <from> to <to>" with the files that went with it
    /// listed below, which is what the web app writes.
    #[serde(default)]
    pub message: Option<String>,
}

/// The web app's Rename, through the function it calls: one plan, one commit, whichever asks.
pub async fn rename_note(
    state: &AppState,
    args: RenameNoteArgs,
) -> Result<CallToolResult, ErrorData> {
    // The source is only checked for safety -- renaming a badly-named task into a conforming
    // name is the other way to mend the tree -- but it is still checked, because renaming a
    // read-only file away removes it just as surely as deleting it. What a new name may be, in
    // `.tasks/` and as the calendar settings too, is decided where the web app's Rename has it
    // decided (`note_moves::rename`, `commit_rename_in_place`); only what is read-only is MCP's.
    let from = match safe_path(&args.path) {
        Ok(from) => from,
        Err(message) => return Ok(tool_error(message)),
    };
    let to = match crate::note_moves::renamed(&from, &args.name) {
        Ok(to) => to,
        Err(refused) => return Ok(tool_error(refused.0)),
    };
    if let Err(message) = safe_path(&to) {
        return Ok(tool_error(message));
    }
    if from == to {
        return Ok(tool_error(format!("{from:?} is named so already.")));
    }

    match state.rename_in_place(&from, &args.name, args.message.as_deref(), false).await {
        Ok(Some(crate::models::NoteMoved { renames, commit: Some(commit), message })) => {
            json_result(&MoveNoteOutput {
                path: to,
                renames: renames.into_iter().map(|(from, to)| MovedFile { from, to }).collect(),
                commit: commit.to_string(),
                message: message.unwrap_or_default(),
            })
        },
        Ok(Some(_)) => Ok(tool_error(format!("{from:?} is named so already."))),
        Ok(None) => Ok(tool_error(format!("No file at {from:?}, so nothing was renamed."))),
        Err(e) if e.downcast_ref::<crate::creation::Refused>().is_some()
            || e.downcast_ref::<crate::note_moves::Refused>().is_some()
            || e.downcast_ref::<crate::models::PathConflict>().is_some()
            || e.downcast_ref::<crate::models::BadPath>().is_some() =>
        {
            tracing::info!("MCP rename_note refused {} -> {}: {:#}", from, to, e);
            Ok(tool_error(format!("{from:?} was not renamed: {e}")))
        },
        Err(e) => {
            tracing::error!("MCP rename_note failed for {} -> {}: {:?}", from, to, e);
            Ok(tool_error(format!("{from:?} could not be renamed: {e:#}")))
        },
    }
}

// A key either move tool does not take is refused: `folder` given to move_task, or a destination
// under another name, would otherwise be read as none, which is the top.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveNoteArgs {
    /// The repository path of the note to move.
    pub path: String,
    /// The repository path of the note to put it under (`ideas.md` puts it in `ideas/`). Omit
    /// it, and `folder`, to put the note at the top level.
    #[serde(default)]
    pub parent: Option<String>,
    /// The folder to put it in instead, as a repository path (`archive/2026`): one no note
    /// covers, or one nothing is in yet, which the move makes. Not with `parent`.
    #[serde(default)]
    pub folder: Option<String>,
    /// The commit message. Omit for "Move <from> to <to>" with the files that went with it listed
    /// below, which is what the web app writes.
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveTaskArgs {
    /// The repository path of the task to move.
    pub path: String,
    /// The repository path of the task to put it under. Omit, or give null, to put it at the
    /// top of the task tree.
    #[serde(default)]
    pub parent: Option<String>,
    /// The commit message. Omit for "Move <from> to <to>" with the files that went with it listed
    /// below, which is what the web app writes.
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MovedFile {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MoveNoteOutput {
    /// Where the note is now.
    pub path: String,
    /// Every file the move renamed, the note first and then the files under it.
    pub renames: Vec<MovedFile>,
    pub commit: String,
    pub message: String,
}

/// The web app's Move, through the function it calls: one plan, one commit, whichever asks.
pub async fn move_note(
    state: &AppState,
    args: MoveNoteArgs,
) -> Result<CallToolResult, ErrorData> {
    let folder = match (&args.parent, args.folder.as_deref()) {
        (Some(_), Some(_)) => {
            return Ok(tool_error("Give the note to put it under, or the folder to put it in, not both."));
        },
        // Not `safe_path`, which takes no folder: `note_moves::plan` holds a folder to the note
        // tree's, as it does the web app's Move, and the commit to a path Git takes.
        (_, folder) => folder,
    };
    let to = Place { parent: args.parent, folder: folder.map(str::to_owned) };
    move_in_tree(state, crate::models::Tree::Notes, args.path, to, args.message).await
}

/// The task tree's move, as `move_note` is the note tree's.
pub async fn move_task(
    state: &AppState,
    args: MoveTaskArgs,
) -> Result<CallToolResult, ErrorData> {
    let to = Place { parent: args.parent, folder: None };
    move_in_tree(state, crate::models::Tree::Tasks, args.path, to, args.message).await
}

/// Where a move tool was asked to put a file: under `parent`, into `folder`, or at the top for
/// neither.
struct Place {
    parent: Option<String>,
    folder: Option<String>,
}

async fn move_in_tree(
    state: &AppState,
    tree: crate::models::Tree,
    path: String,
    to: Place,
    message: Option<String>,
) -> Result<CallToolResult, ErrorData> {
    use crate::note_moves::Destination;
    let path = match safe_path(&path) {
        Ok(path) => path,
        Err(message) => return Ok(tool_error(message)),
    };
    let parent = match to.parent.as_deref().map(safe_path).transpose() {
        Ok(parent) => parent,
        Err(message) => return Ok(tool_error(message)),
    };
    let destination = match (&parent, &to.folder) {
        (Some(parent), _) => Destination::Under(parent),
        (None, folder) => Destination::Into(folder.as_deref().unwrap_or("")),
    };
    let top = match tree {
        crate::models::Tree::Notes => "a top-level note",
        crate::models::Tree::Tasks => "at the top of the task tree",
    };
    match state.move_in_tree(tree, &path, destination, message.as_deref(), false).await {
        Ok(Some(crate::models::NoteMoved { renames, commit: Some(commit), message })) => {
            json_result(&MoveNoteOutput {
                path: renames.first().map(|(_, to)| to.clone()).unwrap_or(path),
                renames: renames.into_iter().map(|(from, to)| MovedFile { from, to }).collect(),
                commit: commit.to_string(),
                message: message.unwrap_or_default(),
            })
        },
        Ok(Some(_)) => Ok(tool_error(match destination {
            Destination::Under(parent) => format!("{path:?} is already under {parent:?}, so nothing was moved."),
            Destination::Into(folder) if !folder.trim().trim_matches('/').is_empty() => {
                format!("{path:?} is already in {:?}, so nothing was moved.", folder.trim())
            },
            Destination::Into(_) => format!("{path:?} is already {top}, so nothing was moved."),
        })),
        Ok(None) => Ok(tool_error(format!("No file at {path:?}, so nothing was moved."))),
        Err(e) if e.downcast_ref::<crate::note_moves::Refused>().is_some()
            || e.downcast_ref::<crate::models::PathConflict>().is_some()
            || e.downcast_ref::<crate::models::BadPath>().is_some() =>
        {
            Ok(tool_error(format!("{path:?} was not moved: {e}")))
        },
        Err(e) => {
            tracing::error!("MCP move failed for {} to {:?}: {:?}", path, destination, e);
            Ok(tool_error(format!("{path:?} could not be moved: {e:#}")))
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A note under `.tasks/` is made with create_task, whatever it is named: told first how to
    /// name it, a model renames it, calls again and only then hears to use another tool.
    #[test]
    fn a_note_under_tasks_is_sent_to_create_task_whatever_its_name() {
        for path in [".tasks/report.md", ".tasks/notes/a.md", ".tasks/00000001-0000-4000-8000-000000000000.md"] {
            let refused = new_note_path(Some(path)).unwrap_err();
            assert!(refused.contains("create_task"), "{path}: {refused}");
        }
        assert_eq!(new_note_path(Some(" ideas/draft.md ")), Ok("ideas/draft.md".to_owned()));
        assert!(new_note_path(Some("../a.md")).is_err());
        assert!(new_note_path(None).unwrap().ends_with(".md"));
    }

    #[test]
    fn a_task_is_not_made_as_a_note() {
        assert_eq!(made_by_another_tool("ideas/draft.md"), None);
        assert_eq!(made_by_another_tool(".events/x.md"), None);
        assert_eq!(made_by_another_tool(".tasksx.md"), None);
        for task in [".tasks/00000001-0000-4000-8000-000000000000.md", ".tasks/00000001-0000-4000-8000-000000000000/report-00000002-0000-4000-8000-000000000000.md"] {
            assert!(made_by_another_tool(task).is_some_and(|why| why.contains("create_task")), "{task}");
        }
    }

    /// update_note names the version it replaces as every door reads one, and refuses a blank one
    /// as naming none, as the task and event tools do, rather than as a version the note has left.
    /// `absent`, which a save of a new file names, is a version no note is at.
    #[test]
    fn update_note_replaces_only_a_version_it_is_named() {
        let blob = "ce013625030ba8dba906f756967f9e9ca394464a";
        for given in [blob.to_owned(), format!("W/\"{}\"", blob.to_ascii_uppercase())] {
            assert_eq!(version_to_replace("a.md", &given), Ok(format!("\"{blob}\"")), "{given:?}");
        }
        for blank in ["", "  ", "\"\""] {
            let refused = version_to_replace("a.md", blank).expect_err("a blank version names none");
            assert!(refused.contains("name the `version` read_note gave"), "{refused}");
        }
        assert_ne!(version_to_replace("a.md", "absent").as_deref(), Ok("absent"));
    }

    /// A write answers with the version of what it wrote, and with the text only where that is
    /// not the text it was sent.
    #[test]
    fn a_written_note_names_the_version_it_left() {
        let commit = git2::Oid::ZERO_SHA1;
        let blob = |text: &str| git2::Oid::hash_object(git2::ObjectType::Blob, text.as_bytes()).unwrap();
        let answer = |sent: &str, written: &str| serde_json::to_value(
            NoteWritten::new("note.md".to_owned(), commit, "Add".to_owned(), sent, (blob(written), written.as_bytes().to_vec())),
        ).unwrap();

        let same = answer("hello\n", "hello\n");
        assert_eq!(same["version"], "ce013625030ba8dba906f756967f9e9ca394464a");
        assert_eq!(same.get("content"), None);

        let stamped = "---\ncreated_at: 2026-10-04 14:05:12+09:00\n---\n\nhello\n";
        let other = answer("hello\n", stamped);
        assert_eq!(other["version"], blob(stamped).to_string());
        assert_eq!(other["content"], stamped);
    }

    /// A task or event tool's change answers with the version it left beside what any write
    /// answers with, spelt as read_note spells one, for the next change to name.
    #[test]
    fn an_edit_names_the_version_it_left() {
        let answer = serde_json::to_value(EditWritten {
            written: WriteOutput { path: "t.md".to_owned(), commit: "c0".to_owned(), message: "Done".to_owned() },
            version: "ce013625030ba8dba906f756967f9e9ca394464a".to_owned(),
        }).unwrap();
        assert_eq!(answer, serde_json::json!({
            "path": "t.md",
            "commit": "c0",
            "message": "Done",
            "version": "ce013625030ba8dba906f756967f9e9ca394464a",
        }));
        assert_eq!(answer["version"].as_str().and_then(crate::models::version_named).as_deref(), Some("\"ce013625030ba8dba906f756967f9e9ca394464a\""));
    }

    fn yaml(text: &str) -> serde_yaml::Value {
        serde_yaml::from_str(text).expect("the fixture should be YAML")
    }

    /// What `list_events` hands over of `.mory/calendars.yaml`: each block as the file declares it,
    /// and `{}` where it does not, with the reason only when the file could not be read.
    #[test]
    fn the_calendar_configuration_is_handed_over_as_declared() {
        let json = |text: &str| -> serde_json::Value { serde_json::from_str(text).unwrap() };
        let parsed = |text: &str| crate::v2::parse_calendar_config(text);

        let configured = "categories: { meeting: { color: red } }\nalarms: { timed: [-10m] }\n";
        assert_eq!(
            config_blocks(parsed(configured)),
            (json(r#"{ "meeting": { "color": "red" } }"#), json(r#"{ "timed": ["-10m"] }"#), None),
        );
        // A file, or a block, that says nothing is `{}` and no reason: it was read.
        let nothing = (json("{}"), json("{}"), None);
        assert_eq!(config_blocks(parsed("")), nothing);
        assert_eq!(config_blocks(parsed("calendars: []\n")), nothing);
        // So is one that is not a mapping, as the web app draws nothing from it either.
        assert_eq!(config_blocks(parsed("categories: [meeting]\nalarms: soon\n")), nothing);
        // Only a file that could not be read says why, which `{}` alone would not.
        let unreadable = config_blocks(parsed("categories: [unclosed"));
        assert_eq!(unreadable.0, json("{}"));
        assert_eq!(unreadable.1, json("{}"));
        assert!(unreadable.2.as_deref().is_some_and(|reason| reason.contains("not valid YAML")), "{unreadable:?}");
    }

    /// A write of the calendar settings is refused when it holds a value a reader leaves out,
    /// naming where, and a file read whole is written; any other path is not looked at.
    #[test]
    fn calendar_settings_are_written_only_as_they_are_read() {
        let path = ".mory/calendars.yaml";
        assert!(check_settings(path, "calendars:\n    - id: work\n      url: https://example.invalid/w.ics\n").is_ok());
        assert!(check_settings(path, "").is_ok());
        let refused = check_settings(path, "calendars:\n    - id: work\n      url: https://example.invalid/w.ics\n      enabled: off\n")
            .expect_err("enabled: off is not a flag");
        assert!(refused.contains("- calendars[0]: work: "), "{refused}");
        let refused = check_settings(path, "alarms: { timed: [soon] }\n").expect_err("not an alarm");
        assert!(refused.contains("- alarms.timed: "), "{refused}");
        assert!(check_settings(path, "- id: work\n").is_err());
        assert!(check_settings("notes/calendars.yaml", "- id: work\n").is_ok());
    }

    /// `list_imported_events` is the endpoint's response, `series` only on request, and everything
    /// else whether asked for or not.
    #[test]
    fn imported_series_are_returned_only_on_request() {
        let occurrence = crate::ical::ImportedEvent {
            calendar: "work".to_owned(),
            uid: "standup@example.com".to_owned(),
            recurrence_id: "2026-10-05 09:00:00+09:00".to_owned(),
            name: "Standup".to_owned(),
            start: "2026-10-05 09:00:00+09:00".to_owned(),
            end: None,
            note: None,
            location: None,
            url: None,
        };
        let series = crate::ical::SeriesDefinition {
            name: "Standup".to_owned(),
            start: "2026-04-06 09:00:00+09:00".to_owned(),
            end: None,
            repeat: Some(crate::ical::Repeat { freq: "weekly".to_owned(), ..Default::default() }),
            exclusions: Vec::new(),
            overrides: vec![crate::ical::Override {
                at: "2027-01-04 09:00:00+09:00".to_owned(),
                name: Some("Standup, the first of the year".to_owned()),
                start: None,
                end: None,
                note: Some("A long invitation, repeated whatever the window.".to_owned()),
                location: None,
            }],
            instances: Vec::new(),
            note: None,
            location: None,
            url: None,
            unmapped: std::collections::BTreeMap::new(),
        };
        let response = crate::v2::ImportedEventsResponse {
            calendars: vec![crate::v2::CalendarReport {
                id: "work".to_owned(),
                name: "Work".to_owned(),
                color: None,
                description: Some("The club's practice, and its matches.".to_owned()),
                error: Some("one VEVENT could not be read".to_owned()),
            }],
            events: vec![occurrence],
            series: std::collections::BTreeMap::from([("standup@example.com".to_owned(), series)]),
            truncated: true,
            configuration_errors: vec!["calendars[1]: missing field `url`".to_owned()],
        };
        let endpoint = serde_json::to_value(&response).unwrap();

        let asked = serde_json::to_value(ImportedEventsOutput::of(&response, true)).unwrap();
        assert_eq!(asked, endpoint);

        let mut without_series = endpoint.clone();
        without_series.as_object_mut().unwrap().remove("series");
        let not_asked = serde_json::to_value(ImportedEventsOutput::of(&response, false)).unwrap();
        assert_eq!(not_asked, without_series);
    }

    /// Frontmatter is whatever the file said, so every one of these has to be a shrug rather than
    /// an error that would lose the rest of the listing.
    #[test]
    fn a_malformed_tags_value_reads_as_no_tags() {
        assert_eq!(tags_of(Some(&yaml("tags: [a, b]"))), vec!["a", "b"]);
        assert_eq!(tags_of(Some(&yaml("tags:"))), Vec::<String>::new());
        assert_eq!(tags_of(Some(&yaml("tags: a string"))), Vec::<String>::new());
        assert_eq!(tags_of(Some(&yaml("tags: [1, a, true]"))), vec!["a"]);
        assert_eq!(tags_of(Some(&yaml("other: 1"))), Vec::<String>::new());
        assert_eq!(tags_of(None), Vec::<String>::new());
    }

    #[test]
    fn a_leading_date_is_read_from_every_spelling_an_event_uses() {
        let date = |y, m, d| chrono::NaiveDate::from_ymd_opt(y, m, d);
        assert_eq!(leading_date("2026-03-12"), date(2026, 3, 12));
        assert_eq!(leading_date("2026-03-12 19:00"), date(2026, 3, 12));
        assert_eq!(leading_date("2026-03-12 19:00:00+09:00"), date(2026, 3, 12));
        assert_eq!(leading_date("  2026-03-12T19:00:00Z "), date(2026, 3, 12));

        assert_eq!(leading_date("tomorrow"), None);
        assert_eq!(leading_date("2026-13-01"), None);
        assert_eq!(leading_date("2026-03"), None);
        // Slicing ten bytes must not split a character.
        assert_eq!(leading_date("日本語日本語日本語日本語"), None);
    }

    #[test]
    fn derived_tasks_match_shared_hierarchy_fixtures() {
        let fixtures: serde_json::Value = serde_json::from_str(include_str!("../../../fixtures/urgency/hierarchy.json")).unwrap();
        for fixture in fixtures.as_array().unwrap() {
            let entries = fixture["entries"].as_array().unwrap().iter().map(|item| {
                listed(item["path"].as_str().unwrap(), &serde_yaml::to_string(&item["metadata"]).unwrap())
            }).collect::<Vec<_>>();
            let hierarchy = crate::tasks::TaskHierarchy::new(&entries);
            let now = chrono::DateTime::parse_from_rfc3339("2026-10-04T00:00:00Z").unwrap().with_timezone(&chrono::Utc);
            for expected in fixture["expected"].as_array().unwrap() {
                let index = entries.iter().position(|entry| entry.path.to_string_lossy() == expected["path"].as_str().unwrap()).unwrap();
                let (urgency, progress) = derived_task(index, &entries, &hierarchy, &crate::urgency::Settings::default(), now, chrono_tz::Asia::Tokyo);
                assert_eq!(urgency.level, expected["level"].as_str().unwrap(), "{}", fixture["name"]);
                assert_eq!(progress, expected["progress"].as_f64(), "{}", fixture["name"]);
            }
        }
    }

    /// A note in the task tree is a task by its path, as the web app's tree has it, whether or not
    /// it holds a status; one outside the tree is none.
    #[test]
    fn list_tasks_lists_every_note_in_the_tree() {
        let entries = vec![
            listed(TASK_A, "task: {status: {kind: todo}}"),
            listed(TASK_B, "tags: [work]"),
            listed(".tasks/0b7e8a52-3c4d-4e5f-8a6b-7c8d9e0f1a2c.md", "task: {due_by: 2026-11-20}"),
            listed(".tasks/untitled.md", "task: {status: {kind: todo}}"),
            // An image named for the tree is a node of it in the web app too, listed without
            // metadata.
            crate::models::ListEntry {
                mime_type: "image/png".to_owned(),
                metadata: None,
                title: None,
                binary: true,
                ..listed(".tasks/1b7e8a52-3c4d-4e5f-8a6b-7c8d9e0f1a2c.png", "")
            },
        ];
        let args = |status: Option<&str>| ListTasksArgs { status: status.map(str::to_owned), tag: None, limit: None, offset: None };
        let now = chrono::DateTime::parse_from_rfc3339("2026-10-04T00:00:00Z").unwrap().with_timezone(&chrono::Utc);
        let listed = |status| task_summaries(&entries, &args(status), &crate::urgency::Settings::default(), now, chrono_tz::Asia::Tokyo)
            .into_iter()
            .map(|(_, summary)| (summary.path, summary.task))
            .collect::<Vec<_>>();
        assert_eq!(listed(None), vec![
            (TASK_A.to_owned(), serde_json::json!({"status": {"kind": "todo"}})),
            (TASK_B.to_owned(), serde_json::Value::Null),
            (".tasks/0b7e8a52-3c4d-4e5f-8a6b-7c8d9e0f1a2c.md".to_owned(), serde_json::json!({"due_by": "2026-11-20"})),
            (".tasks/1b7e8a52-3c4d-4e5f-8a6b-7c8d9e0f1a2c.png".to_owned(), serde_json::Value::Null),
        ]);
        assert_eq!(listed(Some("backlog")), vec![]);
        assert_eq!(listed(Some("todo")).len(), 1);
    }

    /// A task is listed with the version the listing gave it, spelt as read_note spells one, so a
    /// change made of what list_tasks showed can name it.
    #[test]
    fn list_tasks_names_the_version_each_task_was_listed_at() {
        let blob = "ce013625030ba8dba906f756967f9e9ca394464a";
        let entries = vec![crate::models::ListEntry {
            version: format!("\"{blob}\""),
            ..listed(TASK_A, "task: {status: {kind: todo}}")
        }];
        let args = ListTasksArgs { status: None, tag: None, limit: None, offset: None };
        let now = chrono::DateTime::parse_from_rfc3339("2026-10-04T00:00:00Z").unwrap().with_timezone(&chrono::Utc);
        let summaries = task_summaries(&entries, &args, &crate::urgency::Settings::default(), now, chrono_tz::Asia::Tokyo);
        let summary = serde_json::to_value(&summaries[0].1).unwrap();
        assert_eq!(summary["version"], blob);
        assert_eq!(summary["version"].as_str().and_then(crate::models::version_named).as_deref(), Some(entries[0].version.as_str()));
    }

    #[test]
    fn list_events_names_the_version_each_event_was_listed_at() {
        let blob = "ce013625030ba8dba906f756967f9e9ca394464a";
        let entries = [crate::models::ListEntry {
            version: format!("\"{blob}\""),
            ..crate::models::ListEntry::note("meetings.md", "events: { Standup: { start: 2026-11-02 } }")
        }];
        let reader = crate::note_events::Reader {
            zone: chrono_tz::Asia::Tokyo,
            now: "2026-11-11T00:00:00Z".parse().unwrap(),
        };
        let view = crate::agenda::View { reader, zone: chrono_tz::Asia::Tokyo };
        let events = events_in_window(&entries, day("2026-11-01"), day("2026-11-07"), &view);
        let event = serde_json::to_value(&events[0]).unwrap();
        assert_eq!(event["version"], blob);
        assert_eq!(event["version"].as_str().and_then(crate::models::version_named).as_deref(), Some(entries[0].version.as_str()));
    }

    const TASK_A: &str = ".tasks/6f1c2c1e-2b1a-4d6e-9f3a-1b2c3d4e5f60.md";
    const TASK_B: &str = ".tasks/report-0b7e8a52-3c4d-4e5f-8a6b-7c8d9e0f1a2b.md";

    fn listed(path: &str, frontmatter: &str) -> crate::models::ListEntry {
        crate::models::ListEntry {
            title: Some(format!("title of {path}")),
            time: chrono::DateTime::parse_from_rfc3339("2026-09-01T00:00:00+09:00").unwrap(),
            ..crate::models::ListEntry::note(path, frontmatter)
        }
    }

    fn day(text: &str) -> chrono::NaiveDate {
        leading_date(text).expect("the fixture should be a date")
    }

    fn fields_of(dates: &[TaskDateSummary]) -> Vec<(&str, &str, &str)> {
        dates.iter().map(|d| (d.path.as_str(), d.field, d.date.as_str())).collect()
    }

    /// `path  name  occurrence|occurrence` for each event `list_events` lists, in order, from
    /// moried in Tokyo.
    fn listed_events(entries: &[crate::models::ListEntry], from: &str, to: &str) -> Vec<String> {
        listed_events_in(entries, from, to, chrono_tz::Asia::Tokyo)
    }

    /// The same, asked for in `zone`.
    fn listed_events_in(entries: &[crate::models::ListEntry], from: &str, to: &str, zone: chrono_tz::Tz) -> Vec<String> {
        let reader = crate::note_events::Reader {
            zone: chrono_tz::Asia::Tokyo,
            now: "2026-11-11T00:00:00Z".parse().unwrap(),
        };
        events_in_window(entries, day(from), day(to), &crate::agenda::View { reader, zone })
            .iter()
            .map(|event| format!("{}  {}  {}", event.path, event.name, event.occurrences_in_window.join("|")))
            .collect()
    }

    #[test]
    fn events_are_listed_with_their_occurrences_in_the_window_as_the_calendar_draws_them() {
        let entries = [
            crate::models::ListEntry::note(
                "meetings.md",
                "events:
    Monthly:
        start: 2026-04-07 14:00
        repeat: { freq: monthly, byday: 1tue }
    Weekly:
        start: 2026-10-06 10:00:00+09:00
        repeat: { freq: weekly }
        exclusions: [2026-11-03 10:00:00+09:00]
        overrides: [{ at: 2026-11-10 10:00:00+09:00, start: 2026-11-10 13:00:00+09:00 }]
    Over:
        start: 2026-01-05
        repeat: { freq: weekly, until: 2026-09-30 }
    Unreadable end:
        start: 2026-11-04 10:00:00+09:00
        end: 90
",
            ),
            // Named as the calendar names them: a numeric key by its text, a list by index.
            crate::models::ListEntry::note("numbered.md", "events: { 2026: { start: 2026-11-02 } }"),
            crate::models::ListEntry::note("listed.md", "events: [{ start: '2026-11-01 09:00:00Z' }]"),
        ];
        assert_eq!(listed_events(&entries, "2026-11-01", "2026-11-14"), [
            "listed.md  0  2026-11-01 18:00:00+09:00",
            "numbered.md  2026  2026-11-02",
            "meetings.md  Monthly  2026-11-03 14:00:00+09:00",
            "meetings.md  Weekly  2026-11-10 13:00:00+09:00",
        ]);
    }

    #[test]
    fn a_zone_changes_how_an_occurrence_is_written_and_never_when_it_is() {
        // Written without offsets, which moried, in Tokyo, reads there whatever zone is asked for:
        // a time copied from the listing names the occurrence update_event finds.
        let entries = [crate::models::ListEntry::note(
            "a.md",
            "events:
    Breakfast:
        start: 2026-11-02 08:00
        instances: [{ start: 2026-11-03 08:00 }]
    Holiday:
        start: 2026-11-02
",
        )];
        assert_eq!(listed_events_in(&entries, "2026-11-01", "2026-11-02", chrono_tz::UTC), [
            "a.md  Breakfast  2026-11-01 23:00:00+00:00|2026-11-02 23:00:00+00:00",
            "a.md  Holiday  2026-11-02",
        ]);
        assert_eq!(listed_events(&entries, "2026-11-01", "2026-11-02"), [
            "a.md  Holiday  2026-11-02",
            "a.md  Breakfast  2026-11-02 08:00:00+09:00",
        ]);
    }

    #[test]
    fn task_dates_are_listed_in_date_order_when_their_day_is_in_the_window() {
        let entries = [
            listed(
                TASK_A,
                "task: {status: {kind: todo}, due_by: 2026-09-23, deadline: 2026-09-30}",
            ),
            listed(
                TASK_B,
                "task: {status: {kind: in_progress}, deadline: '2026-09-21 18:00:00+09:00'}",
            ),
        ];

        let dates = task_dates_in_window(&entries, day("2026-09-21"), day("2026-09-27"));

        // The deadline on the 30th is outside the window; both ends of the window are inclusive.
        assert_eq!(fields_of(&dates), vec![
            (TASK_B, "deadline", "2026-09-21 18:00:00+09:00"),
            (TASK_A, "due_by", "2026-09-23"),
        ]);
        assert_eq!(dates[0].title.as_deref(), Some(format!("title of {TASK_B}").as_str()));
        assert_eq!(dates[0].status.as_deref(), Some("in_progress"));
    }

    #[test]
    fn a_settled_task_keeps_its_dates_and_says_it_is_settled() {
        // The calendar still draws them, faded, so leaving them out would make the two disagree.
        let entries = [listed(TASK_A, "task: {status: {kind: done}, deadline: 2026-09-22}")];

        let dates = task_dates_in_window(&entries, day("2026-09-21"), day("2026-09-27"));

        assert_eq!(fields_of(&dates), vec![(TASK_A, "deadline", "2026-09-22")]);
        assert_eq!(dates[0].status.as_deref(), Some("done"));
    }

    #[test]
    fn task_dates_come_only_from_the_task_tree_and_only_from_dates() {
        let entries = [
            // Not under `.tasks/`, and not a task the tree or the calendar knows.
            listed("notes/6f1c2c1e-2b1a-4d6e-9f3a-1b2c3d4e5f60.md", "task: {deadline: 2026-09-22}"),
            // Under `.tasks/`, but not named the way the tree needs.
            listed(".tasks/untitled.md", "task: {deadline: 2026-09-22}"),
            // Frontmatter is whatever the file said.
            listed(TASK_A, "task: {due_by: tomorrow, deadline: 20260922}"),
            listed(TASK_B, "task: a string"),
            listed(".tasks/1d2e3f4a-5b6c-4d7e-8f9a-0b1c2d3e4f5a.md", "due_by: 2026-09-22"),
        ];

        let dates = task_dates_in_window(&entries, day("2026-09-21"), day("2026-09-27"));

        assert_eq!(dates, Vec::new());
    }

    #[test]
    fn a_path_that_escapes_the_repository_is_refused_rather_than_normalised() {
        for bad in [
            "../../etc/passwd",
            "notes/../../etc/passwd",
            "/etc/passwd",
            "./note.md",
            "a//b.md",
            "",
            "   ",
            "windows\\path.md",
        ] {
            assert!(safe_path(bad).is_err(), "accepted {bad:?}");
        }
        assert_eq!(safe_path("  notes/a.md  ").as_deref(), Ok("notes/a.md"));
        // A name that merely *contains* dots is fine; only whole components are traversal.
        assert_eq!(safe_path("..hidden.md").as_deref(), Ok("..hidden.md"));
    }

    #[test]
    fn the_legacy_task_yaml_is_read_only() {
        assert!(safe_path(".mory/tasks.yaml").is_ok());
        assert!(safe_path(".mory/tasks-v1.yaml").is_err());
        // Its neighbours are not.
        assert!(safe_path(".mory/calendars.yaml").is_ok());
    }

    /// The task tree is derived from the paths, so a task named outside the convention is left
    /// out of it.
    #[test]
    fn a_task_path_must_carry_the_uuid_the_tree_is_built_from() {
        assert!(writable_path(".tasks/1f8c4a2e-3d5b-4e7a-9c1d-2b6f8a0e4d33.md").is_ok());
        assert!(writable_path(".tasks/readable-1f8c4a2e-3d5b-4e7a-9c1d-2b6f8a0e4d33.md").is_ok());
        let nested = concat!(
            ".tasks/1f8c4a2e-3d5b-4e7a-9c1d-2b6f8a0e4d33",
            "/child-3a7d9e12-4b8c-4f6a-9d2e-1c5b7a3f8e04.md",
        );
        assert!(writable_path(nested).is_ok(), "rejected {nested:?}");

        assert!(writable_path(".tasks/my-task.md").is_err());
        // UUIDv7, which `parse_uuid_v4` rejects -- the frontend mints v4 for exactly this reason.
        assert!(writable_path(".tasks/01890a5d-ac96-774b-bcce-b302099a8057.md").is_err());
        // A parent directory that is not a bare UUIDv4.
        assert!(
            writable_path(".tasks/project/1f8c4a2e-3d5b-4e7a-9c1d-2b6f8a0e4d33.md").is_err(),
        );

        // Outside `.tasks/` the convention does not apply: ordinary notes are free-form.
        assert!(writable_path("anything.md").is_ok());
        assert!(writable_path("folder/anything.md").is_ok());
    }

    /// A file already named outside the convention has already broken the tree; the two tools
    /// that could repair it must not be the ones refused.
    #[test]
    fn a_badly_named_task_can_still_be_renamed_or_deleted() {
        assert!(safe_path(".tasks/my-task.md").is_ok());
        assert!(writable_path(".tasks/my-task.md").is_err());
    }

    #[test]
    fn a_refused_alarm_is_explained_without_stray_spaces() {
        let message = alarm_list(&["10m".to_owned()]).expect_err("an unsigned offset is refused");
        assert!(message.starts_with("Not an alarm:"), "{message}");
        // A `\` continuation inside the literal once went missing and left a run of spaces.
        assert!(!message.contains("  "), "{message:?}");
    }

    /// `available_from ?? start_at`, as the web app reads a task: an empty `available_from:` is
    /// null, and gives way.
    #[test]
    fn a_legacy_start_at_fills_an_empty_available_from() {
        let block = |text: &str| serde_yaml::from_str::<serde_yaml::Mapping>(text).unwrap();
        let read = canonical_task(&block("available_from:\nstart_at: 2026-10-12\n"));
        assert_eq!(read, serde_json::json!({ "available_from": "2026-10-12" }));
        let read = canonical_task(&block("available_from: 2026-10-10\nstart_at: 2026-10-12\n"));
        assert_eq!(read, serde_json::json!({ "available_from": "2026-10-10" }));
    }

    /// A move with no destination goes to the top, so a destination in a key the tool does not
    /// take, as `folder` is to move_task, must be refused rather than read as none.
    #[test]
    fn a_move_refuses_a_destination_it_does_not_take() {
        let task = serde_json::json!({ "path": ".tasks/a.md", "folder": "archive" });
        assert!(serde_json::from_value::<MoveTaskArgs>(task).unwrap_err().to_string().contains("folder"));
        let note = serde_json::json!({ "path": "a.md", "to": "archive/a.md" });
        assert!(serde_json::from_value::<MoveNoteArgs>(note).is_err());
        let note = serde_json::json!({ "path": "a.md", "folder": "archive", "message": "m" });
        assert!(serde_json::from_value::<MoveNoteArgs>(note).is_ok());
    }

    /// update_note takes the whole file back, and read_note gives no more than the limit of one.
    #[test]
    fn a_note_longer_than_read_note_returns_is_not_replaced() {
        assert!(check_read_whole("long.md", &[b'a'; MAX_NOTE_BYTES]).is_ok());
        let refused = check_read_whole("long.md", &[b'a'; MAX_NOTE_BYTES + 1]).unwrap_err();
        assert!(refused.contains("cannot have been read whole"), "{refused}");
    }

    /// The task and event tools need a version for every note the web app can change, a note
    /// longer than read_note returns too, where they change what it says of a task or an event:
    /// no other tool gives one for a note with no task and no event listed. That it is given is
    /// no sign the note was read whole, which update_note and a task's `body` are refused for.
    #[test]
    fn a_note_cut_short_gives_its_version_with_what_was_read() {
        let blob = git2::Oid::from_str("ce013625030ba8dba906f756967f9e9ca394464a").unwrap();
        let long = "a".repeat(MAX_NOTE_BYTES + 10);
        let read = serde_json::to_value(read_of("long.md", blob, long.as_bytes()).unwrap()).unwrap();
        assert_eq!(read["truncated_at_bytes"], MAX_NOTE_BYTES);
        assert_eq!(read["version"], blob.to_string());
        assert_eq!(read["version"].as_str().and_then(crate::models::version_named).as_deref(), Some("\"ce013625030ba8dba906f756967f9e9ca394464a\""));
        let whole = serde_json::to_value(read_of("short.md", blob, b"# Short\n").unwrap()).unwrap();
        assert_eq!(whole, serde_json::json!({ "path": "short.md", "content": "# Short\n", "version": blob.to_string() }));
        assert!(read_of("photo.png", blob, b"short enough").unwrap_err().contains("image/png"));
    }

    /// read_note returns nothing of these, so text sent back for one replaces a file unseen.
    #[test]
    fn a_file_read_note_does_not_read_is_not_replaced() {
        let refused = check_read_whole("photo.png", b"short enough").unwrap_err();
        assert!(refused.contains("image/png"), "{refused}");
        let refused = check_read_whole("memo.txt", b"\x83\x81\x83\x82").unwrap_err();
        assert!(refused.contains("not UTF-8"), "{refused}");
        assert!(check_read_whole(".mory/calendars.yaml", b"calendars: []\n").is_ok());
    }

    #[test]
    fn a_long_note_is_cut_within_the_limit_in_bytes() {
        let ascii = "a".repeat(MAX_NOTE_BYTES + 10);
        assert_eq!(within_limit(&ascii).len(), MAX_NOTE_BYTES);
        // 2^18 is not a multiple of three, so the limit falls inside a character, which goes.
        let japanese = "日".repeat(MAX_NOTE_BYTES);
        let cut = within_limit(&japanese);
        assert_eq!(cut.len(), MAX_NOTE_BYTES - MAX_NOTE_BYTES % 3);
        assert!(cut.chars().all(|c| c == '日'));
        assert_eq!(within_limit("short"), "short");
    }

    #[test]
    fn a_page_is_clamped_rather_than_refused() {
        assert_eq!(page_size(None), DEFAULT_PAGE);
        assert_eq!(page_size(Some(0)), 1);
        assert_eq!(page_size(Some(10)), 10);
        assert_eq!(page_size(Some(100_000)), MAX_PAGE);
    }
}
