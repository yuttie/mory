//! The task tools. A task is a `task:` block in an ordinary note's frontmatter, so every one of
//! these is an in-place frontmatter edit rather than a record update.

use rmcp::{model::CallToolResult, ErrorData};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_yaml::Value;

use super::frontmatter::{self, Change};
use super::tools::{alarm_list, note_to_edit, safe_path, write_note, WriteOutput};
use super::{json_result, tool_error};
use crate::models::{AppState, ListEntry};
use crate::note_time::now_local;
use crate::tasks::{TaskField, STATUS_KINDS};

/// What `create_task` writes when the caller names no status. The web app's editor starts a new
/// task in the backlog too: To do is a commitment made by moving it there.
const NEW_TASK_STATUS: &str = "backlog";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateTaskArgs {
    /// The note's exact repository path.
    pub path: String,
    /// The commit message. Say what changed and why.
    pub message: String,
    /// The `version` read_note gave for the task, or list_tasks for a change made of what it
    /// listed. Only what this call sets is checked: a task where that changed since, in the web
    /// app or by another tool, is left as it is rather than losing the change, and a change since
    /// to anything else is kept -- the title included, where only `body` is given.
    #[schemars(required)]
    pub version: Option<String>,

    /// `backlog`, `todo`, `in_progress`, `waiting`, `blocked`, `on_hold`, `done` or `canceled`.
    /// Changing it replaces the whole status, so the fields the new one needs must come with it.
    /// Setting the status the task already has changes only the fields given. A field that
    /// belongs to a status, such as waiting_for or completed_at, is written only with `status`,
    /// and only for the status it names; one given otherwise is refused.
    #[serde(default)]
    pub status: Option<String>,
    /// Required by `waiting`, and not blank: what is being waited for.
    #[serde(default)]
    pub waiting_for: Option<String>,
    /// With `waiting`: when what is waited for should arrive. A date, or a datetime carrying its
    /// offset.
    #[serde(default)]
    pub expected_by: Option<String>,
    /// With `waiting`: who to ask about it.
    #[serde(default)]
    pub contact: Option<String>,
    /// With `waiting`: when to chase it, written as `expected_by` is.
    #[serde(default)]
    pub follow_up_at: Option<String>,
    /// Required by `blocked`, and not blank: what is blocking it.
    #[serde(default)]
    pub blocked_by: Option<String>,
    /// Required by `on_hold`, and not blank: why.
    #[serde(default)]
    pub hold_reason: Option<String>,
    /// With `on_hold`: when to look at it again. A date, or a datetime carrying its offset.
    #[serde(default)]
    pub review_at: Option<String>,
    /// Required by `done`. A date (`2026-03-15`) or a datetime carrying its offset
    /// (`2026-03-15 18:17:46+09:00`). Defaults to now when the status becomes `done`.
    #[serde(default)]
    pub completed_at: Option<String>,
    /// With `done`: how it went.
    #[serde(default)]
    pub completion_note: Option<String>,
    /// Required by `canceled`, along with `cancel_reason`. Defaults to now.
    #[serde(default)]
    pub canceled_at: Option<String>,
    /// Required by `canceled`, and not blank: why.
    #[serde(default)]
    pub cancel_reason: Option<String>,

    /// A new title, one line and not blank: it replaces the note's first `#` heading, and
    /// nothing else of the note.
    #[serde(default)]
    pub title: Option<String>,
    /// New Markdown for everything under the title, replacing all of it: read the note first,
    /// send back what should stay, and pass the `version` read_note gave. Empty removes
    /// everything under the title. The frontmatter, the title and anything above the title are
    /// kept. Refused for a note longer than read_note returns, which cannot have been read whole.
    #[serde(default)]
    pub body: Option<String>,
    /// The task's tags, all of them: the list replaces the one it has. Empty to remove them all.
    #[serde(default)]
    pub tags: Option<Vec<String>>,

    /// low, medium or high; use clear_importance to return to unrated.
    #[serde(default)]
    pub importance: Option<Importance>,
    /// True to remove `importance`, leaving the task unrated.
    #[serde(default)]
    pub clear_importance: Option<bool>,
    /// Whole calendar days or weeks, such as 14d or 2w.
    #[serde(default)]
    pub lead_time: Option<String>,
    /// True to remove `lead_time`, so the task takes the longest `.mory/tasks.yaml` sets for one
    /// of its tags, else that file's default, else 7d.
    #[serde(default)]
    pub clear_lead_time: Option<bool>,
    /// How long the work that is left takes, in hours and minutes: `3h`, `90m`, `1h 30m`.
    #[serde(default)]
    pub estimate: Option<String>,
    /// True to remove `estimate`, so the task takes the longest `.mory/tasks.yaml` sets for one
    /// of its tags, else that file's default, else an hour.
    #[serde(default)]
    pub clear_estimate: Option<bool>,
}

/// The fields each status carries besides its kind, as `frontend/src/metadata-schema.json` has
/// them. `backlog`, `todo` and `in_progress` carry none.
const STATUS_FIELDS: [(&str, &[&str]); 5] = [
    ("waiting", &["waiting_for", "expected_by", "contact", "follow_up_at"]),
    ("blocked", &["blocked_by"]),
    ("on_hold", &["hold_reason", "review_at"]),
    ("done", &["completed_at", "completion_note"]),
    ("canceled", &["canceled_at", "cancel_reason"]),
];

/// Refuses a field of a status that `kind`, the status a call names, does not carry, or any for a
/// call that names none: it would not be written, though the call would say it was made. A blank
/// one asks nothing, so it passes.
fn check_status_fields(args: &UpdateTaskArgs, kind: Option<&str>) -> Result<(), String> {
    for (key, value) in [
        ("waiting_for", &args.waiting_for),
        ("expected_by", &args.expected_by),
        ("contact", &args.contact),
        ("follow_up_at", &args.follow_up_at),
        ("blocked_by", &args.blocked_by),
        ("hold_reason", &args.hold_reason),
        ("review_at", &args.review_at),
        ("completed_at", &args.completed_at),
        ("completion_note", &args.completion_note),
        ("canceled_at", &args.canceled_at),
        ("cancel_reason", &args.cancel_reason),
    ] {
        if value.as_deref().is_none_or(|value| value.trim().is_empty()) {
            continue;
        }
        let owner = STATUS_FIELDS.iter().find(|(_, keys)| keys.contains(&key)).map_or("", |(owner, _)| owner);
        match kind {
            Some(kind) if kind == owner => {},
            Some(kind) => return Err(format!(
                "{key} belongs to a `{owner}` status, not `{kind}`, so it would not be written. \
                 Leave it out, or pass status `{owner}` with it. Nothing was written.",
            )),
            None => return Err(format!(
                "{key} belongs to a `{owner}` status, and is written only with `status`: pass \
                 status `{owner}` with it, even if the task has that status already. Nothing was \
                 written.",
            )),
        }
    }
    Ok(())
}

/// The `status:` mapping a kind and its companions make, or why they do not make one.
///
/// One change setting the whole mapping, rather than a removal followed by several sets. Every
/// member of the union has `additionalProperties: false`, so the old keys have to go -- a task
/// that moves from `waiting` to `todo` still carrying its `waiting_for` is not a valid task --
/// and replacing the mapping wholesale does that while leaving `status:` where the author put it
/// among its siblings.
///
/// Given `Merged`, setting the kind the task already has changes only what `args` gives, and
/// keeps the rest of `current`, the note's status: completing a done task again must not move its
/// `completed_at` to now and drop its `completion_note`, which is the record of when and how it
/// was done.
///
/// Given `Whole`, a date the note's status of the same kind already holds, spelt as it holds it,
/// is kept as written rather than checked: the web app's editor sends every field of a status
/// when one of them changes, and many older notes write a time without an offset, which every
/// reader takes and no tool writes, so a change to a `completion_note` would otherwise be refused
/// for a `completed_at` the reader did not touch. A date that differs, or any under another kind,
/// is new, and checked as a tool's is.
fn status_changes(
    args: &UpdateTaskArgs,
    kind: &str,
    current: Option<&serde_yaml::Mapping>,
    given: StatusGiven,
) -> Result<Vec<Change>, String> {
    if !STATUS_KINDS.contains(&kind) {
        return Err(format!(
            "{kind:?} is not a task status. Use one of: {}.",
            STATUS_KINDS.join(", "),
        ));
    }
    let same_kind = current.filter(|current| current.get("kind").and_then(Value::as_str) == Some(kind));
    let held = |key: &str, value: &str| {
        given == StatusGiven::Whole
            && same_kind.and_then(|current| current.get(key)).and_then(Value::as_str) == Some(value)
    };
    for (key, value) in [
        ("completed_at", &args.completed_at),
        ("canceled_at", &args.canceled_at),
        ("expected_by", &args.expected_by),
        ("follow_up_at", &args.follow_up_at),
        ("review_at", &args.review_at),
    ] {
        // Blank removes an optional one, below, and is refused for the two a status requires.
        if let Some(value) = value.as_deref().filter(|value| !value.trim().is_empty()) {
            if !held(key, value) {
                validate_task_date(key, value)?;
            }
        }
    }

    // Insertion order is the order these appear in the file, so `kind` leads.
    let mut status = serde_yaml::Mapping::new();
    status.insert("kind".into(), kind.into());
    if let Some(current) = same_kind.filter(|_| given == StatusGiven::Merged) {
        status.extend(current.iter().map(|(key, value)| (key.clone(), value.clone())));
    }
    // The web app's task editor refuses to save a status whose required field is blank
    // (`required` in `frontend/src/rules.ts`), so a blank one is no more there than a missing one,
    // whether it is given here or kept from the note.
    let has = |status: &serde_yaml::Mapping, key: &str| {
        status.get(key).is_some_and(|value| !value.is_null() && value.as_str().is_none_or(|text| !text.trim().is_empty()))
    };
    for (key, value) in [
        ("waiting_for", &args.waiting_for),
        ("blocked_by", &args.blocked_by),
        ("hold_reason", &args.hold_reason),
        ("cancel_reason", &args.cancel_reason),
    ] {
        if value.as_deref().is_some_and(|text| text.trim().is_empty()) {
            return Err(format!("{key} cannot be blank: the web app's task editor will not save a task without it."));
        }
    }
    // Given blank, an optional field is removed: written, it would be an empty value the schema
    // refuses, and there would be no other way to take one off a status that keeps its kind.
    let optional = |status: &mut serde_yaml::Mapping, pairs: &[(&str, &Option<String>)]| {
        for (key, value) in pairs {
            match value.as_deref() {
                Some(value) if value.trim().is_empty() => { status.remove(*key); },
                Some(value) => { status.insert((*key).into(), value.into()); },
                None => {},
            }
        }
    };

    match kind {
        "waiting" => {
            match args.waiting_for.as_deref() {
                Some(waiting_for) => { status.insert("waiting_for".into(), waiting_for.into()); },
                None if has(&status, "waiting_for") => {},
                None => return Err("`waiting` needs waiting_for: what is being waited for.".to_owned()),
            }
            optional(
                &mut status,
                &[
                    ("expected_by", &args.expected_by),
                    ("contact", &args.contact),
                    ("follow_up_at", &args.follow_up_at),
                ],
            );
        },
        "blocked" => {
            match args.blocked_by.as_deref() {
                Some(blocked_by) => { status.insert("blocked_by".into(), blocked_by.into()); },
                None if has(&status, "blocked_by") => {},
                None => return Err("`blocked` needs blocked_by: what is blocking it.".to_owned()),
            }
        },
        "on_hold" => {
            match args.hold_reason.as_deref() {
                Some(hold_reason) => { status.insert("hold_reason".into(), hold_reason.into()); },
                None if has(&status, "hold_reason") => {},
                None => return Err("`on_hold` needs hold_reason: why it is on hold.".to_owned()),
            }
            optional(&mut status, &[("review_at", &args.review_at)]);
        },
        "done" => {
            match args.completed_at.clone() {
                Some(completed_at) if completed_at.trim().is_empty() => {
                    return Err("completed_at cannot be blank: leave it out for now.".to_owned());
                },
                Some(completed_at) => { status.insert("completed_at".into(), completed_at.into()); },
                None if has(&status, "completed_at") => {},
                None => { status.insert("completed_at".into(), now_local().into()); },
            }
            optional(&mut status, &[("completion_note", &args.completion_note)]);
        },
        "canceled" => {
            if args.cancel_reason.is_none() && !has(&status, "cancel_reason") {
                return Err("`canceled` needs cancel_reason: why it was cancelled.".to_owned());
            }
            match args.canceled_at.clone() {
                Some(canceled_at) if canceled_at.trim().is_empty() => {
                    return Err("canceled_at cannot be blank: leave it out for now.".to_owned());
                },
                Some(canceled_at) => { status.insert("canceled_at".into(), canceled_at.into()); },
                None if has(&status, "canceled_at") => {},
                None => { status.insert("canceled_at".into(), now_local().into()); },
            }
            optional(&mut status, &[("cancel_reason", &args.cancel_reason)]);
        },
        // `backlog`, `todo` and `in_progress` carry nothing but their kind.
        _ => {},
    }
    Ok(vec![Change::set(&["task", "status"], Value::Mapping(status))])
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Importance { Low, Medium, High }

impl Importance {
    fn text(&self) -> &'static str {
        match self { Self::Low => "low", Self::Medium => "medium", Self::High => "high" }
    }
}

fn measure_changes(args: &UpdateTaskArgs) -> Result<Vec<Change>, String> {
    let mut changes = Vec::new();
    if args.clear_importance.unwrap_or(false) {
        changes.push(Change::remove(&["task", "importance"]));
    }
    if let Some(importance) = &args.importance {
        changes.push(Change::set(&["task", "importance"], importance.text()));
    }
    if args.clear_lead_time.unwrap_or(false) {
        changes.push(Change::remove(&["task", "lead_time"]));
    }
    if let Some(lead) = &args.lead_time {
        if crate::urgency::lead_time_days(&lead.clone().into()).is_none() {
            return Err("lead_time must be whole days or weeks, such as 14d or 2w.".into());
        }
        changes.push(Change::set(&["task", "lead_time"], lead.trim()));
    }
    if args.clear_estimate.unwrap_or(false) {
        changes.push(Change::remove(&["task", "estimate"]));
    }
    if let Some(estimate) = &args.estimate {
        if crate::estimate::estimate_minutes(&estimate.clone().into()).is_none() {
            return Err("estimate must be hours and minutes, such as 3h, 90m or 1h 30m.".into());
        }
        changes.push(Change::set(&["task", "estimate"], estimate.trim()));
    }
    Ok(changes)
}

pub async fn update_task(
    state: &AppState,
    args: UpdateTaskArgs,
) -> Result<CallToolResult, ErrorData> {
    let path = match safe_path(&args.path).and_then(task_path) {
        Ok(path) => path,
        Err(message) => return Ok(tool_error(message)),
    };
    let Some(note) = note_to_edit(state, &path).await? else {
        return Ok(tool_error(format!(
            "No note at {path:?}. Use list_tasks or search_notes to find one.",
        )));
    };
    if let Err(message) = check_body_read_whole(&path, &note.0, &args) {
        return Ok(tool_error(message));
    }
    let made_of = |version: &str| state.content_at_version(version);
    if let Err(message) = check_version(&path, args.version.as_deref(), &args, None, (&note.1, &note.0), &made_of) {
        return Ok(tool_error(message));
    }
    let edited = match changed(&note.0, &args, None, StatusGiven::Merged) {
        Ok(edited) => edited,
        Err(message) => return Ok(tool_error(message)),
    };
    if !asks_something(&args) {
        return Ok(tool_error(
            "Nothing to change. Pass title, body, tags, status, importance, lead_time or estimate, or clear_importance/clear_lead_time/clear_estimate. Urgency and progress are derived; use plan_task for planning.",
        ));
    }
    if edited == note.0 {
        return Ok(tool_error(format!("{path:?} already says all of that, so nothing was committed.")));
    }
    write_note(state, &path, &edited, &args.message, &note.1).await
}

/// Refuses a `body` for the note `text` at `path` where read_note hands over less than all of it,
/// as update_note refuses to replace such a note (`check_read_whole`): a body replaces everything
/// under the title with what was sent back of what was read, so the rest, which no model can have
/// read, would go unseen. Naming a version does not show a note was read whole: read_note gives
/// one for a note it cuts short too, and list_tasks gives every task's, from the listing.
fn check_body_read_whole(path: &str, text: &str, args: &UpdateTaskArgs) -> Result<(), String> {
    let len = text.len();
    if args.body.is_none() || !super::tools::is_cut_short(len) {
        return Ok(());
    }
    Err(format!(
        "{path:?} is {len} bytes, more than the {} KiB read_note returns, so the text under its \
         title cannot have been read whole, and `body`, which replaces all of it, would delete the \
         rest. Nothing was written. Change the task's other fields without `body`; for its text, \
         use the web app.",
        super::tools::MAX_NOTE_BYTES / 1024,
    ))
}

/// Refuses a change of the task at `path` that names no `version`, and one made of a version other
/// than `read`, the version of the note `now` the tool read, where what `update` and `dates` set
/// reads otherwise in the two (`reads_alike`), as `made_of` gives the one it names. The web app
/// names one with every change it makes of a task -- the editor the version it read, a board the
/// one it drew the task at -- so a model is held to the same: a change made of whatever the note
/// holds by the time it arrives would undo, unseen, what was changed there since the model looked.
/// Each task tool that changes a task in part asks here, so that what is checked is what the web
/// app's task changes are checked for (`task_changes::edit`), whichever of them sets a field.
///
/// A change the note already says all of passes whatever version it names, as it writes nothing:
/// the tool then says the note already says it. A call made again, as a client makes one whose
/// answer was lost, so finds its own change rather than being told the task changed since.
fn check_version(
    path: &str,
    version: Option<&str>,
    update: &UpdateTaskArgs,
    dates: Option<&SetTaskDatesArgs>,
    (read, now): (&str, &str),
    made_of: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<(), String> {
    // A blank one names no version, rather than one the note has changed since.
    let Some(version) = version.and_then(crate::models::version_named) else {
        return Err(format!(
            "{path:?} was not changed: name the `version` read_note or list_tasks gave for it, so \
             that a change made there since, in the web app or by another tool, is not undone \
             unseen. Read it with read_note and pass that version. Nothing was written.",
        ));
    };
    if crate::models::same_version(&version, read) {
        return Ok(());
    }
    let alike = made_of(&version)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .is_some_and(|made_of| reads_alike(&made_of, now, update, dates));
    if alike || changed(now, update, dates, StatusGiven::Merged).is_ok_and(|edited| edited == now) {
        return Ok(());
    }
    Err(format!(
        "{path:?} has changed since that version in what this call sets, or the version is not \
         one read_note or list_tasks gave for it. Nothing was written. Read it again with \
         read_note, and make the change of what it holds now with the version that gives.",
    ))
}

/// Whether `args` names anything to change.
fn asks_something(args: &UpdateTaskArgs) -> bool {
    args.title.is_some()
        || args.body.is_some()
        || args.tags.is_some()
        || args.status.is_some()
        || args.importance.is_some()
        || args.lead_time.is_some()
        || args.estimate.is_some()
        || [args.clear_importance, args.clear_lead_time, args.clear_estimate].contains(&Some(true))
}

/// How a change reads the status it gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusGiven {
    /// With the fields the note's status has, where the kind stays: a tool names only what it
    /// changes.
    Merged,
    /// Whole, as the web app's task editor sends the status it is to be.
    Whole,
}

/// The note `text` as `update` and `dates` leave it, or why they cannot be made of it: what
/// changing a task comes to, whichever tool or view asks. The tools and the web app each put
/// what they were asked into these two, so that what a change checks and writes is decided here
/// once. `text` itself, for a note that already says all of it.
///
/// The frontmatter's keys are edited in place (`frontmatter::apply`) and the title and the body
/// where they stand (`note_text`), so nothing but what was asked for changes.
pub fn changed(
    text: &str,
    update: &UpdateTaskArgs,
    dates: Option<&SetTaskDatesArgs>,
    given: StatusGiven,
) -> Result<String, String> {
    // Before reading the status or the alarms, which a block these do not read would hide.
    frontmatter::check_fences(text).map_err(|error| error.to_string())?;
    // A tool is given a status's fields beside it, where one can be misplaced; the web app sends
    // the status it holds, whole, and what that holds of another kind it has not been shown.
    if given == StatusGiven::Merged {
        check_status_fields(update, update.status.as_deref())?;
    }
    let mut changes = measure_changes(update)?;
    if let Some(kind) = update.status.as_deref() {
        let current = frontmatter::value(text);
        let current = current.as_ref().and_then(|root| root.get("task")?.get("status")?.as_mapping());
        changes.extend(status_changes(update, kind, current, given)?);
    }
    if let Some(tags) = &update.tags {
        changes.push(Change::set(&["tags"], tag_list(tags)?));
    }
    if let Some(dates) = dates {
        changes.extend(date_changes(dates, text)?);
    }
    // The text first, each part where it stands, and then the frontmatter's keys in what that
    // left: neither edit reads what the other wrote.
    let text = retitled(text, update.title.as_deref(), update.body.as_deref())?;
    frontmatter::apply(&text, &changes).map_err(|error| error.to_string())
}

/// Whether `made_of`, the note a change was made of, and `now`, the note as it stands, hold alike
/// everything `update` and `dates` set or clear: then the change means the same made of either,
/// and `changed` makes it of `now`, so what was changed elsewhere in the meantime, being something
/// else, is neither undone nor in the change's way. What a change sets is the title, the text under
/// it (`note_text::body`), `tags`, and keys under `task:`, each compared as YAML reads it, so a
/// change of spelling that reads the same is no change. A status is compared whole, as one is
/// given; a date's alarms, all of `task.alarms`, as clearing a date's may remove the block; and
/// `available_from` with `start_at`, which it replaces. The web app's task changes and
/// `update_task` both ask here, of the version they name.
pub fn reads_alike(made_of: &str, now: &str, update: &UpdateTaskArgs, dates: Option<&SetTaskDatesArgs>) -> bool {
    let text_alike = |read: fn(&str) -> Result<String, String>| {
        matches!((read(made_of), read(now)), (Ok(before), Ok(after)) if before == after)
    };
    if update.title.is_some() && !text_alike(crate::note_text::title) {
        return false;
    }
    if update.body.is_some() && !text_alike(crate::note_text::body) {
        return false;
    }
    let status = [
        &update.status, &update.waiting_for, &update.expected_by, &update.contact, &update.follow_up_at,
        &update.blocked_by, &update.hold_reason, &update.review_at, &update.completed_at,
        &update.completion_note, &update.canceled_at, &update.cancel_reason,
    ];
    let mut keys: Vec<&[&str]> = Vec::new();
    let mut asks = |given: bool, key: &'static [&'static str]| {
        if given {
            keys.push(key);
        }
    };
    asks(update.tags.is_some(), &["tags"]);
    asks(status.iter().any(|field| field.is_some()), &["task", "status"]);
    // A clear given false removes nothing (`measure_changes`), so it sets nothing to compare.
    asks(update.importance.is_some() || update.clear_importance == Some(true), &["task", "importance"]);
    asks(update.lead_time.is_some() || update.clear_lead_time == Some(true), &["task", "lead_time"]);
    asks(update.estimate.is_some() || update.clear_estimate == Some(true), &["task", "estimate"]);
    if let Some(dates) = dates {
        let cleared = |key: &str| dates.clear.as_deref().unwrap_or_default().iter().any(|name| name == key);
        let available = dates.available_from.is_some() || cleared("available_from");
        asks(available, &["task", "available_from"]);
        asks(available, &["task", "start_at"]);
        asks(dates.due_by.is_some() || cleared("due_by"), &["task", "due_by"]);
        asks(dates.deadline.is_some() || cleared("deadline"), &["task", "deadline"]);
        let alarms = dates.due_by_alarms.is_some() || dates.deadline_alarms.is_some()
            || cleared("due_by_alarms") || cleared("deadline_alarms");
        asks(alarms, &["task", "alarms"]);
    }
    let (before, after) = (frontmatter::value(made_of), frontmatter::value(now));
    let at = |root: &Option<Value>, key: &[&str]| key.iter().try_fold(root.as_ref()?, |value, name| value.get(*name)).cloned();
    keys.iter().all(|key| at(&before, key) == at(&after, key))
}

/// `text` with the title and the body a call gives in place of its own, each where it stands.
fn retitled(text: &str, title: Option<&str>, body: Option<&str>) -> Result<String, String> {
    let mut text = std::borrow::Cow::Borrowed(text);
    if let Some(title) = title {
        text = crate::note_text::with_title(&text, title)?.into();
    }
    if let Some(body) = body {
        text = crate::note_text::with_body(&text, body)?.into();
    }
    Ok(text.into_owned())
}

/// The `tags:` list a call gives, as it is written: each tag as given, less the white space
/// around it. A blank one is refused rather than left out, since it is more likely a mistake in
/// the call than a tag nobody meant.
fn tag_list(tags: &[String]) -> Result<Value, String> {
    let mut list = Vec::with_capacity(tags.len());
    for tag in tags {
        let tag = tag.trim();
        if tag.is_empty() {
            return Err("A tag is blank. Leave it out of `tags`.".to_owned());
        }
        if !list.iter().any(|listed| listed == &Value::String(tag.to_owned())) {
            list.push(Value::String(tag.to_owned()));
        }
    }
    Ok(Value::Sequence(list))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CompleteTaskArgs {
    /// The note's exact repository path.
    pub path: String,
    /// The commit message.
    pub message: String,
    /// The `version` read_note or list_tasks gave for the task: a task whose status changed
    /// since, in the web app or by another tool, is left as it is rather than marked done over
    /// that change. A change since to anything else is kept.
    #[schemars(required)]
    pub version: Option<String>,
    /// When it was finished. A date, or a datetime carrying its offset. Defaults to now.
    #[serde(default)]
    pub completed_at: Option<String>,
    /// An optional note about how it went.
    #[serde(default)]
    pub completion_note: Option<String>,
}

pub async fn complete_task(
    state: &AppState,
    args: CompleteTaskArgs,
) -> Result<CallToolResult, ErrorData> {
    update_task(
        state,
        UpdateTaskArgs {
            path: args.path,
            message: args.message,
            version: args.version,
            status: Some("done".to_owned()),
            completed_at: args.completed_at,
            completion_note: args.completion_note,
            ..empty_update()
        },
    )
    .await
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteTaskArgs {
    /// The task's exact repository path.
    pub path: String,
    /// The `version` read_note gave for the task, if you read it: one changed since is then
    /// left, rather than deleted with a change you have not seen.
    pub version: Option<String>,
    /// The commit message. Say why it went.
    pub message: String,
}

/// Deletes a task as the web app's task views do (`AppState::delete_task`), so that neither
/// leaves a task's subtasks behind without it.
pub async fn delete_task(
    state: &AppState,
    args: DeleteTaskArgs,
) -> Result<CallToolResult, ErrorData> {
    let path = match safe_path(&args.path) {
        Ok(path) => path,
        Err(message) => return Ok(tool_error(message)),
    };
    // As given: the deletion reads it as every door does, and a blank one names no version the
    // task is at, rather than none, which would delete it unchecked.
    match state.delete_task(&path, &args.message, args.version.as_deref()).await {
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
        Err(e) if e.downcast_ref::<crate::note_moves::Refused>().is_some() => {
            Ok(tool_error(format!("{path:?} was not deleted. {e}")))
        },
        Err(e) => {
            tracing::error!("MCP delete_task failed for {}: {:?}", path, e);
            Ok(tool_error(format!("{path:?} could not be deleted: {e:#}")))
        },
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CancelTaskArgs {
    /// The note's exact repository path.
    pub path: String,
    /// The commit message.
    pub message: String,
    /// The `version` read_note or list_tasks gave for the task: a task whose status changed
    /// since, in the web app or by another tool, is left as it is rather than cancelled over
    /// that change. A change since to anything else is kept.
    #[schemars(required)]
    pub version: Option<String>,
    /// Why it was cancelled. The schema requires this, and it may not be blank.
    pub cancel_reason: String,
    /// When. A date, or a datetime carrying its offset. Defaults to now.
    #[serde(default)]
    pub canceled_at: Option<String>,
}

pub async fn cancel_task(
    state: &AppState,
    args: CancelTaskArgs,
) -> Result<CallToolResult, ErrorData> {
    update_task(
        state,
        UpdateTaskArgs {
            path: args.path,
            message: args.message,
            version: args.version,
            status: Some("canceled".to_owned()),
            canceled_at: args.canceled_at,
            cancel_reason: Some(args.cancel_reason),
            ..empty_update()
        },
    )
    .await
}

/// Refuses a path outside the task tree, where a `task:` block makes no task: neither the web app
/// nor `list_tasks` would show it.
pub(crate) fn task_path(path: String) -> Result<String, String> {
    if crate::tasks::in_task_tree(&path) {
        // The tree takes any file named for it, but a task is edited as a note: frontmatter put
        // above an SVG, which is UTF-8 too, would break the image. As the task editor reads one,
        // by the type it is served as, which is application/octet-stream for a file of no known
        // type: the editor refuses that one too.
        let mime = crate::guess_mime_from_path(&path);
        if !mime.starts_with("text/") {
            return Err(format!(
                "{path:?} is {mime}, not a note, so it holds no task to change. A task is a \
                 Markdown note: use create_task for a new one.",
            ));
        }
        return Ok(path);
    }
    Err(format!(
        "{path:?} is not in the task tree, so a `task:` block there would not make it a task. \
         Tasks live under `.tasks/`, named by a UUIDv4; list_tasks lists them, and create_task \
         makes one.",
    ))
}

/// Where `create_task` writes a new task: the path asked for, held to the rules for a destination
/// and to the task tree, else a fresh one at the top of the tree. `writable_path` alone takes any
/// safe path outside `.tasks/`, and a task there is one neither the web app nor `list_tasks` shows.
fn new_task_path(path: Option<&str>) -> Result<String, String> {
    let Some(path) = path else {
        // UUIDv4, matching the frontend: the task tree takes no other version, and a task it
        // cannot place is a task the app cannot show.
        return Ok(format!(".tasks/{}.md", uuid::Uuid::new_v4()));
    };
    // `writable_path` has already held a path under `.tasks/` to the tree's naming, with advice
    // of its own, so what is refused here is a path outside `.tasks/` altogether.
    let path = super::tools::writable_path(path)?;
    if !crate::tasks::in_task_tree(&path) {
        return Err(format!(
            "{path:?} is not in the task tree, so neither the web app nor list_tasks would show \
             a task written there. Put it under `.tasks/`, named by a UUIDv4 -- \
             `.tasks/<uuid>.md`, or a subtask in its parent's directory, \
             `.tasks/<parent-uuid>/<uuid>.md` -- or leave `path` out.",
        ));
    }
    // The tree takes any extension, but the listing reads no frontmatter from a file it takes for
    // an image, and the plan tools, like the web app's health check, count only a `.md` file
    // under `.tasks/` as a task: anything else there is an attachment.
    if !path.ends_with(".md") {
        return Err(format!(
            "{path:?} is not a Markdown note, and a task is one: end its name with `.md`.",
        ));
    }
    Ok(path)
}

/// The task already known by the UUID `path` ends with, if any. The web app's forest and
/// `list_tasks` keep the first file listed for a UUID and drop the rest, so a new task sharing one
/// would go unshown or hide the task that had it, and the day plans, which read a UUID alike in
/// either case, could not tell the two apart.
fn sharing_uuid<'a>(path: &str, entries: &'a [ListEntry]) -> Option<&'a ListEntry> {
    let uuid = crate::tasks::uuid_of(path)?;
    entries.iter().find(|entry| {
        crate::tasks::uuid_of(&entry.path.to_string_lossy())
            .is_some_and(|other| other.eq_ignore_ascii_case(uuid))
    })
}

/// An `UpdateTaskArgs` with nothing set, so the wrappers above can name only what they mean.
fn empty_update() -> UpdateTaskArgs {
    UpdateTaskArgs {
        path: String::new(),
        message: String::new(),
        version: None,
        status: None,
        waiting_for: None,
        expected_by: None,
        contact: None,
        follow_up_at: None,
        blocked_by: None,
        hold_reason: None,
        review_at: None,
        completed_at: None,
        completion_note: None,
        canceled_at: None,
        cancel_reason: None,
        title: None,
        body: None,
        tags: None,
        importance: None,
        clear_importance: None,
        lead_time: None,
        clear_lead_time: None,
        estimate: None,
        clear_estimate: None,
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetTaskDatesArgs {
    /// The note's exact repository path.
    pub path: String,
    /// The commit message.
    pub message: String,
    /// The `version` read_note or list_tasks gave for the task: a task where a date this call sets
    /// or clears changed since, or any of its alarms where the call sets or clears some, in the
    /// web app or by another tool, is left as it is rather than losing that change. A change since
    /// to anything else is kept.
    #[schemars(required)]
    pub version: Option<String>,
    /// When work on it starts.
    #[serde(default)]
    pub available_from: Option<String>,
    /// When it should be finished by.
    #[serde(default)]
    pub due_by: Option<String>,
    /// The hard deadline.
    #[serde(default)]
    pub deadline: Option<String>,
    /// When `due_by` rings, as a list: offsets from it (`-1h` before, `+1h` after, in w, d, h, m
    /// or s) or times on its day (`09:00`, `-1d 18:00`). Nothing rings for it unless the config
    /// says so. An empty list silences it; name `due_by_alarms` in `clear` to go back to the
    /// config's.
    #[serde(default)]
    pub due_by_alarms: Option<Vec<String>>,
    /// When `deadline` rings, written as `due_by_alarms` is.
    #[serde(default)]
    pub deadline_alarms: Option<Vec<String>>,
    /// Dates to remove entirely: any of `available_from`, `due_by`, `deadline`;
    /// or `due_by_alarms` or `deadline_alarms`, to remove the alarms set for one.
    #[serde(default)]
    pub clear: Option<Vec<String>>,
}

/// What `clear` may name that is a date of its own.
const DATE_KEYS: [&str; 3] = ["available_from", "due_by", "deadline"];

/// What `clear` may name to remove the alarms set for one date, and the date each is for.
const ALARM_KEYS: [(&str, TaskField); 2] =
    [("due_by_alarms", TaskField::DueBy), ("deadline_alarms", TaskField::Deadline)];

/// Where a task keeps the alarms for one of its dates: `task.alarms.due_by`.
fn alarms_path(date: &str) -> [&str; 3] {
    ["task", "alarms", date]
}

/// The keys under `task.alarms` in a note, as it is now.
fn alarm_keys(text: &str) -> Vec<String> {
    frontmatter::value(text)
        .and_then(|root| root.get("task")?.get("alarms")?.as_mapping().cloned())
        .map(|alarms| alarms.keys().filter_map(|key| key.as_str().map(str::to_owned)).collect())
        .unwrap_or_default()
}

/// What `clear` names: the changes that remove dates, and the dates whose alarms are to go.
fn read_clear(args: &SetTaskDatesArgs) -> Result<(Vec<Change>, Vec<&'static str>), String> {
    let mut removals = Vec::new();
    let mut cleared_alarms = Vec::new();
    for key in args.clear.as_deref().unwrap_or_default() {
        if let Some((_, field)) = ALARM_KEYS.iter().find(|(name, _)| name == key) {
            cleared_alarms.push(field.key());
        }
        else if DATE_KEYS.contains(&key.as_str()) {
            removals.push(Change::remove(&["task", key]));
            if key == "available_from" {
                removals.push(Change::remove(&["task", "start_at"]));
            }
        }
        else {
            let known = DATE_KEYS.into_iter().chain(ALARM_KEYS.map(|(name, _)| name));
            return Err(format!(
                "{key:?} is not a task date. Clear one of: {}.",
                known.collect::<Vec<_>>().join(", "),
            ));
        }
    }
    Ok((removals, cleared_alarms))
}

/// The changes that remove the alarms of `cleared` dates from the note `text`.
///
/// A task whose alarms all go loses `alarms` itself, not just what was under it, which the editor
/// would leave behind as an empty key: setting alarms and clearing them again then leaves the note
/// as it was.
fn alarm_removals(cleared: &[&str], text: &str) -> Vec<Change> {
    if cleared.is_empty() {
        return Vec::new();
    }
    let left = alarm_keys(text).into_iter().any(|key| !cleared.contains(&key.as_str()));
    if left {
        cleared.iter().map(|date| Change::remove(&alarms_path(date))).collect()
    }
    else {
        vec![Change::remove(&["task", "alarms"])]
    }
}

/// The changes that set the alarms `args` gives for a date.
fn alarm_sets(args: &SetTaskDatesArgs) -> Result<Vec<Change>, String> {
    let mut changes = Vec::new();
    for (field, alarms) in [
        (TaskField::DueBy, &args.due_by_alarms),
        (TaskField::Deadline, &args.deadline_alarms),
    ] {
        if let Some(alarms) = alarms {
            changes.push(Change::set(&alarms_path(field.key()), alarm_list(alarms)?));
        }
    }
    Ok(changes)
}

/// Refuses a date some reader of it does not take, as `urgency::is_written` decides, and writes
/// nothing but what it checked: white space around a date is refused rather than trimmed away.
fn validate_task_date(key: &str, value: &str) -> Result<(), String> {
    if value.trim() != value {
        return Err(format!("{key} {value:?} has white space around it; leave it out."));
    }
    if !crate::urgency::is_written(value) {
        return Err(format!(
            "{key} {value:?}: use a valid YYYY-MM-DD date or a datetime with its UTC offset, to the \
             second at most (2026-03-15 18:17:46+09:00), from the year 1000 on.",
        ));
    }
    Ok(())
}

/// The changes that set the dates `args` gives.
fn date_sets(args: &SetTaskDatesArgs) -> Result<Vec<Change>, String> {
    let mut changes = Vec::new();
    for (key, value) in [
        ("available_from", &args.available_from),
        ("due_by", &args.due_by),
        ("deadline", &args.deadline),
    ] {
        if let Some(value) = value {
            validate_task_date(key, value)?;
            if key == "available_from" {
                changes.push(Change::remove(&["task", "start_at"]));
            }
            changes.push(Change::set(&["task", key], value.as_str()));
        }
    }
    Ok(changes)
}

/// The changes a `SetTaskDatesArgs` asks for, under `task`, to the note `text`.
///
/// What is cleared goes first, so that a request which clears a date and sets it in the same call
/// ends up setting it.
fn date_changes(args: &SetTaskDatesArgs, text: &str) -> Result<Vec<Change>, String> {
    let (mut changes, cleared_alarms) = read_clear(args)?;
    changes.extend(alarm_removals(&cleared_alarms, text));
    changes.extend(alarm_sets(args)?);
    changes.extend(date_sets(args)?);
    Ok(changes)
}

pub async fn set_task_dates(
    state: &AppState,
    args: SetTaskDatesArgs,
) -> Result<CallToolResult, ErrorData> {
    let path = match safe_path(&args.path).and_then(task_path) {
        Ok(path) => path,
        Err(message) => return Ok(tool_error(message)),
    };
    let Some(note) = note_to_edit(state, &path).await? else {
        return Ok(tool_error(format!("No note at {path:?}.")));
    };
    let made_of = |version: &str| state.content_at_version(version);
    if let Err(message) = check_version(&path, args.version.as_deref(), &empty_update(), Some(&args), (&note.1, &note.0), &made_of) {
        return Ok(tool_error(message));
    }
    let edited = match changed(&note.0, &empty_update(), Some(&args), StatusGiven::Merged) {
        Ok(edited) => edited,
        Err(message) => return Ok(tool_error(message)),
    };
    let asked = args.available_from.is_some()
        || args.due_by.is_some()
        || args.deadline.is_some()
        || args.due_by_alarms.is_some()
        || args.deadline_alarms.is_some()
        || args.clear.as_ref().is_some_and(|clear| !clear.is_empty());
    if !asked {
        return Ok(tool_error(
            "Nothing to change. Pass a date or its alarms to set, or name one in `clear`.",
        ));
    }
    if edited == note.0 {
        return Ok(tool_error(format!("{path:?} already says all of that, so nothing was committed.")));
    }
    write_note(state, &path, &edited, &args.message, &note.1).await
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateTaskArgs {
    /// The task's title, which becomes the note's `#` heading. Not blank.
    pub title: String,
    /// The commit message.
    pub message: String,
    /// Where to put it, under `.tasks/`. Omit for `.tasks/<uuid>.md`, a task at the top of the
    /// tree; a subtask goes in the directory named by its parent's bare UUID, beside the parent's
    /// file: `.tasks/<parent-uuid>/<uuid>.md`, refused unless that parent is there. A readable
    /// prefix is welcome, but the name must still end with a UUIDv4 and `.md`. A path outside
    /// `.tasks/` is refused.
    #[serde(default)]
    pub path: Option<String>,
    /// Markdown to put under the heading.
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    /// Defaults to `backlog`.
    #[serde(default)]
    pub status: Option<String>,
    /// low, medium or high. Omit to leave unrated.
    #[serde(default)]
    pub importance: Option<Importance>,
    /// How long the work needs before its date, in whole days or weeks: `14d`, `2w`. Omit for
    /// the longest `.mory/tasks.yaml` sets for one of its tags, else that file's default, else 7d.
    #[serde(default)]
    pub lead_time: Option<String>,
    /// How long the work takes, in hours and minutes: `3h`, `90m`, `1h 30m`. Omit for the
    /// longest `.mory/tasks.yaml` sets for one of its tags, else that file's default, else an hour.
    #[serde(default)]
    pub estimate: Option<String>,
    /// When it can be started. A bare date, or a datetime carrying its offset.
    #[serde(default)]
    pub available_from: Option<String>,
    /// The soft target, written as `available_from` is.
    #[serde(default)]
    pub due_by: Option<String>,
    /// The hard cutoff, written as `available_from` is.
    #[serde(default)]
    pub deadline: Option<String>,
    /// When `due_by` rings, as a list: offsets from it (`-1h` before, `+1h` after, in w, d, h, m
    /// or s) or times on its day (`09:00`, `-1d 18:00`). Omit for what the config says, which is
    /// nothing unless it sets some; an empty list silences it.
    #[serde(default)]
    pub due_by_alarms: Option<Vec<String>>,
    /// When `deadline` rings, written as `due_by_alarms` is.
    #[serde(default)]
    pub deadline_alarms: Option<Vec<String>>,
    /// Required when `status` is `waiting`, and not blank.
    #[serde(default)]
    pub waiting_for: Option<String>,
    /// With `waiting`: when what is waited for should arrive. A date, or a datetime carrying its
    /// offset.
    #[serde(default)]
    pub expected_by: Option<String>,
    /// With `waiting`: who to ask about it.
    #[serde(default)]
    pub contact: Option<String>,
    /// With `waiting`: when to chase it, written as `expected_by` is.
    #[serde(default)]
    pub follow_up_at: Option<String>,
    /// Required when `status` is `blocked`, and not blank.
    #[serde(default)]
    pub blocked_by: Option<String>,
    /// Required when `status` is `on_hold`, and not blank.
    #[serde(default)]
    pub hold_reason: Option<String>,
    /// With `on_hold`: when to look at it again, written as `expected_by` is.
    #[serde(default)]
    pub review_at: Option<String>,
    /// With `done`, for work recorded after the fact: when it was finished, written as
    /// `expected_by` is. Defaults to now.
    #[serde(default)]
    pub completed_at: Option<String>,
    /// With `done`: how it went.
    #[serde(default)]
    pub completion_note: Option<String>,
    /// With `canceled`: when, written as `expected_by` is. Defaults to now.
    #[serde(default)]
    pub canceled_at: Option<String>,
    /// Required when `status` is `canceled`, and not blank.
    #[serde(default)]
    pub cancel_reason: Option<String>,
}

#[derive(Debug, Serialize)]
struct CreatedTask {
    #[serde(flatten)]
    written: WriteOutput,
    /// The whole file as it was written, so the caller can see what the defaults filled in.
    content: String,
    /// Its version, spelt as `read_note` gives one, for the first change of it to name, as the
    /// web app's quick add is answered with the version of each task it made.
    version: String,
}

/// The note a new task is written as, or why what `args` gives makes none: its title, then its
/// body, under the frontmatter the changes to a task would have written, each held to the checks
/// a change is. Whatever creates a task writes this.
pub fn composed(args: &CreateTaskArgs) -> Result<String, String> {
    // A new task carries a status; unrated importance and inherited lead time stay absent.
    let update = UpdateTaskArgs {
        status: Some(args.status.clone().unwrap_or_else(|| NEW_TASK_STATUS.to_owned())),
        waiting_for: args.waiting_for.clone(),
        expected_by: args.expected_by.clone(),
        contact: args.contact.clone(),
        follow_up_at: args.follow_up_at.clone(),
        blocked_by: args.blocked_by.clone(),
        hold_reason: args.hold_reason.clone(),
        review_at: args.review_at.clone(),
        completed_at: args.completed_at.clone(),
        completion_note: args.completion_note.clone(),
        canceled_at: args.canceled_at.clone(),
        cancel_reason: args.cancel_reason.clone(),
        importance: args.importance.clone(),
        lead_time: args.lead_time.clone(),
        estimate: args.estimate.clone(),
        ..empty_update()
    };
    // The title and the body laid out as a change would leave them, and held to the same checks:
    // a title Markdown reads as something else is refused here too.
    let body = retitled("", Some(&args.title), args.body.as_deref())?;
    check_status_fields(&update, update.status.as_deref())?;
    let mut changes = measure_changes(&update)?;
    changes.push(Change::set(&["created_at"], now_local()));
    let kind = update.status.as_deref().unwrap_or(NEW_TASK_STATUS);
    // A new task has no status of its own to keep.
    changes.extend(status_changes(&update, kind, None, StatusGiven::Merged)?);
    if let Some(tags) = &args.tags {
        changes.push(Change::set(&["tags"], tag_list(tags)?));
    }
    // The dates and their alarms as `set_task_dates` checks and writes them.
    let dates = SetTaskDatesArgs {
        path: String::new(),
        message: String::new(),
        version: None,
        available_from: args.available_from.clone(),
        due_by: args.due_by.clone(),
        deadline: args.deadline.clone(),
        due_by_alarms: args.due_by_alarms.clone(),
        deadline_alarms: args.deadline_alarms.clone(),
        clear: None,
    };
    changes.extend(date_changes(&dates, "")?);
    // Nothing is being preserved here, so the note is written outright rather than edited.
    frontmatter::apply(&body, &changes).map_err(|error| error.to_string())
}

/// Why new tasks were not made.
#[derive(Debug)]
pub enum NotCreated {
    /// What was asked for cannot be: why, in words for whoever asked.
    Refused(String),
    Failed(anyhow::Error),
}

/// Makes every task of `tasks` in one commit, or none of them, and gives the commit with each
/// task's path and the note written there, in the order asked: what `create_task` does with one,
/// and the web app's quick add with a task and all that is under it.
///
/// A task after another in `tasks` may be under it. One under a task that is neither in HEAD nor
/// before it in `tasks` is refused, as the commit is made (`task_moves::making`).
pub async fn create_tasks(
    state: &AppState,
    tasks: &[CreateTaskArgs],
    message: &str,
) -> Result<(git2::Oid, Vec<(String, String)>), NotCreated> {
    let entries = match state.get_entries(Some(".tasks/*")).await {
        Ok((_, entries)) => entries,
        Err(error) => return Err(NotCreated::Failed(error.context("the task listing could not be read"))),
    };
    let mut written: Vec<(String, String)> = Vec::with_capacity(tasks.len());
    for task in tasks {
        let content = composed(task).map_err(NotCreated::Refused)?;
        let path = new_task_path(task.path.as_deref()).map_err(NotCreated::Refused)?;
        if entries.iter().any(|entry| entry.path.to_string_lossy() == path.as_str()) {
            return Err(NotCreated::Refused(format!("{path:?} already exists.")));
        }
        let sharing = sharing_uuid(&path, &entries)
            .map(|other| other.path.to_string_lossy().into_owned())
            .or_else(|| {
                let uuid = crate::tasks::uuid_of(&path)?;
                let same = |other: &str| crate::tasks::uuid_of(other).is_some_and(|other| other.eq_ignore_ascii_case(uuid));
                written.iter().map(|(other, _)| other).find(|other| same(other)).cloned()
            });
        if let Some(other) = sharing {
            return Err(NotCreated::Refused(format!(
                "{other:?} already ends with the UUID {path:?} does, and the task tree shows only one of \
                 the files sharing a UUID. Name the new task by another UUIDv4, or leave `path` out.",
            )));
        }
        written.push((path, content));
    }
    if written.is_empty() {
        return Err(NotCreated::Refused("No task was given to create.".to_owned()));
    }
    let files: Vec<(String, Vec<u8>)> =
        written.iter().map(|(path, content)| (path.clone(), content.clone().into_bytes())).collect();
    match state.save_new_files(&files, message).await {
        Ok(commit) => Ok((commit, written)),
        Err(error) => Err(match error.downcast_ref::<crate::models::PathConflict>() {
            // Made since the listing was read.
            Some(taken) => NotCreated::Refused(format!("{taken}, so nothing was written.")),
            None => match error.downcast_ref::<crate::models::BadPath>() {
                Some(bad) => NotCreated::Refused(bad.to_string()),
                // Under a task that is not there, deleted or moved since the listing was read.
                None => match error.downcast_ref::<crate::note_moves::Refused>() {
                    Some(orphaned) => NotCreated::Refused(orphaned.to_string()),
                    None => NotCreated::Failed(error),
                },
            },
        }),
    }
}

pub async fn create_task(
    state: &AppState,
    args: CreateTaskArgs,
) -> Result<CallToolResult, ErrorData> {
    let message = args.message.clone();
    match create_tasks(state, std::slice::from_ref(&args), &message).await {
        Ok((commit, mut written)) => {
            let (path, content) = written.remove(0);
            let version = git2::Oid::hash_object(git2::ObjectType::Blob, content.as_bytes())
                .map_err(|error| ErrorData::internal_error(error.to_string(), None))?;
            json_result(&CreatedTask {
                written: WriteOutput { path, commit: commit.to_string(), message },
                content,
                version: version.to_string(),
            })
        },
        Err(NotCreated::Refused(why)) => Ok(tool_error(why)),
        Err(NotCreated::Failed(e)) => {
            tracing::error!("MCP create_task failed: {:?}", e);
            Ok(tool_error(format!("The task could not be written: {e:#}")))
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A change made of an older version is made of the note as it stands where nothing it sets
    /// has changed since, whatever else has.
    #[test]
    fn a_change_reads_alike_where_nothing_it_sets_has_changed() {
        let made_of = "---\ntags: [work]\ntask:\n    status: {kind: todo}\n    estimate: 1h\n    due_by: 2031-03-10\n    start_at: 2031-03-01\n---\n\n# Report\n\nDraft.\n";
        let update = |json: serde_json::Value| -> UpdateTaskArgs {
            let mut json = json;
            json["path"] = "t.md".into();
            json["message"] = "Test".into();
            serde_json::from_value(json).unwrap()
        };
        let alike = |now: &str, json: serde_json::Value| reads_alike(made_of, now, &update(json), None);
        let dates_alike = |now: &str, json: serde_json::Value| reads_alike(made_of, now, &empty_update(), Some(&dates(json)));

        assert!(alike(made_of, serde_json::json!({"title": "New", "status": "done", "tags": []})));

        let estimated = made_of.replace("estimate: 1h", "estimate: 2h");
        assert!(alike(&estimated, serde_json::json!({"status": "done"})));
        assert!(!alike(&estimated, serde_json::json!({"estimate": "3h"})));
        assert!(!alike(&estimated, serde_json::json!({"clear_estimate": true})));
        // False clears nothing, as `update_task` reads it, so it sets nothing to compare.
        assert!(alike(&estimated, serde_json::json!({"status": "done", "clear_estimate": false})));
        let measured = estimated.replace("estimate: 2h", "estimate: 2h\n    importance: high\n    lead_time: 3d");
        assert!(alike(&measured, serde_json::json!({"status": "done", "clear_importance": false, "clear_lead_time": false})));

        // A status is one value, whichever of its fields a change names.
        let done = made_of.replace("{kind: todo}", "{kind: done, completed_at: 2031-03-09}");
        assert!(!alike(&done, serde_json::json!({"status": "todo"})));
        assert!(!alike(&done, serde_json::json!({"completion_note": "Shipped"})));
        assert!(alike(&done, serde_json::json!({"title": "New", "body": "Other."})));

        let retitled = made_of.replace("# Report", "# Final report");
        assert!(!alike(&retitled, serde_json::json!({"title": "New"})));
        assert!(alike(&retitled, serde_json::json!({"body": "Other.", "estimate": "2h"})));
        let rewritten = made_of.replace("Draft.", "Done.");
        assert!(!alike(&rewritten, serde_json::json!({"body": "Other."})));
        assert!(alike(&rewritten, serde_json::json!({"title": "New"})));

        // As YAML reads it, not as it is spelt.
        let respelt = made_of.replace("tags: [work]", "tags:\n    - work");
        assert!(alike(&respelt, serde_json::json!({"tags": ["home"]})));
        assert!(!alike(&made_of.replace("[work]", "[work, home]"), serde_json::json!({"tags": ["home"]})));

        let due = made_of.replace("due_by: 2031-03-10", "due_by: 2031-03-11");
        assert!(!dates_alike(&due, serde_json::json!({"due_by": "2031-03-12"})));
        assert!(!dates_alike(&due, serde_json::json!({"clear": ["due_by"]})));
        assert!(dates_alike(&due, serde_json::json!({"deadline": "2031-03-12"})));
        // `available_from` replaces `start_at`, so a change to either is in its way.
        let started = made_of.replace("start_at: 2031-03-01", "start_at: 2031-03-02");
        assert!(!dates_alike(&started, serde_json::json!({"available_from": "2031-03-03"})));
        assert!(dates_alike(&started, serde_json::json!({"deadline": "2031-03-12"})));
        let alarmed = made_of.replace("    start_at", "    alarms: {deadline: [-1d 09:00]}\n    start_at");
        assert!(!dates_alike(&alarmed, serde_json::json!({"due_by_alarms": ["-1h"]})));
        // Clearing a date leaves its alarms, which are cleared by name.
        assert!(dates_alike(&alarmed, serde_json::json!({"clear": ["deadline"]})));
        assert!(!dates_alike(&alarmed, serde_json::json!({"clear": ["deadline_alarms"]})));
    }

    #[test]
    fn changing_availability_removes_the_legacy_fallback() {
        let before = "---\ntask:\n    status: {kind: todo}\n    start_at: 2026-10-15\n---\n# T\n";
        let mut args: SetTaskDatesArgs = serde_json::from_value(serde_json::json!({"path": "unused", "message": "Test", "clear": ["available_from"]})).unwrap();
        let after = frontmatter::apply(before, &date_changes(&args, before).unwrap()).unwrap();
        assert!(!after.contains("start_at"));
        args.available_from = Some("2026-10-16".into());
        let after = frontmatter::apply(before, &date_changes(&args, before).unwrap()).unwrap();
        assert!(!after.contains("start_at"));
        assert!(after.contains("available_from: 2026-10-16"));
    }

    #[test]
    fn a_blank_optional_field_of_a_status_is_removed() {
        let before = "---\ntask:\n    status:\n        kind: waiting\n        waiting_for: a reply\n        contact: the vendor\n        expected_by: 2031-03-01\n---\n\n# T\n";
        let update = UpdateTaskArgs {
            status: Some("waiting".to_owned()),
            contact: Some(" ".to_owned()),
            expected_by: Some(String::new()),
            ..empty_update()
        };
        let after = changed(before, &update, None, StatusGiven::Merged).unwrap();
        assert_eq!(frontmatter::value(&after).unwrap()["task"]["status"], yaml("{kind: waiting, waiting_for: a reply}"));
        // What a status requires is not removed that way.
        let blank = |update: UpdateTaskArgs| changed(before, &update, None, StatusGiven::Merged).unwrap_err();
        assert!(blank(UpdateTaskArgs { status: Some("waiting".to_owned()), waiting_for: Some(" ".to_owned()), ..empty_update() }).starts_with("waiting_for cannot be blank"));
        assert!(blank(UpdateTaskArgs { status: Some("done".to_owned()), completed_at: Some(String::new()), ..empty_update() }).starts_with("completed_at cannot be blank"));
    }

    #[test]
    fn a_status_given_whole_keeps_nothing_of_the_one_it_replaces() {
        let before = "---\ntask:\n    status:\n        kind: waiting\n        waiting_for: a reply\n        contact: the vendor\n---\n\n# T\n";
        let update = UpdateTaskArgs {
            status: Some("waiting".to_owned()),
            waiting_for: Some("the parts".to_owned()),
            ..empty_update()
        };
        let merged = changed(before, &update, None, StatusGiven::Merged).unwrap();
        assert_eq!(frontmatter::value(&merged).unwrap()["task"]["status"], yaml("{kind: waiting, waiting_for: the parts, contact: the vendor}"));
        let whole = changed(before, &update, None, StatusGiven::Whole).unwrap();
        assert_eq!(frontmatter::value(&whole).unwrap()["task"]["status"], yaml("{kind: waiting, waiting_for: the parts}"));
        // And what its kind requires has to come with it.
        let bare = UpdateTaskArgs { status: Some("waiting".to_owned()), ..empty_update() };
        assert!(changed(before, &bare, None, StatusGiven::Merged).is_ok());
        assert!(changed(before, &bare, None, StatusGiven::Whole).unwrap_err().contains("needs waiting_for"));
    }

    /// A field of one status given with another, or with none, would not be written, though the
    /// call reported it made: `completed_at` alone, for work done yesterday, made a task in the
    /// backlog.
    #[test]
    fn a_field_of_another_status_is_refused_not_left_out() {
        let create = |json: serde_json::Value| {
            let mut args = json;
            args["title"] = "T".into();
            args["message"] = "m".into();
            composed(&serde_json::from_value(args).unwrap())
        };
        let refused = create(serde_json::json!({"completed_at": "2026-12-14"})).unwrap_err();
        assert!(refused.contains("completed_at") && refused.contains("`done`"), "{refused}");
        assert!(create(serde_json::json!({"status": "todo", "waiting_for": "a reply"})).unwrap_err().contains("waiting_for"));
        assert!(create(serde_json::json!({"status": "done", "completed_at": "2026-12-14"})).is_ok());

        let before = "---\ntask:\n    status: {kind: waiting, waiting_for: a reply}\n---\n\n# T\n";
        let change = |update: UpdateTaskArgs| changed(before, &update, None, StatusGiven::Merged);
        for update in [
            UpdateTaskArgs { contact: Some("the vendor".into()), importance: Some(Importance::High), ..empty_update() },
            UpdateTaskArgs { status: Some("blocked".into()), blocked_by: Some("x".into()), contact: Some("the vendor".into()), ..empty_update() },
            UpdateTaskArgs { status: Some("waiting".into()), review_at: Some("2026-12-20".into()), ..empty_update() },
        ] {
            let refused = change(update).unwrap_err();
            assert!(refused.contains("belongs to"), "{refused}");
        }
        // Blank, one asks nothing of a status it does not belong to.
        assert!(change(UpdateTaskArgs { status: Some("done".into()), contact: Some(String::new()), ..empty_update() }).is_ok());
        assert!(change(UpdateTaskArgs { status: Some("waiting".into()), contact: Some("the vendor".into()), ..empty_update() }).is_ok());
    }

    /// `body` replaces what was under the title when the note was read, as update_note replaces
    /// a whole note, so it is made only of the version read: what the web app wrote there since
    /// would otherwise go, unseen, with the rest of the old body.
    #[test]
    fn a_body_is_replaced_only_at_the_version_read() {
        let args = |json: serde_json::Value| -> UpdateTaskArgs {
            let mut args = json;
            args["path"] = ".tasks/00000001-0000-4000-8000-000000000000.md".into();
            args["message"] = "m".into();
            serde_json::from_value(args).expect("update_task takes these")
        };
        let now = "---\ntask:\n    status: {kind: done}\n---\n\n# Report\n\nDraft.\n";
        let read = "\"0123\"";
        // The version a model read before the status was changed in the web app.
        let made_of = |version: &str| (version == "\"4567\"").then(|| now.replace("{kind: done}", "{kind: todo}").into_bytes());
        let check = |json: serde_json::Value| {
            let args = args(json);
            check_version(&args.path, args.version.as_deref(), &args, None, (read, now), &made_of)
        };
        assert!(check(serde_json::json!({"body": "New."})).unwrap_err().contains("`version`"));
        for version in ["0123", "\"0123\""] {
            assert!(check(serde_json::json!({"body": "New.", "version": version})).is_ok(), "{version}");
        }
        // Of the version before the status changed: the body is as it was then, the status not.
        assert!(check(serde_json::json!({"body": "New.", "version": "4567"})).is_ok());
        assert!(check(serde_json::json!({"status": "in_progress", "version": "4567"})).unwrap_err().contains("changed since"));
        assert!(check(serde_json::json!({"body": "New.", "version": "89ab"})).unwrap_err().contains("changed since"));
        // A body stands apart from the title, which it keeps: one retitled since is no bar to it,
        // and one whose text under the title changed since is.
        let made_of = |version: &str| match version {
            "\"retitled\"" => Some(now.replace("# Report", "# Draft report").into_bytes()),
            "\"rewritten\"" => Some(now.replace("Draft.", "Outline.").into_bytes()),
            _ => None,
        };
        let check = |json: serde_json::Value| {
            let args = args(json);
            check_version(&args.path, args.version.as_deref(), &args, None, (read, now), &made_of)
        };
        assert!(check(serde_json::json!({"body": "New.", "version": "retitled"})).is_ok());
        assert!(check(serde_json::json!({"body": "New.", "version": "rewritten"})).unwrap_err().contains("changed since"));
        // Required for the rest too, as the web app names one with every change.
        assert!(check(serde_json::json!({"title": "New"})).unwrap_err().contains("`version`"));
        assert!(check(serde_json::json!({"title": "New", "version": "89ab"})).is_err());
    }

    /// A change made again with the version it was first made of, as a client makes one whose
    /// answer was lost, finds the note saying all of it: nothing is written, and the call is told
    /// so rather than that the task changed since, when what changed was its own doing. A change
    /// the note does not already say is still held to the version.
    #[test]
    fn a_change_made_again_is_not_taken_for_one_made_since() {
        let before = "---\ntask:\n    status: {kind: todo}\n    due_by: 2031-03-10\n---\n\n# Report\n\nDraft.\n";
        let made_of = |version: &str| (version == "\"before\"").then(|| before.as_bytes().to_vec());
        let complete = UpdateTaskArgs { status: Some("done".into()), ..empty_update() };
        let due = dates(serde_json::json!({"due_by": "2031-03-20"}));
        let check = |now: &str, update: &UpdateTaskArgs, dates: Option<&SetTaskDatesArgs>| {
            check_version("t.md", Some("before"), update, dates, ("\"now\"", now), &made_of)
        };

        let completed = changed(before, &complete, None, StatusGiven::Merged).unwrap();
        assert!(check(&completed, &complete, None).is_ok());
        assert_eq!(changed(&completed, &complete, None, StatusGiven::Merged).unwrap(), completed);
        let moved = changed(before, &empty_update(), Some(&due), StatusGiven::Merged).unwrap();
        assert!(check(&moved, &empty_update(), Some(&due)).is_ok());

        let held = before.replace("{kind: todo}", "{kind: on_hold, hold_reason: Waiting on the budget}");
        assert!(check(&held, &complete, None).unwrap_err().contains("changed since"));
        let other = dates(serde_json::json!({"due_by": "2031-03-25"}));
        assert!(check(&moved, &empty_update(), Some(&other)).unwrap_err().contains("changed since"));
    }

    /// read_note hands over no more than `MAX_NOTE_BYTES` of a note, with its version all the
    /// same, and list_tasks gives the version of every task: a body made of what was read of a
    /// longer one would delete the rest, unseen, whichever version it named.
    #[test]
    fn a_body_is_refused_for_a_note_read_note_does_not_return_whole() {
        use super::super::tools::MAX_NOTE_BYTES;
        let note = |len: usize| {
            let head = "---\ntask:\n    status: {kind: todo}\n---\n\n# Long\n\n";
            format!("{head}{}", "x".repeat(len - head.len()))
        };
        let args = |json: serde_json::Value| -> UpdateTaskArgs {
            let mut args = json;
            args["path"] = "t.md".into();
            args["message"] = "m".into();
            args["version"] = "0123".into();
            serde_json::from_value(args).expect("update_task takes these")
        };
        let refused = check_body_read_whole("t.md", &note(MAX_NOTE_BYTES + 1), &args(serde_json::json!({"body": "x"})))
            .unwrap_err();
        assert!(refused.contains("cannot have been read whole"), "{refused}");
        // What read_note returns whole, and what else a call sets of a longer note, are not held.
        assert!(check_body_read_whole("t.md", &note(MAX_NOTE_BYTES), &args(serde_json::json!({"body": "x"}))).is_ok());
        for json in [serde_json::json!({"status": "done"}), serde_json::json!({"title": "Shorter"})] {
            assert!(check_body_read_whole("t.md", &note(MAX_NOTE_BYTES + 1), &args(json)).is_ok());
        }
    }

    /// complete_task, cancel_task and set_task_dates name the version they were made of, and are
    /// held to it as update_task is, for what each sets: a status whole, or the dates and alarms
    /// named.
    #[test]
    fn a_status_or_a_date_is_changed_only_where_it_reads_as_in_the_version_named() {
        let now = "---\ntask:\n    status: {kind: in_progress}\n    due_by: 2031-03-10\n    estimate: 2h\n---\n\n# Report\n\nDraft.\n";
        let read = "\"now\"";
        let made_of = |version: &str| match version {
            // Read before the estimate changed, which none of these sets.
            "\"estimated\"" => Some(now.replace("2h", "1h").into_bytes()),
            // Read before the task was started in the web app.
            "\"started\"" => Some(now.replace("in_progress", "todo").into_bytes()),
            // Read before its due date moved.
            "\"moved\"" => Some(now.replace("2031-03-10", "2031-03-01").into_bytes()),
            _ => None,
        };
        let status = |kind: &str, version: &str| {
            let update = UpdateTaskArgs { status: Some(kind.to_owned()), ..empty_update() };
            check_version("t.md", Some(version), &update, None, (read, now), &made_of)
        };
        for kind in ["done", "canceled"] {
            assert!(status(kind, "now").is_ok());
            assert!(status(kind, "estimated").is_ok());
            assert!(status(kind, "moved").is_ok());
            assert!(status(kind, "started").unwrap_err().contains("changed since"));
            assert!(status(kind, "unknown").unwrap_err().contains("changed since"));
        }
        let dated = |json: serde_json::Value, version: Option<&str>| {
            check_version("t.md", version, &empty_update(), Some(&dates(json)), (read, now), &made_of)
        };
        let due = || serde_json::json!({"due_by": "2031-03-20"});
        assert!(dated(due(), Some("estimated")).is_ok());
        assert!(dated(due(), Some("started")).is_ok());
        assert!(dated(due(), Some("moved")).unwrap_err().contains("changed since"));
        assert!(dated(serde_json::json!({"clear": ["due_by"]}), Some("moved")).is_err());
        assert!(dated(serde_json::json!({"due_by_alarms": ["-1d 09:00"]}), Some("moved")).is_ok());
        assert!(dated(serde_json::json!({"deadline": "2031-04-01"}), Some("moved")).is_ok());
        // Naming none, a change is refused, as the web app names one with every change, and a
        // blank one names none: nothing has changed since it.
        assert!(dated(due(), None).unwrap_err().contains("`version`"));
        for blank in ["", "  ", "\"\""] {
            let refused = status("done", blank).unwrap_err();
            assert!(refused.contains("`version`") && !refused.contains("changed since"), "{blank:?}: {refused}");
        }
    }

    #[test]
    fn a_title_and_a_body_are_changed_where_they_stand() {
        let before = "---\n# why\ntask:\n    status: {kind: todo}\n---\n\n# Old\n\nFirst.\n";
        assert_eq!(retitled(before, None, None).unwrap(), before);
        assert_eq!(retitled(before, Some("New"), None).unwrap(), before.replace("# Old", "# New"));
        assert_eq!(
            retitled(before, Some("New"), Some("Second.\n")).unwrap(),
            "---\n# why\ntask:\n    status: {kind: todo}\n---\n\n# New\n\nSecond.\n",
        );
        // A new task is laid out the same way, from nothing.
        assert_eq!(retitled("", Some(" Title "), Some("Body.")).unwrap(), "# Title\n\nBody.\n");
        assert_eq!(retitled("", Some("Title"), Some(" \n")).unwrap(), "# Title\n");
        assert_eq!(retitled("", Some("Title"), None).unwrap(), "# Title\n");
        assert!(retitled("", Some(" "), None).unwrap_err().starts_with("A task needs a title"));
        assert!(retitled(before, Some("a\nb"), None).unwrap_err().starts_with("A title is one line"));
    }

    #[test]
    fn tags_are_written_trimmed_and_once_each() {
        let tags = |list: &[&str]| tag_list(&list.iter().map(|tag| (*tag).to_owned()).collect::<Vec<_>>());
        assert_eq!(tags(&[" work ", "home", "work"]).unwrap(), yaml("[work, home]"));
        assert_eq!(tags(&[]).unwrap(), yaml("[]"));
        assert_eq!(tags(&["work", " "]), Err("A tag is blank. Leave it out of `tags`.".to_owned()));
        let before = "---\ntags: [old] # kept\ntask:\n    status: {kind: todo}\n---\n\n# T\n";
        let after = frontmatter::apply(before, &[Change::set(&["tags"], tags(&["a", "b"]).unwrap())]).unwrap();
        assert_eq!(frontmatter::value(&after).unwrap()["tags"], yaml("[a, b]"));
        assert!(after.ends_with("task:\n    status: {kind: todo}\n---\n\n# T\n"));
    }

    #[test]
    fn a_new_task_is_written_only_inside_the_task_tree() {
        let uuid = "6f1c2c1e-2b1a-4d6e-9f3a-1b2c3d4e5f60";
        let parent = "0b7e8a52-3c4d-4e5f-8a6b-7c8d9e0f1a2b";
        assert_eq!(new_task_path(Some(&format!(".tasks/report-{uuid}.md"))), Ok(format!(".tasks/report-{uuid}.md")));
        for inside in [format!(".tasks/{parent}/{uuid}.md"), format!(".tasks/{parent}/{parent}/report-{uuid}.md")] {
            assert_eq!(new_task_path(Some(&inside)).as_ref(), Ok(&inside));
        }
        // Outside `.tasks/` the naming is no guide, so only the tree's own check catches these.
        for outside in [format!("notes/{uuid}.md"), format!("{uuid}.md"), format!(".events/{uuid}.md"), format!(".tasks{uuid}.md")] {
            assert!(new_task_path(Some(&outside)).unwrap_err().contains("not in the task tree"), "{outside}");
        }
        // Under it, the destination rules refuse a misnamed one first, saying what the name lacks.
        assert!(new_task_path(Some(".tasks/report.md")).unwrap_err().contains("does not end with a UUIDv4"));
        assert!(new_task_path(Some(&format!(".tasks/directory/{uuid}.md"))).unwrap_err().contains("\"directory\" is not a UUIDv4"));
        assert!(crate::tasks::in_task_tree(&new_task_path(None).unwrap()));
        assert_eq!(task_path(format!(".tasks/{uuid}.md")), Ok(format!(".tasks/{uuid}.md")));
        assert_eq!(task_path(format!(".tasks/{uuid}.txt")), Ok(format!(".tasks/{uuid}.txt")));
        for file in [format!(".tasks/{uuid}.svg"), format!(".tasks/{uuid}.png"), format!(".tasks/{uuid}.json"), format!(".tasks/{uuid}")] {
            assert!(task_path(file.clone()).unwrap_err().contains("not a note"), "{file}");
        }
    }

    #[test]
    fn a_new_task_is_a_markdown_note() {
        let uuid = "6f1c2c1e-2b1a-4d6e-9f3a-1b2c3d4e5f60";
        for attachment in [format!(".tasks/{uuid}.png"), format!(".tasks/{uuid}.txt"), format!(".tasks/{uuid}"), format!(".tasks/{uuid}.MD")] {
            assert!(new_task_path(Some(&attachment)).unwrap_err().contains("not a Markdown note"), "{attachment}");
        }
        assert!(new_task_path(None).unwrap().ends_with(".md"));
    }

    #[test]
    fn a_new_task_takes_no_uuid_another_task_has() {
        let uuid = "6f1c2c1e-2b1a-4d6e-9f3a-1b2c3d4e5f60";
        let other = "0b7e8a52-3c4d-4e5f-8a6b-7c8d9e0f1a2b";
        let entries = [
            ListEntry::note(&format!(".tasks/{other}/report-{uuid}.md"), "task: {status: {kind: todo}}"),
            // Outside the tree a file names no task, whatever it is called.
            ListEntry::note(&format!("notes/{other}.md"), "{}"),
        ];
        // Wherever in the tree, after whatever prefix and in either case.
        for path in [format!(".tasks/{uuid}.md"), format!(".tasks/draft-{}.md", uuid.to_uppercase())] {
            assert_eq!(sharing_uuid(&path, &entries).map(|entry| &entry.path), Some(&entries[0].path), "{path}");
        }
        // The directory a subtask is in names its parent, which is not the subtask's UUID.
        assert!(sharing_uuid(&format!(".tasks/{other}.md"), &entries).is_none());
    }

    #[test]
    fn task_dates_are_accepted_only_as_they_are_written() {
        // Urgency reads a time without its offset, in moried's zone, but nothing writes one.
        for date in ["2026-02-30", "2026-13-01", "2026-10-15 12:00", ""] {
            assert!(validate_task_date("deadline", date).is_err());
        }
        for date in ["2026-10-15", "2026-10-15 12:00+09:00", "2026-10-15T12:00:00Z"] {
            assert!(validate_task_date("deadline", date).is_ok());
        }
        // Urgency reads these too, but the calendar draws none of them and no alarm rings.
        for date in ["2026-10-15T12:00:00.000Z", " 2026-12-01", "0050-01-01"] {
            assert!(validate_task_date("deadline", date).is_err(), "{date:?}");
        }
    }

    /// What is checked is what is written: a date padded with white space is refused, not trimmed.
    #[test]
    fn a_padded_date_is_refused_rather_than_written() {
        let args: SetTaskDatesArgs = serde_json::from_value(
            serde_json::json!({ "path": "unused", "message": "Test", "due_by": " 2026-12-01" }),
        )
        .unwrap();
        let error = date_changes(&args, "---\ntask:\n    status: {kind: todo}\n---\n").unwrap_err();
        assert!(error.contains("white space"), "{error}");
    }

    fn args(path: &str) -> UpdateTaskArgs {
        UpdateTaskArgs {
            path: path.to_owned(),
            message: "m".to_owned(),
            ..empty_update()
        }
    }

    fn apply(text: &str, changes: &[Change]) -> String {
        frontmatter::apply(text, changes).expect("the edit should apply")
    }

    const TASK: &str = "---\n\
                        tags:\n    - work\n\
                        task:\n\
                        \x20   status:\n\
                        \x20       kind: waiting\n\
                        \x20       waiting_for: a reply\n\
                        \x20       contact: someone\n\
                        \x20   progress: 20\n\
                        \x20   importance: 3\n\
                        \x20   urgency: 2\n\
                        \x20   scheduled_dates: []\n\
                        ---\n\n# A task\n";

    /// Every member of the union has `additionalProperties: false`, so a task that moves from
    /// `waiting` to `todo` carrying its old `waiting_for` is not a valid task.
    #[test]
    fn changing_status_takes_the_old_status_keys_with_it() {
        let changes = status_changes(&args("t.md"), "todo", None, StatusGiven::Merged).expect("todo needs nothing");
        let edited = apply(TASK, &changes);
        assert!(edited.contains("        kind: todo\n"), "{edited}");
        assert!(!edited.contains("waiting_for"), "{edited}");
        assert!(!edited.contains("contact"), "{edited}");
        // Everything outside the status block is untouched.
        assert!(edited.contains("    progress: 20\n"));
        assert!(edited.contains("tags:\n    - work\n"));
        assert!(edited.ends_with("---\n\n# A task\n"));
    }

    #[test]
    fn a_status_that_needs_a_companion_key_says_so() {
        for (kind, wanted) in [
            ("waiting", "waiting_for"),
            ("blocked", "blocked_by"),
            ("on_hold", "hold_reason"),
            ("canceled", "cancel_reason"),
        ] {
            let error = status_changes(&args("t.md"), kind, None, StatusGiven::Merged)
                .expect_err("{kind} should require its companion");
            assert!(error.contains(wanted), "{kind}: {error}");
        }
        // And the three that need nothing.
        assert!(status_changes(&args("t.md"), "backlog", None, StatusGiven::Merged).is_ok());
        assert!(status_changes(&args("t.md"), "todo", None, StatusGiven::Merged).is_ok());
        assert!(status_changes(&args("t.md"), "in_progress", None, StatusGiven::Merged).is_ok());
        assert!(status_changes(&args("t.md"), "procrastinating", None, StatusGiven::Merged).is_err());
    }

    /// The task editor will not save a status whose required field is blank, so neither given
    /// blank nor kept blank from the note does it count as given.
    #[test]
    fn a_blank_companion_key_is_no_companion() {
        for (kind, blank) in [
            ("waiting", UpdateTaskArgs { waiting_for: Some(String::new()), ..args("t.md") }),
            ("blocked", UpdateTaskArgs { blocked_by: Some("  ".into()), ..args("t.md") }),
            ("on_hold", UpdateTaskArgs { hold_reason: Some("\t".into()), ..args("t.md") }),
            ("canceled", UpdateTaskArgs { cancel_reason: Some(String::new()), ..args("t.md") }),
        ] {
            let error = status_changes(&blank, kind, None, StatusGiven::Merged).expect_err(kind);
            assert!(error.contains("blank"), "{kind}: {error}");
        }
        let waiting = "---\ntask:\n    status:\n        kind: waiting\n        waiting_for: ''\n---\n";
        let current = frontmatter::value(waiting).unwrap()["task"]["status"].as_mapping().cloned();
        let error = status_changes(&args("t.md"), "waiting", current.as_ref(), StatusGiven::Merged).expect_err("kept blank");
        assert!(error.contains("waiting_for"), "{error}");
        let given = UpdateTaskArgs { waiting_for: Some("the parts".into()), ..args("t.md") };
        assert!(status_changes(&given, "waiting", current.as_ref(), StatusGiven::Merged).is_ok());
    }

    /// Completing a done task again, or cancelling a canceled one, keeps the record of when and
    /// how, and changes only what is given.
    #[test]
    fn setting_the_status_a_task_has_keeps_its_record() {
        let done = "---\ntask:\n    status:\n        kind: done\n        completed_at: 2020-01-01 10:00:00+09:00\n        completion_note: shipped\n---\n";
        let current = |text: &str| frontmatter::value(text).unwrap()["task"]["status"].as_mapping().cloned();
        let again = status_changes(&args("t.md"), "done", current(done).as_ref(), StatusGiven::Merged).expect("done again");
        assert_eq!(apply(done, &again), done, "nothing to change");
        let noted = UpdateTaskArgs { completion_note: Some("shipped twice".into()), ..args("t.md") };
        let edited = apply(done, &status_changes(&noted, "done", current(done).as_ref(), StatusGiven::Merged).unwrap());
        assert_eq!(edited, done.replace("note: shipped", "note: shipped twice"));

        let canceled = "---\ntask:\n    status:\n        kind: canceled\n        canceled_at: 2020-01-01\n        cancel_reason: moot\n---\n";
        assert!(status_changes(&args("t.md"), "canceled", current(canceled).as_ref(), StatusGiven::Merged).is_ok(), "the reason is kept");
        let at = UpdateTaskArgs { canceled_at: Some("2020-01-02".into()), ..args("t.md") };
        assert_eq!(apply(canceled, &status_changes(&at, "canceled", current(canceled).as_ref(), StatusGiven::Merged).unwrap()), canceled.replace("2020-01-01", "2020-01-02"));
        // Another kind still starts afresh.
        let reopened = apply(done, &status_changes(&args("t.md"), "todo", current(done).as_ref(), StatusGiven::Merged).unwrap());
        assert!(!reopened.contains("completed_at"), "{reopened}");
    }

    #[test]
    fn a_task_tool_edits_only_the_task_tree() {
        let uuid = "4955857d-3267-4b94-83f2-538a428970d7";
        assert!(task_path(format!(".tasks/report-{uuid}.md")).is_ok());
        assert!(task_path(format!(".tasks/{uuid}/{uuid}.md")).is_ok());
        for outside in [format!("notes/{uuid}.md"), "ideas.md".to_owned(), ".tasks/report.md".to_owned()] {
            assert!(task_path(outside.clone()).unwrap_err().contains("task tree"), "{outside}");
        }
    }

    /// The status's own dates follow the notes' convention, as the arguments describe them.
    #[test]
    fn a_status_date_is_a_date_or_a_datetime_carrying_its_offset() {
        for (kind, bad) in [
            ("done", UpdateTaskArgs { completed_at: Some("yesterday-ish".into()), ..args("t.md") }),
            ("done", UpdateTaskArgs { completed_at: Some("2026-03-15 18:17".into()), ..args("t.md") }),
            ("canceled", UpdateTaskArgs { canceled_at: Some("2026-02-30".into()), cancel_reason: Some("moot".into()), ..args("t.md") }),
            ("waiting", UpdateTaskArgs { waiting_for: Some("a reply".into()), follow_up_at: Some("next week".into()), ..args("t.md") }),
            ("on_hold", UpdateTaskArgs { hold_reason: Some("later".into()), review_at: Some("soon".into()), ..args("t.md") }),
        ] {
            assert!(status_changes(&bad, kind, None, StatusGiven::Merged).is_err(), "{kind}");
        }
        let good = UpdateTaskArgs { waiting_for: Some("a reply".into()), expected_by: Some("2026-03-15".into()), follow_up_at: Some("2026-03-16 09:00:00+09:00".into()), ..args("t.md") };
        assert!(status_changes(&good, "waiting", None, StatusGiven::Merged).is_ok());
    }

    #[test]
    fn done_and_canceled_stamp_themselves_when_no_time_is_given() {
        let changes = status_changes(&args("t.md"), "done", None, StatusGiven::Merged).expect("done defaults its time");
        let edited = apply(TASK, &changes);
        let stamped = edited
            .lines()
            .find(|line| line.contains("completed_at:"))
            .expect("a completed_at was written");
        // Local wall clock carrying its own offset, which is what the notes use and what a bare
        // datetime cannot express.
        let value = stamped.split_once("completed_at: ").unwrap().1;
        assert!(
            chrono::DateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S%:z").is_ok(),
            "{value:?} is not a datetime carrying an offset",
        );
    }

    #[test]
    fn legacy_arguments_are_refused_and_named_importance_is_checked() {
        for (key, value) in [("urgency", serde_json::json!(3)), ("progress", serde_json::json!(50)), ("scheduled_dates", serde_json::json!([])), ("start_at", serde_json::json!("2026-10-01"))] {
            let mut args = serde_json::json!({ "title": "T", "message": "create" });
            args[key] = value;
            assert!(serde_json::from_value::<CreateTaskArgs>(args).is_err(), "accepted {key}");
        }
        assert!(serde_json::from_value::<CreateTaskArgs>(serde_json::json!({"title":"T", "message":"m", "importance":3})).is_err());
        let mut a = args("t.md");
        a.importance = Some(Importance::High);
        assert!(apply(TASK, &measure_changes(&a).unwrap()).contains("importance: high"));
        a.lead_time = Some("-2w".into());
        assert!(measure_changes(&a).is_err());
        let mut a = args("t.md");
        a.estimate = Some(" 1h 30m ".into());
        assert!(apply(TASK, &measure_changes(&a).unwrap()).contains("estimate: 1h 30m"));
        a.estimate = Some("2d".into());
        assert!(measure_changes(&a).is_err());
        let estimated = apply(TASK, &measure_changes(&UpdateTaskArgs { estimate: Some("2h".into()), ..args("t.md") }).unwrap());
        let cleared = apply(&estimated, &measure_changes(&UpdateTaskArgs { clear_estimate: Some(true), ..args("t.md") }).unwrap());
        assert_eq!(cleared, TASK);
    }

    fn dates(json: serde_json::Value) -> SetTaskDatesArgs {
        let mut args = json;
        args["path"] = "t.md".into();
        args["message"] = "m".into();
        serde_json::from_value(args).expect("valid arguments")
    }

    fn alarms_of(note: &str) -> serde_yaml::Value {
        frontmatter::value(note).expect("valid YAML")["task"]["alarms"].clone()
    }

    fn yaml(text: &str) -> serde_yaml::Value {
        serde_yaml::from_str(text).unwrap()
    }

    /// The alarms of a date are a mapping under `task`, which a task written before alarms existed
    /// does not have.
    #[test]
    fn the_alarms_of_a_date_are_written_under_task_alarms() {
        let args = dates(serde_json::json!({
            "due_by_alarms": ["09:00"],
            "deadline_alarms": ["-1d 18:00", "-2h"],
        }));
        let edited = apply(TASK, &date_changes(&args, TASK).expect("valid changes"));
        assert!(edited.contains("    alarms:\n"), "{edited}");
        assert_eq!(alarms_of(&edited), yaml("{ due_by: ['09:00'], deadline: ['-1d 18:00', '-2h'] }"));
        // Everything else about the task is where it was.
        assert!(edited.contains("        waiting_for: a reply\n"));
        assert!(edited.contains("    scheduled_dates: []\n"));
    }

    #[test]
    fn the_alarms_of_a_date_can_silence_it_or_be_cleared() {
        let silenced = apply(TASK, &date_changes(&dates(serde_json::json!({ "due_by_alarms": [] })), TASK).unwrap());
        assert_eq!(alarms_of(&silenced), yaml("{ due_by: [] }"));

        // The only one goes with `alarms` itself, so the note is as it was before there were any.
        let clear = |what: &str| dates(serde_json::json!({ "clear": [what] }));
        let cleared = apply(&silenced, &date_changes(&clear("due_by_alarms"), &silenced).unwrap());
        assert_eq!(cleared, TASK);

        // With another left, only its own goes.
        let both = apply(
            TASK,
            &date_changes(&dates(serde_json::json!({ "due_by_alarms": ["09:00"], "deadline_alarms": [] })), TASK).unwrap(),
        );
        let cleared = apply(&both, &date_changes(&clear("due_by_alarms"), &both).unwrap());
        assert_eq!(alarms_of(&cleared), yaml("{ deadline: [] }"));
        let cleared = apply(
            &both,
            &date_changes(&dates(serde_json::json!({ "clear": ["due_by_alarms", "deadline_alarms"] })), &both).unwrap(),
        );
        assert_eq!(cleared, TASK);

        // A note with none has nothing to clear, and clearing a date does not name its alarms.
        assert!(date_changes(&clear("due_by_alarms"), TASK).is_ok());
        assert!(date_changes(&clear("due_by"), TASK).is_ok());
        assert!(date_changes(&clear("alarms"), TASK).is_err());
    }

    /// A request that clears a date and sets it in the same call means to set it, so what it
    /// clears is removed before what it sets is written, whichever of the two comes first in the
    /// arguments. The note has to hold them already: the editor drops a removal of what is not
    /// there before it starts.
    #[test]
    fn what_a_request_clears_goes_before_what_it_sets() {
        let had = apply(
            TASK,
            &date_changes(&dates(serde_json::json!({ "due_by": "2026-09-01", "deadline_alarms": ["-2h"] })), TASK)
                .expect("valid changes"),
        );
        let args = dates(serde_json::json!({
            "due_by": "2026-10-01",
            "deadline_alarms": ["-1h"],
            "clear": ["due_by", "deadline_alarms"],
        }));
        let edited = apply(&had, &date_changes(&args, &had).expect("valid changes"));
        assert!(edited.contains("    due_by: 2026-10-01\n"), "{edited}");
        assert_eq!(alarms_of(&edited), yaml("{ deadline: ['-1h'] }"));
    }

    #[test]
    fn an_alarm_that_is_not_one_is_refused_for_a_date_as_for_an_event() {
        let error = date_changes(&dates(serde_json::json!({ "deadline_alarms": ["2h"] })), TASK)
            .expect_err("a sign is required");
        assert!(error.contains("needs a sign"), "{error}");
    }

}
