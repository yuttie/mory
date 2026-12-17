//! A task changed or made as the web app asks for it: the body of `POST /v2/task-changes` and
//! `POST /v2/tasks`, put into what the task tools take, so that what a change checks and writes
//! is `mcp::task_tools::changed` and `composed` for both.
//!
//! The web app's task editor holds a whole task, where a tool is given the few things to change:
//! it sends only the fields that differ from the note it read, a status whole rather than as the
//! fields to add to the one there, and what it emptied by name, in `clear`. Its interface is its
//! own; what comes of a change is not.

use serde::{Deserialize, Serialize};

use crate::mcp::task_tools::{
    changed, create_tasks, reads_alike, task_path, CreateTaskArgs, Importance, NotCreated,
    SetTaskDatesArgs, StatusGiven, UpdateTaskArgs,
};
use crate::models::AppState;

/// A status as the editor holds one: its kind, with every field it is to carry.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusBody {
    pub kind: String,
    #[serde(default)]
    pub waiting_for: Option<String>,
    #[serde(default)]
    pub expected_by: Option<String>,
    #[serde(default)]
    pub contact: Option<String>,
    #[serde(default)]
    pub follow_up_at: Option<String>,
    #[serde(default)]
    pub blocked_by: Option<String>,
    #[serde(default)]
    pub hold_reason: Option<String>,
    #[serde(default)]
    pub review_at: Option<String>,
    #[serde(default)]
    pub completed_at: Option<String>,
    #[serde(default)]
    pub completion_note: Option<String>,
    #[serde(default)]
    pub canceled_at: Option<String>,
    #[serde(default)]
    pub cancel_reason: Option<String>,
}

/// What a task is to hold: all of a new one, or of one there already, only what changes.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct TaskBody {
    pub title: Option<String>,
    pub body: Option<String>,
    pub tags: Option<Vec<String>>,
    pub status: Option<StatusBody>,
    pub importance: Option<Importance>,
    pub lead_time: Option<String>,
    pub estimate: Option<String>,
    pub available_from: Option<String>,
    pub due_by: Option<String>,
    pub deadline: Option<String>,
    pub due_by_alarms: Option<Vec<String>>,
    pub deadline_alarms: Option<Vec<String>>,
    /// What to remove from a task there already: any of `CLEARABLE`.
    pub clear: Vec<String>,
}

/// What `clear` may name: the three `update_task` clears, and the five `set_task_dates` does.
const MEASURES: [&str; 3] = ["importance", "lead_time", "estimate"];
const DATES: [&str; 5] = ["available_from", "due_by", "deadline", "due_by_alarms", "deadline_alarms"];

impl TaskBody {
    fn update(&self) -> Result<UpdateTaskArgs, String> {
        if let Some(unknown) = self.clear.iter().find(|key| !MEASURES.contains(&key.as_str()) && !DATES.contains(&key.as_str())) {
            return Err(format!(
                "{unknown:?} cannot be cleared. Clear one of: {}.",
                MEASURES.iter().chain(&DATES).copied().collect::<Vec<_>>().join(", "),
            ));
        }
        let cleared = |key: &str| self.clear.iter().any(|name| name == key).then_some(true);
        let status = self.status.clone().unwrap_or_default();
        Ok(UpdateTaskArgs {
            path: String::new(),
            message: String::new(),
            // `change` holds the note to the version the web app names.
            version: None,
            status: self.status.as_ref().map(|status| status.kind.clone()),
            waiting_for: status.waiting_for,
            expected_by: status.expected_by,
            contact: status.contact,
            follow_up_at: status.follow_up_at,
            blocked_by: status.blocked_by,
            hold_reason: status.hold_reason,
            review_at: status.review_at,
            completed_at: status.completed_at,
            completion_note: status.completion_note,
            canceled_at: status.canceled_at,
            cancel_reason: status.cancel_reason,
            title: self.title.clone(),
            body: self.body.clone(),
            tags: self.tags.clone(),
            importance: self.importance.clone(),
            clear_importance: cleared("importance"),
            lead_time: self.lead_time.clone(),
            clear_lead_time: cleared("lead_time"),
            estimate: self.estimate.clone(),
            clear_estimate: cleared("estimate"),
        })
    }

    fn dates(&self) -> SetTaskDatesArgs {
        SetTaskDatesArgs {
            path: String::new(),
            message: String::new(),
            // `change` holds the note to the version the web app names.
            version: None,
            available_from: self.available_from.clone(),
            due_by: self.due_by.clone(),
            deadline: self.deadline.clone(),
            due_by_alarms: self.due_by_alarms.clone(),
            deadline_alarms: self.deadline_alarms.clone(),
            clear: Some(self.clear.iter().filter(|key| DATES.contains(&key.as_str())).cloned().collect()),
        }
    }

    /// The note `text` as this leaves it: `changed`, of a status given whole.
    pub fn applied(&self, text: &str) -> Result<String, String> {
        changed(text, &self.update()?, Some(&self.dates()), StatusGiven::Whole)
    }

    /// Whether this means the same made of `now` as of `made_of`: `task_tools::reads_alike`.
    fn reads_alike(&self, made_of: &str, now: &str) -> Result<bool, String> {
        Ok(reads_alike(made_of, now, &self.update()?, Some(&self.dates())))
    }

    /// This as a new task at `path`, or at a path made for it.
    fn new_task(&self, path: Option<String>) -> Result<CreateTaskArgs, String> {
        if !self.clear.is_empty() {
            return Err("A new task has nothing to clear.".to_owned());
        }
        let update = self.update()?;
        Ok(CreateTaskArgs {
            title: self.title.clone().unwrap_or_default(),
            message: String::new(),
            path,
            body: self.body.clone(),
            tags: self.tags.clone(),
            status: update.status,
            importance: update.importance,
            lead_time: update.lead_time,
            estimate: update.estimate,
            available_from: self.available_from.clone(),
            due_by: self.due_by.clone(),
            deadline: self.deadline.clone(),
            due_by_alarms: self.due_by_alarms.clone(),
            deadline_alarms: self.deadline_alarms.clone(),
            waiting_for: update.waiting_for,
            expected_by: update.expected_by,
            contact: update.contact,
            follow_up_at: update.follow_up_at,
            blocked_by: update.blocked_by,
            hold_reason: update.hold_reason,
            review_at: update.review_at,
            completed_at: update.completed_at,
            completion_note: update.completion_note,
            canceled_at: update.canceled_at,
            cancel_reason: update.cancel_reason,
        })
    }
}

/// A task as it was written: its path, the note there, and that note's version, which the next
/// change of it names.
#[derive(Debug, Serialize)]
pub struct Written {
    pub path: String,
    pub version: String,
    pub content: String,
}

/// The version of a note holding `content`: its blob's ID, as the files API's ETag gives it.
fn version_of(content: &str) -> anyhow::Result<String> {
    Ok(format!("\"{}\"", git2::Oid::hash_object(git2::ObjectType::Blob, content.as_bytes())?))
}

/// Why a task was not changed or made.
#[derive(Debug)]
pub enum Refusal {
    /// There is no note at the path.
    Missing,
    /// What the change sets is no longer what it was in the version the change was made of.
    Stale,
    /// What was asked for cannot be: why, in words for the reader.
    Refused(String),
    Failed(anyhow::Error),
}

/// What `change` makes of the blob `found` at `path`: the version it was read at, its text, and
/// the text `body` leaves, or why there is nothing to change.
///
/// A change named as made of `version` is made of the note as it stands, where that is another,
/// only if what it sets reads the same in both (`reads_alike`), as `made_of` gives the one it was
/// made of: a board moving a task, or an editor left open, is not refused over a change elsewhere
/// to something else, which would leave the reader nothing to do but redo it, and a change
/// elsewhere to what it sets is not undone unseen. A change the note already says all of passes
/// whatever version it names, as it writes nothing: one sent again, as a request is whose answer
/// was lost, finds its own change there rather than being refused as made of a note changed since,
/// as `check_version` lets the same call to a task tool through.
fn edit(
    path: &str,
    found: Option<(git2::Oid, Vec<u8>)>,
    version: &str,
    made_of: &dyn Fn(&str) -> Option<Vec<u8>>,
    body: &TaskBody,
) -> Result<(String, String, String), Refusal> {
    // As the tools hold one: in the task tree, and a note rather than any other file there.
    task_path(path.to_owned()).map_err(Refusal::Refused)?;
    let Some((oid, bytes)) = found else {
        return Err(Refusal::Missing);
    };
    let read = format!("\"{oid}\"");
    let text = String::from_utf8(bytes)
        .map_err(|_| Refusal::Refused(format!("{path} is not UTF-8 text, so it holds no task to change.")))?;
    let edited = body.applied(&text);
    let says_it = matches!(&edited, Ok(edited) if *edited == text);
    if !says_it && !crate::models::same_version(version, &read) {
        let made_of = made_of(version).and_then(|bytes| String::from_utf8(bytes).ok()).ok_or(Refusal::Stale)?;
        if !body.reads_alike(&made_of, &text).map_err(Refusal::Refused)? {
            return Err(Refusal::Stale);
        }
    }
    let edited = edited.map_err(Refusal::Refused)?;
    Ok((read, text, edited))
}

/// Changes the task at `path` as `body` asks, made of `version`. The commit is `None` for a task
/// that already says all of it.
pub async fn change(
    state: &AppState,
    path: &str,
    version: &str,
    body: &TaskBody,
) -> Result<(Option<git2::Oid>, Written), Refusal> {
    let message = format!("Update {path}");
    let made_of = |version: &str| state.content_at_version(version);
    // The commit is checked against the note read, under the lock it is made under, and a note
    // that moved on in between is read again and the change weighed against it once more.
    for _ in 0..3 {
        let (read, text, edited) = edit(path, crate::find_entry_blob(state, path).await, version, &made_of, body)?;
        if edited == text {
            return Ok((None, Written { path: path.to_owned(), version: read, content: text }));
        }
        match state.save_note_checked(path, edited.as_bytes(), &message, &read).await {
            Ok(Some(commit)) => {
                let version = version_of(&edited).map_err(Refusal::Failed)?;
                return Ok((Some(commit), Written { path: path.to_owned(), version, content: edited }));
            },
            Ok(None) => continue,
            Err(error) => return Err(Refusal::Failed(error)),
        }
    }
    Err(Refusal::Stale)
}

/// Makes the tasks `tasks` gives, each at its path, in one commit or not at all.
pub async fn create(
    state: &AppState,
    tasks: &[(Option<String>, TaskBody)],
) -> Result<(git2::Oid, Vec<Written>), Refusal> {
    let tasks = tasks
        .iter()
        .map(|(path, body)| body.new_task(path.clone()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(Refusal::Refused)?;
    let message = match tasks.as_slice() {
        [only] => format!("Create {}", only.title.trim()),
        many => format!("Create {} tasks", many.len()),
    };
    match create_tasks(state, &tasks, &message).await {
        Ok((commit, written)) => {
            let written = written
                .into_iter()
                .map(|(path, content)| Ok(Written { path, version: version_of(&content)?, content }))
                .collect::<anyhow::Result<Vec<_>>>()
                .map_err(Refusal::Failed)?;
            Ok((commit, written))
        },
        Err(NotCreated::Refused(why)) => Err(Refusal::Refused(why)),
        Err(NotCreated::Failed(error)) => Err(Refusal::Failed(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(json: serde_json::Value) -> TaskBody {
        serde_json::from_value(json).expect("the fixture should be a task body")
    }

    const NOTE: &str = "---\n# why\ntags: [work]\ntask:\n    status: {kind: waiting, waiting_for: a reply, contact: the vendor}\n    importance: high\n    due_by: 2031-03-10\n    alarms:\n        due_by: [-1d 09:00]\n---\n\n# Old\n\nFirst.\n";

    #[test]
    fn only_what_is_sent_changes() {
        assert_eq!(body(serde_json::json!({})).applied(NOTE).unwrap(), NOTE);
        let edited = body(serde_json::json!({"estimate": "90m", "title": "New"})).applied(NOTE).unwrap();
        assert_eq!(edited, NOTE.replace("[-1d 09:00]\n", "[-1d 09:00]\n    estimate: 90m\n").replace("# Old", "# New"));
    }

    #[test]
    fn a_status_is_sent_whole_and_emptied_fields_by_name() {
        let edited = body(serde_json::json!({
            "status": {"kind": "waiting", "waiting_for": "the parts"},
            "clear": ["importance", "due_by", "due_by_alarms"],
            "deadline": "2031-04-01",
        })).applied(NOTE).unwrap();
        let value: serde_yaml::Value = crate::mcp::frontmatter::value(&edited).unwrap();
        let expected: serde_yaml::Value = serde_yaml::from_str(
            "tags: [work]\ntask:\n    status: {kind: waiting, waiting_for: the parts}\n    deadline: 2031-04-01\n",
        ).unwrap();
        assert_eq!(value, expected);
        assert!(edited.starts_with("---\n# why\ntags: [work]\n"));
        assert!(edited.ends_with("---\n\n# Old\n\nFirst.\n"));
    }

    /// A note in the task tree is a task whatever it holds, and the editor opens one without a
    /// status to give it one: of each shape, the status is written and nothing else is lost.
    #[test]
    fn a_note_without_a_status_is_given_one() {
        for before in [
            "# T\n\nBody.\n",
            "---\n---\n\n# T\n\nBody.\n",
            "---\n# only a comment\n---\n\n# T\n\nBody.\n",
            "---\ntags: [a]\n---\n\n# T\n\nBody.\n",
            "---\ntags: [a]\ntask:\n---\n\n# T\n\nBody.\n",
            "---\ntask:\n    estimate: 2h\n---\n\n# T\n\nBody.\n",
        ] {
            let edited = body(serde_json::json!({"status": {"kind": "todo"}})).applied(before)
                .unwrap_or_else(|why| panic!("{before:?}: {why}"));
            let value = crate::mcp::frontmatter::value(&edited).unwrap_or_else(|| panic!("{before:?} left {edited:?}"));
            assert_eq!(value["task"]["status"]["kind"], "todo", "{before:?} left {edited:?}");
            assert!(edited.ends_with("# T\n\nBody.\n"), "{before:?} left {edited:?}");
            for kept in ["# only a comment", "tags: [a]", "estimate: 2h"] {
                assert_eq!(edited.contains(kept), before.contains(kept), "{before:?} left {edited:?}");
            }
        }
    }

    #[test]
    fn what_a_tool_would_refuse_is_refused() {
        let refused = |json| body(json).applied(NOTE).unwrap_err();
        assert!(refused(serde_json::json!({"clear": ["title"]})).starts_with("\"title\" cannot be cleared"));
        assert!(refused(serde_json::json!({"status": {"kind": "blocked"}})).contains("needs blocked_by"));
        assert!(refused(serde_json::json!({"estimate": "soon"})).starts_with("estimate must be"));
        assert!(refused(serde_json::json!({"due_by": "2031-3-1"})).starts_with("due_by"));
        assert!(refused(serde_json::json!({"due_by_alarms": ["10m"]})).starts_with("Not an alarm"));
        assert!(refused(serde_json::json!({"title": " "})).starts_with("A task needs a title"));
        assert!(serde_json::from_value::<TaskBody>(serde_json::json!({"urgency": 3})).is_err());
        assert!(serde_json::from_value::<TaskBody>(serde_json::json!({"importance": "urgent"})).is_err());
    }

    /// A note the in-place editor will not change is refused with what to do instead, which the
    /// web app shows its reader as it is: the way there, beside the tools' way for a model.
    #[test]
    fn a_note_edited_in_place_by_no_one_is_sent_to_its_text() {
        let estimate = body(serde_json::json!({"estimate": "1h"}));
        for note in [
            "---\ntask: {status: {kind: todo}}\n---\n\n# Flow\n",
            "---\r\ntask:\r\n    status:\r\n        kind: todo\r\n---\r\n\r\n# CRLF\r\n",
            "--- \ntask:\n    status:\n        kind: todo\n---\n\n# Fence\n",
            "\u{feff}---\ntask:\n    status:\n        kind: todo\n---\n\n# Marked\n",
            "---\ntask:\n    status:\n        kind: todo\n\n# Unclosed\n",
        ] {
            let why = estimate.applied(note).unwrap_err();
            assert!(why.contains("note's own view in the web app"), "{note:?}: {why}");
            assert!(why.contains("update_note"), "{note:?}: {why}");
            assert!(!why.contains("these tools"), "{note:?}: {why}");
        }
    }

    /// Many older notes write a time without an offset, which every reader takes and no tool
    /// writes. The editor sends a status whole when any field of it changes, so such a time comes
    /// back with an edit of the note it was read from: it is kept as written, not refused for a
    /// spelling the reader did not touch.
    #[test]
    fn a_status_keeps_what_it_held_as_written() {
        const DONE: &str = "---\ntask:\n    status:\n        kind: done\n        completed_at: 2024-03-01 10:00\n---\n\n# Done\n";
        let note = |completed_at: &str| serde_json::json!({
            "status": {"kind": "done", "completed_at": completed_at, "completion_note": "Shipped."},
        });
        let noted = body(note("2024-03-01 10:00")).applied(DONE).unwrap();
        assert_eq!(noted, DONE.replace("10:00\n", "10:00\n        completion_note: Shipped.\n"));
        let flow = "---\ntask:\n    status: {kind: done, completed_at: 2024-03-01 10:00}\n---\n\n# Done\n";
        // A status set whole is laid out as a block, whatever it was, but the time is as written.
        let noted = body(note("2024-03-01 10:00")).applied(flow).unwrap();
        assert!(noted.contains("        completed_at: 2024-03-01 10:00\n"), "{noted}");

        // A time the reader changed is theirs, and checked as a tool's is; so is one under another
        // kind, or under another key, though the note holds the same text elsewhere.
        assert!(body(note("2024-03-01 11:00")).applied(DONE).unwrap_err().starts_with("completed_at"));
        let canceled = serde_json::json!({
            "status": {"kind": "canceled", "canceled_at": "2024-03-01 10:00", "cancel_reason": "Dropped."},
        });
        assert!(body(canceled).applied(DONE).unwrap_err().starts_with("canceled_at"));
        let waiting = "---\ntask:\n    status: {kind: waiting, waiting_for: parts, follow_up_at: 2024-03-01 10:00}\n---\n\n# W\n";
        let expected = serde_json::json!({
            "status": {"kind": "waiting", "waiting_for": "parts", "expected_by": "2024-03-01 10:00"},
        });
        assert!(body(expected).applied(waiting).unwrap_err().starts_with("expected_by"));

        // A tool names only what it changes, so the time it does not name is not checked either.
        let update: crate::mcp::task_tools::UpdateTaskArgs = serde_json::from_value(serde_json::json!({
            "path": ".tasks/t.md", "message": "Note it", "status": "done", "completion_note": "Shipped.",
        })).unwrap();
        let noted = changed(DONE, &update, None, StatusGiven::Merged).unwrap();
        assert_eq!(noted, DONE.replace("10:00\n", "10:00\n        completion_note: Shipped.\n"));
    }

    /// The tree takes a file of any type named for it, as `update_task` says, but a task is a note:
    /// a board's change of status to an SVG there would put frontmatter above the image.
    #[test]
    fn only_a_note_is_changed_as_a_task() {
        let todo = body(serde_json::json!({"status": {"kind": "todo"}}));
        let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>\n".to_vec();
        let found = |bytes: &[u8]| Some((git2::Oid::hash_object(git2::ObjectType::Blob, bytes).unwrap(), bytes.to_vec()));
        let at = |bytes: &[u8]| format!("\"{}\"", git2::Oid::hash_object(git2::ObjectType::Blob, bytes).unwrap());
        let uuid = "00000001-0000-4000-8000-000000000000";
        for path in [format!(".tasks/{uuid}.svg"), format!(".tasks/{uuid}")] {
            let refused = edit(&path, found(&svg), &at(&svg), &|_| None, &todo);
            assert!(matches!(&refused, Err(Refusal::Refused(why)) if why.contains("not a note")), "{path}: {refused:?}");
        }
        assert!(matches!(edit("notes/a.md", found(b"# T\n"), &at(b"# T\n"), &|_| None, &todo), Err(Refusal::Refused(_))));
        let (_, _, edited) = edit(&format!(".tasks/{uuid}.md"), found(b"# T\n"), &at(b"# T\n"), &|_| None, &todo).unwrap();
        assert!(edited.contains("kind: todo"));
        assert!(matches!(edit(&format!(".tasks/{uuid}.md"), None, "\"0\"", &|_| None, &todo), Err(Refusal::Missing)));
        assert!(matches!(edit(&format!(".tasks/{uuid}.md"), found(b"# T\n"), "\"0\"", &|_| None, &todo), Err(Refusal::Stale)));
    }

    /// A view left open, or a board drawn before a change elsewhere, names the version it holds: its
    /// change is made of the note as it stands where what it sets is unchanged since, and refused
    /// where that has changed, or where the version cannot be read.
    #[test]
    fn a_change_of_an_older_version_is_made_where_what_it_sets_is_unchanged() {
        let path = ".tasks/00000001-0000-4000-8000-000000000000.md";
        let read = "---\ntask:\n    status: {kind: todo}\n---\n\n# Report\n";
        let now = read.replace("# Report", "# Final report");
        let blob = |text: &str| git2::Oid::hash_object(git2::ObjectType::Blob, text.as_bytes()).unwrap();
        let version = format!("\"{}\"", blob(read));
        let made_of = |asked: &str| (asked == version).then(|| read.as_bytes().to_vec());
        let found = || Some((blob(&now), now.as_bytes().to_vec()));

        let done = body(serde_json::json!({"status": {"kind": "done", "completed_at": "2031-03-10"}}));
        let (at, _, edited) = edit(path, found(), &version, &made_of, &done).unwrap();
        assert_eq!(at, format!("\"{}\"", blob(&now)), "checked against the note it was made of");
        assert_eq!(edited, now.replace(" {kind: todo}", "\n        kind: done\n        completed_at: 2031-03-10"));
        let retitled = body(serde_json::json!({"title": "Draft"}));
        assert!(matches!(edit(path, found(), &version, &made_of, &retitled), Err(Refusal::Stale)));
        assert!(matches!(edit(path, found(), "\"0\"", &made_of, &done), Err(Refusal::Stale)));
        // Named as it stands, however it is spelt, a change is made whatever it sets: the version
        // is read as at every other door, rather than found the note it was made of only by the
        // blob it names.
        let id = blob(&now).to_string();
        for current in [format!("W/\"{id}\""), id.clone(), id.to_ascii_uppercase(), format!(" \"{id}\" ")] {
            assert!(edit(path, found(), &current, &|_| None, &retitled).is_ok(), "{current:?}");
        }
    }

    /// The web app names a version with every change, as the task tools must name one: a change
    /// naming none is not read, rather than made of whatever the note holds by the time it arrives.
    #[test]
    fn a_change_names_the_version_it_was_made_of() {
        let change = |json: serde_json::Value| serde_json::from_value::<crate::v2::TaskChange>(json);
        let unnamed = change(serde_json::json!({"path": ".tasks/t.md", "change": {"estimate": "1h"}}));
        assert!(unnamed.unwrap_err().to_string().contains("`version`"));
        assert!(change(serde_json::json!({"path": ".tasks/t.md", "version": null, "change": {"estimate": "1h"}})).is_err());
        // A blank one names none, and is refused as one left out is, rather than read as a version
        // the note has left.
        for blank in ["", "  ", "\"\"", "W/\"\""] {
            let blank = change(serde_json::json!({"path": ".tasks/t.md", "version": blank, "change": {"estimate": "1h"}}));
            assert!(blank.unwrap_err().to_string().contains("names no version"));
        }
        assert!(change(serde_json::json!({"path": ".tasks/t.md", "version": "\"0\"", "change": {"estimate": "1h"}})).is_ok());
    }

    /// A change sent again of the version it was first made of, as a request is whose answer was
    /// lost, finds the note saying all of it: nothing is written, and it is not refused as made of
    /// a note changed since, when what changed was its own doing. Another change of that version,
    /// which the note does not already say, is still held to it.
    #[test]
    fn a_change_sent_again_finds_its_own_change() {
        let path = ".tasks/00000001-0000-4000-8000-000000000000.md";
        let before = "---\ntask:\n    status: {kind: todo}\n---\n\n# Report\n";
        let blob = |text: &str| git2::Oid::hash_object(git2::ObjectType::Blob, text.as_bytes()).unwrap();
        let found = |text: &str| Some((blob(text), text.as_bytes().to_vec()));
        let version = format!("\"{}\"", blob(before));
        let made_of = |asked: &str| (asked == version).then(|| before.as_bytes().to_vec());
        let started = body(serde_json::json!({"status": {"kind": "in_progress"}}));

        let (_, _, first) = edit(path, found(before), &version, &made_of, &started).unwrap();
        let (at, text, again) = edit(path, found(&first), &version, &made_of, &started).unwrap();
        assert_eq!((at, text), (format!("\"{}\"", blob(&first)), first.clone()));
        assert_eq!(again, first, "nothing more to write");

        let done = body(serde_json::json!({"status": {"kind": "done", "completed_at": "2031-03-10"}}));
        assert!(matches!(edit(path, found(&first), &version, &made_of, &done), Err(Refusal::Stale)));
        let estimated = body(serde_json::json!({"status": {"kind": "in_progress"}, "estimate": "2h"}));
        assert!(matches!(edit(path, found(&first), &version, &made_of, &estimated), Err(Refusal::Stale)));
    }

    /// What a refusal says is what the reader can do about it, so the checks come in an order: no
    /// note at the path before any version, a note that cannot hold a task before its version, and
    /// a version moved on from before a value refused, since the reader shown the note as it is now
    /// may not ask for that value again.
    #[test]
    fn a_change_is_refused_for_the_first_thing_in_its_way() {
        let path = ".tasks/00000001-0000-4000-8000-000000000000.md";
        let found = |bytes: &[u8]| Some((git2::Oid::hash_object(git2::ObjectType::Blob, bytes).unwrap(), bytes.to_vec()));
        let at = |bytes: &[u8]| format!("\"{}\"", git2::Oid::hash_object(git2::ObjectType::Blob, bytes).unwrap());
        let blocked = body(serde_json::json!({"status": {"kind": "blocked"}}));
        let note = b"# T\n";

        assert!(matches!(edit(path, None, "absent", &|_| None, &blocked), Err(Refusal::Missing)));
        let latin1 = b"# Caf\xe9\n";
        assert!(matches!(edit(path, found(latin1), "absent", &|_| None, &blocked), Err(Refusal::Refused(why)) if why.contains("not UTF-8")));
        assert!(matches!(edit(path, found(note), "absent", &|_| None, &blocked), Err(Refusal::Stale)));
        assert!(matches!(edit(path, found(note), &at(note), &|_| None, &blocked), Err(Refusal::Refused(why)) if why.contains("needs blocked_by")));
    }

    #[test]
    fn a_new_task_is_what_create_task_would_write() {
        let task = body(serde_json::json!({
            "title": "Write it",
            "body": "First.",
            "tags": ["work"],
            "status": {"kind": "todo"},
            "due_by": "2031-03-10",
            "due_by_alarms": ["-1d 09:00"],
        })).new_task(Some(".tasks/00000001-0000-4000-8000-000000000000.md".to_owned())).unwrap();
        let content = crate::mcp::task_tools::composed(&task).unwrap();
        let mut value = crate::mcp::frontmatter::value(&content).unwrap();
        assert!(value.as_mapping_mut().unwrap().remove("created_at").is_some());
        let expected: serde_yaml::Value = serde_yaml::from_str(
            "tags: [work]\ntask:\n    status: {kind: todo}\n    due_by: 2031-03-10\n    alarms:\n        due_by: [-1d 09:00]\n",
        ).unwrap();
        assert_eq!(value, expected);
        assert!(content.ends_with("---\n\n# Write it\n\nFirst.\n"));
        // Without a status it starts in the backlog, as one made by the tool does.
        let bare = body(serde_json::json!({"title": "T"})).new_task(None).unwrap();
        assert!(crate::mcp::task_tools::composed(&bare).unwrap().contains("kind: backlog"));
        assert!(body(serde_json::json!({"title": "T", "clear": ["estimate"]})).new_task(None).is_err());
        assert!(crate::mcp::task_tools::composed(&body(serde_json::json!({})).new_task(None).unwrap()).is_err());
    }
}
