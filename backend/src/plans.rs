//! Ordered execution records, kept in Git as one YAML file per month.
use std::collections::{BTreeMap, BTreeSet};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Origin { Planned, Interruption }
impl Origin {
    fn text(&self) -> &'static str {
        match self { Self::Planned => "planned", Self::Interruption => "interruption" }
    }
}
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Outcome { Worked, Missed }
impl Outcome {
    fn text(&self) -> &'static str {
        match self { Self::Worked => "worked", Self::Missed => "missed" }
    }
}
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub task: String,
    pub origin: Origin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Outcome>,
}
pub type Month = BTreeMap<String, Vec<Entry>>;

pub fn date(text: &str) -> Result<NaiveDate, String> {
    // `%Y` also takes a sign and a fifth digit, and a month named from such a day is a file
    // name neither side reads back; `isPlanDate` holds the web app to the same ten characters.
    let shaped = text.len() == 10 && text.bytes().enumerate().all(|(index, byte)| if index == 4 || index == 7 { byte == b'-' } else { byte.is_ascii_digit() });
    let date = NaiveDate::parse_from_str(text, "%Y-%m-%d").ok().filter(|_| shaped).ok_or_else(|| "Use a valid date in YYYY-MM-DD format.".to_owned())?;
    if date.format("%Y-%m-%d").to_string() != text {
        return Err("Use a valid date in YYYY-MM-DD format.".into());
    }
    Ok(date)
}

pub fn task_uuid(text: &str) -> Result<String, String> {
    let uuid = uuid::Uuid::parse_str(text).map_err(|_| "A task reference must be a UUIDv4.".to_owned())?;
    if uuid.get_version() != Some(uuid::Version::Random) || uuid.get_variant() != uuid::Variant::RFC4122 || text.len() != 36 {
        return Err("A task reference must be a UUIDv4.".into());
    }
    Ok(uuid.to_string())
}

pub fn read(text: &str, month: &str) -> Result<Month, String> {
    let parsed: serde_yaml::Value = serde_yaml::from_str(text).map_err(|error| error.to_string())?;
    if let Some(days) = parsed.as_mapping() {
        // `serde_yaml` reads a null as an empty list, which `readPlan` refuses.
        if let Some((day, _)) = days.iter().find(|(_, entries)| entries.is_null()) {
            return Err(format!("Invalid plan day {} in {month}.", day.as_str().unwrap_or("?")));
        }
        for entries in days.values().filter_map(serde_yaml::Value::as_sequence) {
            for entry in entries {
                if entry.get("result").is_some_and(serde_yaml::Value::is_null) {
                    return Err("Omit result for an unrecorded entry; null is not a result.".into());
                }
            }
        }
    }
    let mut plan: Month = if parsed.is_null() { Month::new() } else { serde_yaml::from_value(parsed).map_err(|error| error.to_string())? };
    for (day, entries) in &mut plan {
        date(day)?;
        if !day.starts_with(&format!("{month}-")) {
            return Err(format!("Plan day {day} does not belong to {month}."));
        }
        let mut seen = BTreeSet::new();
        for entry in entries {
            entry.task = task_uuid(&entry.task)?;
            if !seen.insert(entry.task.clone()) {
                return Err(format!("Duplicate task {} on {day}.", entry.task));
            }
        }
    }
    Ok(plan)
}

/// A month as moried writes it: days in date order, entries in theirs, under the four-space indent
/// `YAML.stringify` gave a sequence when the web app wrote the months too, so a month written then
/// keeps its lines where a change leaves them. `serde_yaml` would put a sequence's items at its
/// key's column instead, and rewrite every line. `fixtures/plans/written.json` holds this, and
/// holds `readPlan` in `frontend/src/plans.ts` to reading it.
///
/// Written by hand because every value is one `read` accepts -- a date, a UUID, or one of the two
/// enums -- and each of those is a plain scalar that needs no quoting.
pub fn write(plan: &Month) -> String {
    if plan.is_empty() {
        return "{}\n".to_owned();
    }
    let mut text = String::new();
    for (day, entries) in plan {
        if entries.is_empty() {
            text.push_str(&format!("{day}: []\n"));
            continue;
        }
        text.push_str(&format!("{day}:\n"));
        for entry in entries {
            text.push_str(&format!("    - task: {}\n", entry.task));
            text.push_str(&format!("      origin: {}\n", entry.origin.text()));
            if let Some(result) = &entry.result {
                text.push_str(&format!("      result: {}\n", result.text()));
            }
        }
    }
    text
}

pub fn put(plan: &mut Month, day: &str, task: &str, origin: Origin) {
    let entries = plan.entry(day.into()).or_default();
    if !entries.iter().any(|entry| entry.task == task) {
        let result = (origin == Origin::Interruption).then_some(Outcome::Worked);
        entries.push(Entry { task: task.into(), origin, result });
    }
}

/// The month a file under `.mory/plans/` holds the plan of, as `planMonthOf` in
/// `frontend/src/plans.ts` reads a path. One named otherwise, such as `2026-13.yaml`, holds none.
pub fn month_of(path: &str) -> Option<&str> {
    let month = path.strip_prefix(".mory/plans/")?.strip_suffix(".yaml")?;
    let shaped = month.len() == 7
        && month.bytes().enumerate().all(|(index, byte)| if index == 4 { byte == b'-' } else { byte.is_ascii_digit() });
    (shaped && matches!(month[5..].parse::<u32>(), Ok(1..=12))).then_some(month)
}

pub fn path_of(month: &str) -> String {
    format!(".mory/plans/{month}.yaml")
}

/// One change to the day plans. The web app and the plan tools both ask for a change as one of
/// these, and `apply` alone says what it comes to, so a plan is changed the same way whichever
/// asks: what is refused, where an entry lands, and what a day is left holding.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    /// Put a task on a day, at `position` among its entries or after them all. A task already
    /// there stays where it is, as what it is; an interruption still records that it was worked
    /// on, since that is what one says.
    Plan {
        date: String,
        task: String,
        origin: Origin,
        #[serde(default)]
        position: Option<usize>,
    },
    /// Record how a planned entry went, or with no result, that nothing is recorded yet.
    Record {
        date: String,
        task: String,
        #[serde(default)]
        result: Option<Outcome>,
    },
    /// Take a task off a day.
    Unplan { date: String, task: String },
    /// Move an entry, as it is, to `position` among another day's entries or its own day's, or
    /// after them all.
    Move {
        from: String,
        to: String,
        task: String,
        #[serde(default)]
        position: Option<usize>,
    },
    /// Mark every entry before `today` that has no result, and whose task is still open, as
    /// missed, and put each such task on `today`.
    Collect { today: String },
}

impl Change {
    /// The days the change names, for the months to read and the commit message.
    pub fn days(&self) -> Vec<&str> {
        match self {
            Self::Plan { date, .. } | Self::Record { date, .. } | Self::Unplan { date, .. } => vec![date],
            Self::Move { from, to, .. } => vec![from, to],
            Self::Collect { today } => vec![today],
        }
    }

    /// Whether the change reads every month there is, rather than those of the days it names.
    pub fn reads_every_month(&self) -> bool {
        matches!(self, Self::Collect { .. })
    }
}

/// The months some changes are made to, by `YYYY-MM`: each as its file reads, or why it does not.
/// A month with no file is one that plans nothing.
pub type Months = BTreeMap<String, Result<Month, String>>;

fn month_of_day<'a>(months: &'a mut Months, day: &str) -> Result<&'a mut Month, String> {
    let month = &day[..7];
    match months.entry(month.to_owned()).or_insert_with(|| Ok(Month::new())) {
        Ok(plan) => Ok(plan),
        // A month that does not read is refused whole: written from what could be read of it,
        // the rest would be gone.
        Err(error) => Err(format!("{} is invalid; fix it before writing: {error}", path_of(month))),
    }
}

fn entry_of<'a>(plan: &'a mut Month, day: &str, uuid: &str) -> Option<&'a mut Entry> {
    plan.get_mut(day)?.iter_mut().find(|entry| entry.task == uuid)
}

/// Make `change` to `months`, or say why not. A refusal can come after part of the change is
/// made, so the caller drops `months` then rather than writing them.
///
/// `status_of` gives the status of the task a UUID names, and `None` for a UUID naming none. Only
/// collecting asks, so only then need it know.
pub fn apply(months: &mut Months, change: &Change, status_of: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
    for day in change.days() {
        date(day)?;
    }
    match change {
        Change::Plan { date: day, task, origin, position } => {
            let uuid = task_uuid(task)?;
            let plan = month_of_day(months, day)?;
            if let Some(entry) = entry_of(plan, day, &uuid) {
                if *origin == Origin::Interruption {
                    entry.result = Some(Outcome::Worked);
                }
                return Ok(());
            }
            put(plan, day, &uuid, origin.clone());
            if let (Some(position), Some(entries)) = (position, plan.get_mut(day)) {
                if let Some(entry) = entries.pop() {
                    entries.insert((*position).min(entries.len()), entry);
                }
            }
        },
        Change::Record { date: day, task, result } => {
            let uuid = task_uuid(task)?;
            let Some(entry) = entry_of(month_of_day(months, day)?, day, &uuid) else {
                return Err("This task is not planned on that date.".into());
            };
            // An interruption is work that came up and was done, so the web app offers Missed
            // only for a planned entry.
            if entry.origin == Origin::Interruption && *result == Some(Outcome::Missed) {
                return Err("An interruption was worked on by definition; `missed` is for a planned entry. Take it off the day if it did not happen.".into());
            }
            entry.result = result.clone();
        },
        Change::Unplan { date: day, task } => {
            let uuid = task_uuid(task)?;
            let plan = month_of_day(months, day)?;
            if entry_of(plan, day, &uuid).is_none() {
                return Err("This task is not planned on that date.".into());
            }
            // The day stays, holding nothing, as the record that it was planned once.
            plan.entry(day.clone()).or_default().retain(|entry| entry.task != uuid);
        },
        Change::Move { from, to, task, position } => {
            let uuid = task_uuid(task)?;
            // Both days are asked about before either is changed, so that a month that does
            // not read, or a task already where it is going, refuses the move whole.
            if entry_of(month_of_day(months, from)?, from, &uuid).is_none() {
                return Err("This task is not planned on the source day.".into());
            }
            if from != to && entry_of(month_of_day(months, to)?, to, &uuid).is_some() {
                return Err("This task is already planned on the destination day.".into());
            }
            let source = month_of_day(months, from)?.entry(from.clone()).or_default();
            let Some(index) = source.iter().position(|entry| entry.task == uuid) else {
                return Err("This task is not planned on the source day.".into());
            };
            let entry = source.remove(index);
            let target = month_of_day(months, to)?.entry(to.clone()).or_default();
            target.insert(position.unwrap_or(target.len()).min(target.len()), entry);
        },
        Change::Collect { today } => {
            let current = &today[..7];
            if let Some(Err(error)) = months.get(current) {
                return Err(format!("Collected nothing: the {current} plan, which today's tasks go into, could not be read: {error}"));
            }
            // A month that does not read is passed over rather than refusing the whole
            // collection, which one old mistake would then block for good. The caller says which.
            let mut undone = Vec::new();
            for plan in months.values_mut().filter_map(|month| month.as_mut().ok()) {
                for (_, entries) in plan.iter_mut().filter(|(day, _)| day.as_str() < today.as_str()) {
                    for entry in entries.iter_mut().filter(|entry| entry.result.is_none()) {
                        if status_of(&entry.task).is_some_and(|status| status != "done" && status != "canceled") {
                            entry.result = Some(Outcome::Missed);
                            undone.push(entry.task.clone());
                        }
                    }
                }
            }
            let plan = month_of_day(months, today)?;
            for task in undone {
                put(plan, today, &task, Origin::Planned);
            }
        },
    }
    Ok(())
}

/// The commit message for some changes: the days they name, or that they collected.
pub fn message(changes: &[Change]) -> String {
    if let Some(Change::Collect { today }) = changes.iter().find(|change| change.reads_every_month()) {
        return format!("Collect undone tasks on {today}");
    }
    let days: Vec<&str> = changes.iter().flat_map(Change::days).collect::<BTreeSet<_>>().into_iter().collect();
    match days.as_slice() {
        [day] => format!("Update plan for {day}"),
        [first @ .., last] => format!("Update plans for {} and {last}", first.join(", ")),
        [] => "Update plans".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const UUID: &str = "4955857d-3267-4b94-83f2-538a428970d7";
    #[test]
    fn shared_validation_fixtures() {
        let cases: serde_json::Value = serde_json::from_str(include_str!("../../fixtures/plans/cases.json")).unwrap();
        for case in cases.as_array().unwrap() {
            assert_eq!(read(case["yaml"].as_str().unwrap(), "2026-10").is_ok(), case["valid"].as_bool().unwrap(), "{}", case["name"]);
        }
    }
    #[test]
    fn shared_writing_fixtures() {
        let cases: serde_json::Value = serde_json::from_str(include_str!("../../fixtures/plans/written.json")).unwrap();
        for case in cases.as_array().unwrap() {
            let plan: Month = serde_json::from_value(case["plan"].clone()).unwrap();
            let yaml = case["yaml"].as_str().unwrap();
            assert_eq!(write(&plan), yaml, "{}", case["name"]);
            assert_eq!(read(yaml, "2026-10").unwrap(), plan, "{}", case["name"]);
        }
    }
    #[test]
    fn plans_preserve_order_history_and_unknown_references() {
        let mut plan = Month::new();
        put(&mut plan, "2026-10-05", UUID, Origin::Planned);
        put(&mut plan, "2026-10-05", UUID, Origin::Interruption);
        assert_eq!(plan["2026-10-05"].len(), 1);
        assert_eq!(plan["2026-10-05"][0].result, None);
        put(&mut plan, "2026-10-06", UUID, Origin::Interruption);
        assert_eq!(plan["2026-10-06"][0].result, Some(Outcome::Worked));
        let text = write(&plan);
        assert_eq!(read(&text, "2026-10").unwrap(), plan);
        assert!(read(&text, "2026-11").is_err());
    }
    const OTHER: &str = "2a997a71-0d2b-4938-b8ff-5178c28a5ad9";
    const THIRD: &str = "7c0b5a3e-1f4d-4e8a-9b2c-3d4e5f6a7b8c";

    fn open(_: &str) -> Option<String> {
        Some("todo".to_owned())
    }

    fn planned(task: &str) -> Entry {
        Entry { task: task.into(), origin: Origin::Planned, result: None }
    }

    /// The tasks a day holds after `changes`, each made to what the one before left.
    fn after(months: &mut Months, changes: &[Change]) -> Result<(), String> {
        changes.iter().try_for_each(|change| apply(months, change, &open))
    }

    fn tasks_on<'a>(months: &'a Months, day: &str) -> Vec<&'a str> {
        months[&day[..7]].as_ref().unwrap()[day].iter().map(|entry| entry.task.as_str()).collect()
    }

    fn plan(date: &str, task: &str, position: Option<usize>) -> Change {
        Change::Plan { date: date.into(), task: task.into(), origin: Origin::Planned, position }
    }

    #[test]
    fn a_month_file_is_named_for_a_month() {
        assert_eq!(month_of(".mory/plans/2026-10.yaml"), Some("2026-10"));
        for path in [".mory/plans/2026-13.yaml", ".mory/plans/2026-00.yaml", ".mory/plans/2026-1.yaml", ".mory/plans/2026-10.yml", ".mory/plans/x/2026-10.yaml", "plans/2026-10.yaml", ".mory/plans/+026-10.yaml"] {
            assert_eq!(month_of(path), None, "{path}");
        }
        assert_eq!(month_of(&path_of("2026-10")), Some("2026-10"));
    }

    #[test]
    fn a_change_is_read_as_the_web_app_sends_it() {
        let change: Change = serde_json::from_str(&format!(r#"{{"kind":"plan","date":"2026-10-05","task":"{UUID}","origin":"interruption"}}"#)).unwrap();
        assert_eq!(change, Change::Plan { date: "2026-10-05".into(), task: UUID.into(), origin: Origin::Interruption, position: None });
        let change: Change = serde_json::from_str(&format!(r#"{{"kind":"move","from":"2026-10-05","to":"2026-11-01","task":"{UUID}","position":0}}"#)).unwrap();
        assert_eq!(change, Change::Move { from: "2026-10-05".into(), to: "2026-11-01".into(), task: UUID.into(), position: Some(0) });
        assert!(serde_json::from_str::<Change>(r#"{"kind":"collect","today":"2026-10-05","extra":1}"#).is_err());
        assert!(serde_json::from_str::<Change>(r#"{"kind":"reorder","date":"2026-10-05"}"#).is_err());
    }

    #[test]
    fn a_task_is_planned_where_it_is_put_and_only_once() {
        let day = "2026-10-05";
        let mut months = Months::new();
        after(&mut months, &[plan(day, UUID, None), plan(day, OTHER, Some(0)), plan(day, THIRD, Some(9))]).unwrap();
        assert_eq!(tasks_on(&months, day), [OTHER, UUID, THIRD]);
        // Already there: it stays where it is, whatever position is asked for.
        after(&mut months, &[plan(day, THIRD, Some(0))]).unwrap();
        assert_eq!(tasks_on(&months, day), [OTHER, UUID, THIRD]);
        // An upper-case UUID names the same task.
        after(&mut months, &[plan(day, &UUID.to_uppercase(), None)]).unwrap();
        assert_eq!(tasks_on(&months, day).len(), 3);
        assert!(after(&mut months, &[plan("2026-02-30", UUID, None)]).unwrap_err().contains("valid date"));
        assert!(after(&mut months, &[plan(day, "report", None)]).unwrap_err().contains("UUIDv4"));
    }

    #[test]
    fn an_interruption_records_work_on_a_task_already_planned() {
        let day = "2026-10-05";
        let interruption = Change::Plan { date: day.into(), task: UUID.into(), origin: Origin::Interruption, position: None };
        let mut months = Months::new();
        after(&mut months, &[plan(day, UUID, None), interruption.clone()]).unwrap();
        assert_eq!(months["2026-10"].as_ref().unwrap()[day], [Entry { result: Some(Outcome::Worked), ..planned(UUID) }]);
        let mut months = Months::new();
        after(&mut months, &[interruption]).unwrap();
        assert_eq!(months["2026-10"].as_ref().unwrap()[day], [Entry { task: UUID.into(), origin: Origin::Interruption, result: Some(Outcome::Worked) }]);
        let missed = Change::Record { date: day.into(), task: UUID.into(), result: Some(Outcome::Missed) };
        assert!(after(&mut months, &[missed]).unwrap_err().contains("planned entry"));
    }

    #[test]
    fn a_result_is_recorded_and_taken_back() {
        let day = "2026-10-05";
        let record = |result| Change::Record { date: day.into(), task: UUID.into(), result };
        let mut months = Months::new();
        assert_eq!(after(&mut months, &[record(Some(Outcome::Worked))]), Err("This task is not planned on that date.".to_owned()));
        after(&mut months, &[plan(day, UUID, None), record(Some(Outcome::Missed))]).unwrap();
        assert_eq!(months["2026-10"].as_ref().unwrap()[day][0].result, Some(Outcome::Missed));
        after(&mut months, &[record(None)]).unwrap();
        assert_eq!(months["2026-10"].as_ref().unwrap()[day], [planned(UUID)]);
    }

    #[test]
    fn a_task_taken_off_a_day_leaves_the_day() {
        let day = "2026-10-05";
        let unplan = Change::Unplan { date: day.into(), task: UUID.into() };
        let mut months = Months::new();
        assert_eq!(after(&mut months, &[unplan.clone()]), Err("This task is not planned on that date.".to_owned()));
        after(&mut months, &[plan(day, UUID, None), unplan]).unwrap();
        assert_eq!(write(months["2026-10"].as_ref().unwrap()), "2026-10-05: []\n");
    }

    #[test]
    fn an_entry_moves_within_its_day_and_to_another_month() {
        let day = "2026-10-31";
        let next = "2026-11-01";
        let moved = |from: &str, to: &str, task: &str, position| Change::Move { from: from.into(), to: to.into(), task: task.into(), position };
        let mut months = Months::new();
        after(&mut months, &[plan(day, UUID, None), plan(day, OTHER, None), plan(day, THIRD, None)]).unwrap();
        // Within a day the position counts the entries left once the one moved is taken out.
        after(&mut months, &[moved(day, day, UUID, Some(1))]).unwrap();
        assert_eq!(tasks_on(&months, day), [OTHER, UUID, THIRD]);
        after(&mut months, &[moved(day, day, OTHER, None)]).unwrap();
        assert_eq!(tasks_on(&months, day), [UUID, THIRD, OTHER]);
        // To another day it goes as it is, its result with it.
        after(&mut months, &[Change::Record { date: day.into(), task: THIRD.into(), result: Some(Outcome::Worked) }, plan(next, UUID, None), moved(day, next, THIRD, Some(0))]).unwrap();
        assert_eq!(tasks_on(&months, day), [UUID, OTHER]);
        assert_eq!(months["2026-11"].as_ref().unwrap()[next], [Entry { result: Some(Outcome::Worked), ..planned(THIRD) }, planned(UUID)]);
        assert_eq!(after(&mut months, &[moved(day, next, UUID, None)]), Err("This task is already planned on the destination day.".to_owned()));
        assert_eq!(after(&mut months, &[moved(day, next, THIRD, None)]), Err("This task is not planned on the source day.".to_owned()));
    }

    #[test]
    fn a_month_that_does_not_read_is_not_written() {
        let mut months = Months::from([("2026-10".to_owned(), Err("bad".to_owned()))]);
        let refused = after(&mut months, &[plan("2026-10-05", UUID, None)]).unwrap_err();
        assert_eq!(refused, ".mory/plans/2026-10.yaml is invalid; fix it before writing: bad");
        // A move is refused before its source is touched when its destination does not read.
        after(&mut months, &[plan("2026-09-30", UUID, None)]).unwrap();
        let moved = Change::Move { from: "2026-09-30".into(), to: "2026-10-01".into(), task: UUID.into(), position: None };
        assert!(after(&mut months, &[moved]).is_err());
        assert_eq!(tasks_on(&months, "2026-09-30"), [UUID]);
    }

    #[test]
    fn collecting_marks_what_was_left_undone_and_plans_it_today() {
        let today = "2026-10-04";
        let status = |uuid: &str| match uuid {
            UUID => Some("todo".to_owned()),
            OTHER => Some("done".to_owned()),
            // THIRD names no task there is.
            _ => None,
        };
        let mut months = Months::new();
        after(&mut months, &[
            plan("2026-09-30", UUID, None), plan("2026-09-30", OTHER, None), plan("2026-09-30", THIRD, None),
            plan("2026-10-03", UUID, None), plan(today, OTHER, None), plan("2026-10-05", UUID, None),
        ]).unwrap();
        months.insert("2026-08".to_owned(), Err("bad".to_owned()));
        let collect = Change::Collect { today: today.into() };
        let before = months.clone();
        apply(&mut months, &collect, &status).unwrap();
        let missed = Entry { result: Some(Outcome::Missed), ..planned(UUID) };
        assert_eq!(months["2026-09"].as_ref().unwrap()["2026-09-30"], [missed.clone(), planned(OTHER), planned(THIRD)]);
        assert_eq!(months["2026-10"].as_ref().unwrap()["2026-10-03"], [missed]);
        // Put on today once, after what was there, and the days from today on are left alone.
        assert_eq!(tasks_on(&months, today), [OTHER, UUID]);
        assert_eq!(months["2026-10"].as_ref().unwrap()["2026-10-05"], [planned(UUID)]);
        assert_eq!(months["2026-08"], before["2026-08"]);
        // Collecting again finds nothing left to collect.
        let collected = months.clone();
        apply(&mut months, &collect, &status).unwrap();
        assert_eq!(months, collected);
        // Today's month must read, since that is where the tasks go.
        months.insert("2026-10".to_owned(), Err("bad".to_owned()));
        assert!(apply(&mut months, &collect, &status).unwrap_err().starts_with("Collected nothing"));
    }

    #[test]
    fn a_commit_message_names_the_days_changed() {
        let day = "2026-10-05";
        assert_eq!(message(&[plan(day, UUID, None)]), "Update plan for 2026-10-05");
        let moved = Change::Move { from: day.into(), to: day.into(), task: UUID.into(), position: None };
        assert_eq!(message(&[moved]), "Update plan for 2026-10-05");
        assert_eq!(message(&[plan(day, UUID, None), plan("2026-10-06", UUID, None)]), "Update plans for 2026-10-05 and 2026-10-06");
        assert_eq!(message(&[plan("2026-10-07", UUID, None), plan(day, UUID, None), plan("2026-10-06", UUID, None)]), "Update plans for 2026-10-05, 2026-10-06 and 2026-10-07");
        assert_eq!(message(&[plan(day, UUID, None), Change::Collect { today: day.into() }]), "Collect undone tasks on 2026-10-05");
    }

    #[test]
    fn malformed_plans_are_refused_instead_of_dropped() {
        for day in ["2026-02-30", "2026-8-9", "../../foo", "2026-13-01", "+12026-10-05", "-0001-10-05", "+2026-10-05"] {
            assert!(date(day).is_err());
        }
        for entries in [format!("- task: {UUID}\n  origin: planned\n  extra: x"), format!("- task: {UUID}\n  origin: planned\n  result: null"), format!("- task: {UUID}\n  origin: planned\n- task: {UUID}\n  origin: planned"), "- task: bad\n  origin: planned".into()] {
            let text = format!("2026-10-05:\n{}", entries.lines().map(|line| format!("    {line}\n")).collect::<String>());
            assert!(read(&text, "2026-10").is_err(), "{text}");
        }
    }
}
