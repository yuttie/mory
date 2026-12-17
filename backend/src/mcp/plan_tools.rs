use std::collections::{BTreeMap, BTreeSet};
use rmcp::{model::CallToolResult, ErrorData};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use crate::models::{AppState, ListEntry};
use crate::plans::{self, Change, Month, Outcome};
use super::{json_result, tool_error};

/// A task a plan names, as `list_plan` reports it: enough to read it or act on it without first
/// paging through `list_tasks` for the UUID.
#[derive(Debug, PartialEq, Serialize)]
struct PlannedTask {
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<String>,
}

/// Every task in the tree as `list_plan` reports one, by its UUID (`tasks::by_uuid`).
fn known_tasks(entries: &[ListEntry]) -> BTreeMap<String, PlannedTask> {
    crate::tasks::by_uuid(entries)
        .into_iter()
        .map(|(uuid, entry)| (uuid, PlannedTask {
            path: entry.path.to_string_lossy().into_owned(),
            title: entry.title.clone(),
            status: crate::tasks::task_status_of(entry.metadata.as_ref()),
        }))
        .collect()
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListArgs {
    /// The first day, `YYYY-MM-DD`.
    pub start: String,
    /// The last day, `YYYY-MM-DD`, included.
    pub end: String,
}

pub async fn list_plan(state: &AppState, args: ListArgs) -> Result<CallToolResult, ErrorData> {
    let (from, to) = match (plans::date(&args.start), plans::date(&args.end)) {
        (Ok(from), Ok(to)) if from <= to => (from, to),
        _ => return Ok(tool_error("Use valid YYYY-MM-DD start and end, with start <= end.")),
    };
    let (commit, entries) = state.get_entries(None).await.map_err(|error| ErrorData::internal_error(error.to_string(), None))?;
    let mut known = known_tasks(&entries);
    let mut days = BTreeMap::new();
    let mut warnings = Vec::new();
    for entry in &entries {
        let path = entry.path.to_string_lossy();
        let Some(month) = path.strip_prefix(".mory/plans/").and_then(|path| path.strip_suffix(".yaml")) else { continue; };
        if month.len() != 7 || month < &args.start[..7] || month > &args.end[..7] { continue; }
        let Some((_, bytes)) = crate::find_entry_blob(state, &path).await else { continue; };
        let parsed = String::from_utf8(bytes).map_err(|error| error.to_string()).and_then(|text| plans::read(&text, month));
        match parsed {
            Ok(plan) => {
                for (day, list) in plan {
                    let date = plans::date(&day).unwrap();
                    if date < from || date > to { continue; }
                    for item in &list {
                        if !known.contains_key(&item.task) {
                            warnings.push(format!("Unknown task {} on {day}.", item.task));
                        }
                    }
                    days.insert(day, list);
                }
            },
            Err(error) => warnings.push(format!("{path}: {error}")),
        }
    }
    let planned = days.values().flatten().map(|item| item.task.as_str()).collect::<BTreeSet<_>>();
    known.retain(|uuid, _| planned.contains(uuid.as_str()));
    #[derive(Serialize)]
    struct Output { commit: String, days: Month, tasks: BTreeMap<String, PlannedTask>, warnings: Vec<String> }
    json_result(&Output { commit: commit.to_string(), days, tasks: known, warnings })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanArgs {
    /// The day, `YYYY-MM-DD`.
    pub date: String,
    /// The UUIDv4 the task's file name ends with, which stays the same when the task is moved
    /// or renamed: `.tasks/report-<uuid>.md` is `<uuid>`.
    pub task: String,
    /// `worked` or `missed`, to record how it went as it is planned: `worked` logs work done on
    /// the day, whether or not the task was planned there. Omit to leave it unrecorded, or a
    /// task already on the day as it is.
    #[serde(default)]
    pub result: Option<Outcome>,
    /// Where on the day's list to put it, counting from 0. Omit for the end.
    #[serde(default)]
    pub position: Option<usize>,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResultArgs {
    /// The day, `YYYY-MM-DD`.
    pub date: String,
    /// The task's UUIDv4, as `plan_task` takes it.
    pub task: String,
    /// `worked` or `missed`. Omit, or pass null, to make the entry unrecorded again.
    #[serde(default)]
    pub result: Option<Outcome>,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnplanArgs {
    /// The day, `YYYY-MM-DD`.
    pub date: String,
    /// The task's UUIDv4, as `plan_task` takes it.
    pub task: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveArgs {
    /// The day the task is planned on now, `YYYY-MM-DD`.
    pub from: String,
    /// The day to move it to, `YYYY-MM-DD`. The same day as `from` moves it within that day's list.
    pub to: String,
    /// The task's UUIDv4, as `plan_task` takes it.
    pub task: String,
    /// Where on the destination's list to put it, counting from 0 among the entries other than
    /// the one moved. Omit for the end.
    #[serde(default)]
    pub position: Option<usize>,
}
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CollectArgs {
    /// The day to collect onto, `YYYY-MM-DD`. Omit for today in moried's zone.
    #[serde(default)]
    pub today: Option<String>,
}

/// Make one change as the web app makes it (`AppState::change_plans`), and give the commit, or
/// the refusal as the tool's error. A change the plans already hold is one too: Git would take
/// it as a commit of its own, saying nothing.
async fn change(state: &AppState, change: &Change) -> Result<crate::models::PlansChanged, CallToolResult> {
    answered(change, state.change_plans(std::slice::from_ref(change)).await)
}

/// What a tool answers for `change`, from what `change_plans` made of it.
fn answered(change: &Change, changed: anyhow::Result<crate::models::PlansChanged>) -> Result<crate::models::PlansChanged, CallToolResult> {
    match changed {
        Ok(changed) if changed.commit.is_some() => Ok(changed),
        Ok(changed) => Err(tool_error(match change.days().as_slice() {
            [day] if !change.reads_every_month() => format!("The plan for {day} already says that, so nothing was committed."),
            // A month left out may hold what is undone, so it is named here as `left_out` names
            // it when something is committed.
            _ if change.reads_every_month() && !changed.left_out.is_empty() => format!(
                "Left out {}, which could not be read, and found nothing left undone in the other months, so nothing was committed. Collect again once {}.",
                changed.left_out.join(", "),
                if changed.left_out.len() == 1 { "it reads" } else { "they read" },
            ),
            _ if change.reads_every_month() => "Nothing was left undone, so nothing was committed.".to_owned(),
            _ => "The plans already say that, so nothing was committed.".to_owned(),
        })),
        Err(error) if error.downcast_ref::<crate::models::PlanRefused>().is_some() => Err(tool_error(error.to_string())),
        Err(error) => {
            tracing::error!("MCP plan change failed: {:?}", error);
            Err(tool_error(format!("The plan could not be written: {error:#}")))
        },
    }
}

/// What a day holds once a change is committed, whether or not its month was written.
fn entries_on<'a>(changed: &'a crate::models::PlansChanged, day: &str) -> Option<&'a Vec<plans::Entry>> {
    changed.days.get(day)
}

/// Whether `task` names no task in the tree, which a plan may still hold: said, not refused.
async fn unknown(state: &AppState, task: &str) -> Result<bool, ErrorData> {
    let (_, entries) = state.get_entries(Some(".tasks/*")).await.map_err(|error| ErrorData::internal_error(error.to_string(), None))?;
    Ok(!plans::task_uuid(task).is_ok_and(|uuid| crate::tasks::by_uuid(&entries).contains_key(&uuid)))
}

/// A change to one day, answered with what that day holds now.
async fn edit(state: &AppState, day: &str, task: &str, made: Change) -> Result<CallToolResult, ErrorData> {
    let changed = match change(state, &made).await { Ok(changed) => changed, Err(refused) => return Ok(refused) };
    json_result(&serde_json::json!({
        "path": plans::path_of(&day[..7]),
        "commit": changed.commit.map(|commit| commit.to_string()),
        "entries": entries_on(&changed, day),
        "unknown_task": unknown(state, task).await?,
    }))
}

pub async fn plan_task(state: &AppState, args: PlanArgs) -> Result<CallToolResult, ErrorData> {
    let made = Change::Plan { date: args.date.clone(), task: args.task.clone(), result: args.result, position: args.position };
    edit(state, &args.date, &args.task, made).await
}
pub async fn record_result(state: &AppState, args: ResultArgs) -> Result<CallToolResult, ErrorData> {
    let made = Change::Record { date: args.date.clone(), task: args.task.clone(), result: args.result };
    edit(state, &args.date, &args.task, made).await
}
pub async fn unplan_task(state: &AppState, args: UnplanArgs) -> Result<CallToolResult, ErrorData> {
    let made = Change::Unplan { date: args.date.clone(), task: args.task.clone() };
    edit(state, &args.date, &args.task, made).await
}
pub async fn move_planned_task(state: &AppState, args: MoveArgs) -> Result<CallToolResult, ErrorData> {
    let made = Change::Move { from: args.from.clone(), to: args.to.clone(), task: args.task.clone(), position: args.position };
    let changed = match change(state, &made).await { Ok(changed) => changed, Err(refused) => return Ok(refused) };
    let days: BTreeMap<&str, _> = [args.from.as_str(), args.to.as_str()].into_iter().map(|day| (day, entries_on(&changed, day))).collect();
    json_result(&serde_json::json!({
        "commit": changed.commit.map(|commit| commit.to_string()),
        "days": days,
        "unknown_task": unknown(state, &args.task).await?,
    }))
}
pub async fn collect_undone(state: &AppState, args: CollectArgs) -> Result<CallToolResult, ErrorData> {
    let today = args.today.unwrap_or_else(|| chrono::Utc::now().with_timezone(&crate::urgency::local_zone()).format("%Y-%m-%d").to_string());
    let changed = match change(state, &Change::Collect { today: today.clone() }).await { Ok(changed) => changed, Err(refused) => return Ok(refused) };
    json_result(&serde_json::json!({
        "commit": changed.commit.map(|commit| commit.to_string()),
        "today": today,
        "entries": entries_on(&changed, &today),
        "months": changed.months.keys().collect::<Vec<_>>(),
        "left_out": changed.left_out,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(result: &CallToolResult) -> &str {
        let [block] = result.content.as_slice() else { panic!("one block, not {:?}", result.content) };
        &block.as_text().expect("a text block").text
    }

    /// A past month that does not read may hold what is still undone, so finding nothing in the
    /// rest is no reason to leave it unsaid.
    #[test]
    fn collecting_nothing_still_names_the_months_left_out() {
        let collect = Change::Collect { today: "2026-10-04".into() };
        let nothing = |left_out: &[&str]| Ok(crate::models::PlansChanged {
            commit: None,
            months: BTreeMap::new(),
            left_out: left_out.iter().map(|month| (*month).to_owned()).collect(),
            days: BTreeMap::new(),
        });
        let refused = answered(&collect, nothing(&[])).expect_err("nothing was committed");
        assert_eq!(text_of(&refused), "Nothing was left undone, so nothing was committed.");
        let refused = answered(&collect, nothing(&["2026-08"])).expect_err("nothing was committed");
        assert_eq!(refused.is_error, Some(true));
        assert!(text_of(&refused).contains("2026-08"), "{}", text_of(&refused));
        assert!(!text_of(&refused).starts_with("Nothing was left undone"), "{}", text_of(&refused));
    }

    #[test]
    fn a_planned_task_is_named_by_the_uuid_its_file_name_ends_with() {
        let uuid = "4955857d-3267-4b94-83f2-538a428970d7";
        let other = "2a997a71-0d2b-4938-b8ff-5178c28a5ad9";
        let outside = "7c0b5a3e-1f4d-4e8a-9b2c-3d4e5f6a7b8c";
        let entries = [
            ListEntry {
                title: Some("Report".to_owned()),
                ..ListEntry::note(&format!(".tasks/report-{uuid}.md"), "task: {status: {kind: todo}}")
            },
            // A second file ending with the same UUID is no task, as the web app takes it.
            ListEntry::note(&format!(".tasks/second-{uuid}.md"), "task: {status: {kind: done}}"),
            // Not in the task tree, so not a task a plan can name.
            ListEntry::note(&format!("notes/{outside}.md"), "task: {status: {kind: todo}}"),
            // In the tree without a block: the web app lists it, untitled and with no status.
            ListEntry::note(&format!(".tasks/{uuid}/draft-{other}.md"), "created_at: 2026-10-01"),
        ];
        let known = known_tasks(&entries);
        assert_eq!(known.len(), 2);
        assert_eq!(known[other], PlannedTask { path: format!(".tasks/{uuid}/draft-{other}.md"), title: None, status: None });
        assert_eq!(known[uuid], PlannedTask {
            path: format!(".tasks/report-{uuid}.md"),
            title: Some("Report".to_owned()),
            status: Some("todo".to_owned()),
        });
    }
}
