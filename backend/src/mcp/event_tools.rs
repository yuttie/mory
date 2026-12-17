//! The event tools. An event is an entry in a note's `events:` map, keyed by its name, so these
//! are frontmatter edits like the task tools.
//!
//! Three details are what a model gets wrong unaided, so each is checked rather than trusted:
//! weekdays are three letters and may carry an ordinal, `repeat.tz` is an IANA zone name and
//! never an offset, and a datetime carries its offset while a date is bare.

use std::sync::LazyLock;

use chrono_tz::Tz;
use regex::Regex;
use rmcp::{model::CallToolResult, ErrorData};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_yaml::{Mapping, Value};

use super::frontmatter::{self, Change};
use super::tools::{alarm_list, note_to_edit, safe_path, write_note};
use super::tool_error;
use crate::models::AppState;
use crate::note_events;

/// Three letters, not iCal's two, optionally after an ordinal: `3wed` is the third Wednesday,
/// `-1fri` the last Friday. This is what separates "the third Wednesday of each month" from
/// "every three weeks on Wednesday".
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
const FREQUENCIES: [&str; 4] = ["daily", "weekly", "monthly", "yearly"];

/// A moment as the notes spell one: a bare date, or a datetime carrying its offset.
///
/// The calendar reads a datetime without an offset too, as the reader's wall clock, which is why
/// such a value has to be refused here rather than left for the calendar to catch: it would be
/// drawn, at an hour that moves with whoever reads it. Held to `urgency::is_written`, as the task
/// dates are, so the two kinds of date follow one rule.
fn check_when(key: &str, value: &str) -> Result<(), String> {
    check_unpadded(key, value)?;
    if !crate::urgency::is_written(value) {
        return Err(format!(
            "{key} {value:?} is neither a bare date (`2026-03-12`) nor a datetime carrying its \
             offset, to the second at most (`2026-03-12 19:00:00+09:00`), from the year 1000 on.",
        ));
    }
    Ok(())
}

/// Refuses white space around a value. The readers trim it, but the calendar does not: an `end`
/// of `"+90m "` is dropped with its occurrence.
fn check_unpadded(key: &str, value: &str) -> Result<(), String> {
    if value.trim() != value {
        return Err(format!("{key} {value:?} has white space around it; leave it out."));
    }
    Ok(())
}

/// A duration, as `normalizeEndTime` in `frontend/src/events.ts` reads one: `+90m`, `+1.5h`,
/// `+2 days`. Its own pattern takes `[\d.]+`, so `+.h` too, which `parseFloat` makes `NaN`, and
/// the calendar an end of "Invalid Date"; this one needs a digit.
static DURATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^\+([0-9]+(?:\.[0-9]*)?|\.[0-9]+) *(y|M|w|d|h|m|s|ms|(?i:years?|months?|weeks?|days?|hours?|minutes?|seconds?|milliseconds?))$",
    )
    .unwrap()
});

/// The longest duration an `end` may give, in days. An end past the year 9999 is one the calendar
/// cannot draw, and no event lasts a thousand years.
const LONGEST_DAYS: f64 = 1000.0 * 366.0;

/// How many days a duration `DURATION` matches is, roughly: enough to tell one that is absurd.
fn duration_days(value: &str) -> Option<f64> {
    let captures = DURATION.captures(value)?;
    let amount: f64 = captures[1].parse().ok()?;
    let per = match &captures[2] {
        "y" => 366.0,
        "M" => 31.0,
        "w" => 7.0,
        "d" => 1.0,
        "h" => 1.0 / 24.0,
        "m" => 1.0 / 1440.0,
        "s" => 1.0 / 86_400.0,
        "ms" => 1.0 / 86_400_000.0,
        long => match long.to_ascii_lowercase().trim_end_matches('s') {
            "year" => 366.0,
            "month" => 31.0,
            "week" => 7.0,
            "day" => 1.0,
            "hour" => 1.0 / 24.0,
            "minute" => 1.0 / 1440.0,
            "second" => 1.0 / 86_400.0,
            _ => 1.0 / 86_400_000.0,
        },
    };
    Some(amount * per)
}

/// A time of day, which belongs to the start's date, or the next one when it would precede it.
static TIME_OF_DAY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([01]?[0-9]|2[0-3]):[0-5][0-9](:[0-5][0-9])?$").unwrap());

/// An `end`: a moment as `check_when` takes one, a time of day, or a duration from the start.
fn check_end(value: &str) -> Result<(), String> {
    check_unpadded("end", value)?;
    if let Some(days) = duration_days(value) {
        if days > LONGEST_DAYS {
            return Err(format!("end {value:?} is more than a thousand years after the start."));
        }
        return Ok(());
    }
    if TIME_OF_DAY.is_match(value) || check_when("`end`", value).is_ok() {
        return Ok(());
    }
    Err(format!(
        "end {value:?} is none of a duration (`+90m`, `+1.5h`), a time of day (`18:30`), a bare \
         date, or a datetime carrying its offset.",
    ))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Repeat {
    /// `daily`, `weekly`, `monthly` or `yearly`.
    pub freq: String,
    #[serde(default)]
    pub interval: Option<i64>,
    /// Weekdays as three letters, optionally after an ordinal: `wed`, `3wed`, `-1fri`. An
    /// ordinal needs `freq: monthly`, where it is -4 to 5, or `yearly`, where it is -52 to 53.
    #[serde(default)]
    pub byday: Option<Vec<String>>,
    /// Days of the month, 1 to 31 or -31 to -1. Not with `freq: weekly`, and with `bymonth`,
    /// on a day one of its months has.
    #[serde(default)]
    pub bymonthday: Option<Vec<i64>>,
    /// Months, 1 to 12.
    #[serde(default)]
    pub bymonth: Option<Vec<i64>>,
    /// The week's first day, as three letters.
    #[serde(default)]
    pub wkst: Option<String>,
    /// An IANA zone name such as `Asia/Tokyo`. Never an offset: a zone maps a date to an offset,
    /// and a series crossing a daylight-saving boundary needs the name to do it.
    #[serde(default)]
    pub tz: Option<String>,
    /// When the series stops, not before the event's `start`. Mutually exclusive with `count`.
    #[serde(default)]
    pub until: Option<String>,
    /// How many occurrences, 1 to 4294967295. Mutually exclusive with `until`.
    #[serde(default)]
    pub count: Option<i64>,
}

impl Repeat {
    fn to_value(&self) -> Result<Value, String> {
        if !FREQUENCIES.contains(&self.freq.as_str()) {
            return Err(format!(
                "{:?} is not a frequency. Use one of: {}.",
                self.freq,
                FREQUENCIES.join(", "),
            ));
        }
        if self.until.is_some() && self.count.is_some() {
            return Err("A rule has `until` or `count`, never both.".to_owned());
        }
        // `note_events` holds an interval in a `u16`, and the web app refuses a rule past it.
        if self.interval.is_some_and(|interval| !(1..=65_535).contains(&interval)) {
            return Err("`interval` must be a whole number from 1 to 65535.".to_owned());
        }

        let mut repeat = Mapping::new();
        repeat.insert("freq".into(), self.freq.as_str().into());
        if let Some(interval) = self.interval {
            repeat.insert("interval".into(), interval.into());
        }
        if let Some(byday) = &self.byday {
            let mut days = Vec::with_capacity(byday.len());
            for day in byday {
                days.push(Value::String(check_weekday(day, &self.freq)?));
            }
            repeat.insert("byday".into(), Value::Sequence(days));
        }
        if let Some(bymonthday) = &self.bymonthday {
            if let Some(bad) = bymonthday.iter().find(|day| **day == 0 || day.abs() > 31) {
                return Err(format!("{bad} is not a day of the month."));
            }
            repeat.insert(
                "bymonthday".into(),
                Value::Sequence(bymonthday.iter().map(|day| (*day).into()).collect()),
            );
        }
        if let Some(bymonth) = &self.bymonth {
            if let Some(bad) = bymonth.iter().find(|month| !(1i64..=12).contains(month)) {
                return Err(format!("{bad} is not a month."));
            }
            repeat.insert(
                "bymonth".into(),
                Value::Sequence(bymonth.iter().map(|month| (*month).into()).collect()),
            );
        }
        if let Some(wkst) = &self.wkst {
            let lowered = wkst.to_ascii_lowercase();
            if !WEEKDAYS.contains(&lowered.as_str()) {
                return Err(format!(
                    "`wkst` is a weekday as three letters: {}.",
                    WEEKDAYS.join(", "),
                ));
            }
            repeat.insert("wkst".into(), lowered.into());
        }
        if let Some(tz) = &self.tz {
            check_timezone(tz)?;
            repeat.insert("tz".into(), tz.as_str().into());
        }
        if let Some(until) = &self.until {
            check_when("`until`", until)?;
            repeat.insert("until".into(), until.as_str().into());
        }
        if let Some(count) = self.count {
            if count < 1 {
                return Err("`count` must be at least 1.".to_owned());
            }
            repeat.insert("count".into(), count.into());
        }
        Ok(Value::Mapping(repeat))
    }
}

/// A weekday, with its ordinal if it has one.
fn check_weekday(day: &str, freq: &str) -> Result<String, String> {
    let lowered = day.trim().to_ascii_lowercase();
    // Checked, because three bytes back can land inside a multibyte character, and `day` is
    // whatever the model sent. A split there cannot end in a weekday anyway, so the whole of it
    // goes to the name and is refused as one.
    let (ordinal, name) = lowered
        .split_at_checked(lowered.len().saturating_sub(3))
        .unwrap_or(("", &lowered));
    if !WEEKDAYS.contains(&name) {
        return Err(format!(
            "{day:?} is not a weekday. These are three letters, not iCal's two: {}. An ordinal \
             may come first, as in `3wed` or `-1fri`.",
            WEEKDAYS.join(", "),
        ));
    }
    if !ordinal.is_empty() {
        // As `toWeekday` in `frontend/src/recurrence.ts` reads one: digits after an optional
        // minus, never a plus, and never zero, which rrule throws on.
        let digits = ordinal.strip_prefix('-').unwrap_or(ordinal);
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(format!("{day:?} has an ordinal that is not a number, such as `3` or `-1`."));
        }
        if digits.bytes().all(|byte| byte == b'0') {
            return Err(format!("{day:?} has an ordinal of zero; the first is `1`, the last `-1`."));
        }
        // An ordinal picks a weekday within a period, so there has to be a period to pick within.
        if freq != "monthly" && freq != "yearly" {
            return Err(format!(
                "{day:?} carries an ordinal, which needs `freq: monthly` or `yearly`. For \
                 \"every three weeks on Wednesday\", use `freq: weekly` with `interval: 3` and \
                 a plain `wed`.",
            ));
        }
    }
    Ok(lowered)
}

/// An IANA zone name, checked by asking chrono to resolve it.
///
/// An offset here would be silently wrong rather than loudly wrong: it works until the series
/// crosses a daylight-saving boundary, and then every occurrence after it is an hour out.
fn check_timezone(tz: &str) -> Result<(), String> {
    if tz.starts_with(['+', '-']) || tz.contains(':') || tz.eq_ignore_ascii_case("z") {
        return Err(format!(
            "`tz` is an IANA zone name such as `Asia/Tokyo`, not the offset {tz:?}. A zone maps \
             a date to an offset, which is what a rule crossing a daylight-saving change needs.",
        ));
    }
    if tz.parse::<chrono_tz::Tz>().is_err() {
        return Err(format!(
            "{tz:?} is not an IANA zone name. They look like `Asia/Tokyo` or `Europe/London`.",
        ));
    }
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventArgs {
    /// The note's exact repository path.
    pub path: String,
    /// The event's name, which is its key in the note's `events:` map.
    pub name: String,
    /// The commit message.
    pub message: String,
    /// The `version` read_note gave for the note, or list_events for a change made of what it
    /// listed. The event is checked whole: one that changed since, in the web app or by another
    /// tool, is left as it is rather than losing that change, and a change since to the rest of
    /// the note is kept.
    #[schemars(required)]
    pub version: Option<String>,

    /// The event's own occurrence, apart from any it lists under `instances`. A bare date for a
    /// whole day (`2026-03-12`), or a datetime carrying its offset (`2026-03-12 19:00:00+09:00`).
    /// The shape is what makes it an all-day event. An event that lists its occurrences needs
    /// none.
    #[serde(default)]
    pub start: Option<String>,
    /// When it ends: a datetime, a bare time of day, or a duration such as `+1.5h`.
    #[serde(default)]
    pub end: Option<String>,
    #[serde(default)]
    pub finished: Option<bool>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    /// The id of an event category configured under `categories:` in `.mory/calendars.yaml`.
    /// The web app draws the event in the category's colour, unless the event sets its own, and
    /// with the category's name template. Must be configured already; `list_events` lists them.
    #[serde(default)]
    pub category: Option<String>,
    /// When it rings, as a list: offsets from the start (`-10m` before it, `+1h` after, in w, d,
    /// h, m or s) or times on the start's day (`09:00`, `-1d 18:00`). The sign is required, so
    /// `10m` is refused. Without one it rings at its start if it is timed, never if all-day,
    /// unless its category or the config says otherwise. An empty list silences it; name
    /// `alarms` in `clear` to go back to the category's and the config's.
    #[serde(default)]
    pub alarms: Option<Vec<String>>,
    /// A recurrence rule.
    #[serde(default)]
    pub repeat: Option<Repeat>,
    /// Occurrences the rule generates that should not happen. Matched by instant, not by
    /// spelling: `2026-01-30 10:00:00+09:00` and the same moment written another way are the
    /// same occurrence.
    #[serde(default)]
    pub exclusions: Option<Vec<String>>,
    /// Occurrences to add to the event's list of them, each with its own `start`: for an event
    /// that happens on dates no rule describes, such as the next meeting of a committee. They
    /// join the list the event keeps, `instances` or the older `times`, where their date puts
    /// them: newest or oldest first as the list runs, as the note's other lists run when it is too
    /// short to show, else newest first; at the end of a list in no order. Taking one out with
    /// `remove_instances` and adding it here replaces it, with only the fields given here.
    #[serde(default)]
    pub add_instances: Option<Vec<Instance>>,
    /// Occurrences to take off the event's list, named by their `start`. Matched by instant, so
    /// the note's own spelling (`2025-03-14 16:00`) and the same moment with its offset both
    /// name it; a bare date names a whole-day occurrence, never one at midnight. Every occurrence
    /// listed at that moment is removed.
    #[serde(default)]
    pub remove_instances: Option<Vec<String>>,
    /// Keys to remove from the event entirely.
    #[serde(default)]
    pub clear: Option<Vec<String>>,
}

const EVENT_KEYS: [&str; 14] = [
    "start", "end", "finished", "color", "note", "location", "url", "category", "alarms", "repeat",
    "exclusions", "overrides", "instances", "times",
];

/// One occurrence in an event's list of them.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Instance {
    /// When it starts: a bare date for a whole day, or a datetime carrying its offset.
    pub start: String,
    /// When it ends: a datetime, a bare time of day, or a duration such as `+1.5h`.
    #[serde(default)]
    pub end: Option<String>,
    #[serde(default)]
    pub finished: Option<bool>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    /// What this occurrence is called, in place of the event's name.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    /// When this occurrence rings, in place of the event's `alarms`, and spelt as they are.
    #[serde(default)]
    pub alarms: Option<Vec<String>>,
}

impl Instance {
    /// The entry as the list holds it, its keys in the order the schema lists them.
    fn to_value(&self) -> Result<Value, String> {
        check_when("An instance's `start`", &self.start)?;
        let mut entry = Mapping::new();
        entry.insert("start".into(), self.start.as_str().into());
        if let Some(end) = &self.end {
            check_end(end)?;
            entry.insert("end".into(), end.as_str().into());
        }
        if let Some(finished) = self.finished {
            entry.insert("finished".into(), finished.into());
        }
        for (key, value) in [
            ("color", &self.color),
            ("note", &self.note),
            ("name", &self.name),
            ("location", &self.location),
            ("url", &self.url),
        ] {
            if let Some(value) = value {
                entry.insert(key.into(), value.as_str().into());
            }
        }
        if let Some(alarms) = &self.alarms {
            entry.insert("alarms".into(), alarm_list(alarms)?);
        }
        Ok(Value::Mapping(entry))
    }
}

/// The changes an `EventArgs` asks for, under `events.<name>`.
fn event_changes(args: &EventArgs) -> Result<Vec<Change>, String> {
    let mut changes = Vec::new();
    for key in args.clear.as_deref().unwrap_or_default() {
        if !EVENT_KEYS.contains(&key.as_str()) {
            return Err(format!(
                "{key:?} is not an event key. Clear one of: {}.",
                EVENT_KEYS.join(", "),
            ));
        }
        changes.push(Change::remove(&["events", &args.name, key]));
    }

    let mut set = |key: &str, value: Value| {
        changes.push(Change::set(&["events", &args.name, key], value));
    };
    if let Some(start) = &args.start {
        check_when("`start`", start)?;
        set("start", start.as_str().into());
    }
    if let Some(end) = &args.end {
        check_end(end)?;
        set("end", end.as_str().into());
    }
    if let Some(finished) = args.finished {
        set("finished", finished.into());
    }
    for (key, value) in [
        ("color", &args.color),
        ("note", &args.note),
        ("location", &args.location),
        ("url", &args.url),
        ("category", &args.category),
    ] {
        if let Some(value) = value {
            set(key, value.as_str().into());
        }
    }
    if let Some(alarms) = &args.alarms {
        set("alarms", alarm_list(alarms)?);
    }
    if let Some(repeat) = &args.repeat {
        set("repeat", repeat.to_value()?);
    }
    if let Some(exclusions) = &args.exclusions {
        for at in exclusions {
            check_when("An exclusion", at)?;
        }
        set(
            "exclusions",
            Value::Sequence(exclusions.iter().map(|at| Value::String(at.clone())).collect()),
        );
    }
    Ok(changes)
}

/// The list edits `add_instances` and `remove_instances` ask for.
///
/// Worked out against the event as the note declares it, since which list an occurrence joins,
/// and where in it, depends on what is listed already. Each list edit is an item inserted or
/// removed in place, so the items around it keep their lines, flow style and comments included.
///
/// A start the note writes without an offset is read in `zone`, which is moried's own: the one
/// reader the server has, and the zone `list_tasks` reads a task's dates in.
fn instance_changes(args: &EventArgs, event: Option<&Value>, usual: Order, zone: Tz) -> Result<Vec<Change>, String> {
    let adds = args.add_instances.as_deref().unwrap_or_default();
    let removes = args.remove_instances.as_deref().unwrap_or_default();
    if adds.is_empty() && removes.is_empty() {
        return Ok(Vec::new());
    }
    let drawn = drawn_list(event);
    if let Some(key) = args.clear.iter().flatten().find(|key| Some(key.as_str()) == drawn) {
        return Err(format!("Clear `{key}` or change its occurrences, not both at once."));
    }
    let starts_at = |item: &Value| note_events::instant_of(item.get("start"), zone);
    // The calendar draws `2024-05-01` all day and `2024-05-01 00:00:00+09:00` at midnight: the
    // same instant, two occurrences.
    let starts = |start: Option<&Value>, at: i64, whole_day: bool| {
        note_events::instant_of(start, zone) == Some(at) && is_date_only(start) == whole_day
    };
    let is = |item: &Value, at: i64, whole_day: bool| starts(item.get("start"), at, whole_day);
    // The event's own occurrence as the edit leaves it, which the calendar draws beside the list.
    let own_start = match &args.start {
        Some(start) => Some(Value::String(start.clone())),
        None if args.clear.iter().flatten().any(|key| key == "start") => None,
        None => event.and_then(|event| event.get("start")).cloned(),
    };

    // The list as it stands, edited here as the note will be, so that each index is the one the
    // change before it left. Its order is read before any of that: a newest-first list that a
    // removal leaves holding one item no longer shows it.
    let mut lists: Vec<(&str, Vec<Value>, Order)> = Vec::new();
    if let Some(key) = drawn {
        let Some(list) = event.and_then(|event| event.get(key)?.as_sequence()) else {
            return Err(format!(
                "`{key}` in {:?} is not a list of occurrences. Use read_note and update_note to \
                 repair it.",
                args.name,
            ));
        };
        let order = if list.len() < 2 { usual } else { order_of(list, starts_at) };
        lists.push((key, list.clone(), order));
    }
    let mut changes = Vec::new();

    for start in removes {
        // The reader is as lenient as `dayjs`, which takes `2024-05`, `20240501` and `2024/05/01`
        // for the first of May; a name that vague is more likely a mistake than that day.
        let dated = NAMED_START.is_match(start);
        let Some(at) = note_events::instant_of(Some(&Value::String(start.clone())), zone).filter(|_| dated) else {
            return Err(format!(
                "{start:?} is not a moment. Name an occurrence by its `start`, as the note writes \
                 it or with its offset.",
            ));
        };
        let whole_day = is_date_only(Some(&Value::String(start.clone())));
        let mut found = false;
        for (key, list, _) in &mut lists {
            while let Some(index) = list.iter().position(|item| is(item, at, whole_day)) {
                list.remove(index);
                changes.push(Change::remove_item(&["events", &args.name, key], index));
                found = true;
            }
        }
        if !found {
            let listed: Vec<&str> = lists
                .iter()
                .flat_map(|(_, list, _)| list.iter().filter_map(|item| item.get("start")?.as_str()))
                .collect();
            if listed.is_empty() {
                return Err(format!("{:?} lists no occurrences to remove.", args.name));
            }
            return Err(format!(
                "{:?} lists no occurrence starting at {start:?}. Those it lists start at: {}.",
                args.name,
                listed.join(", "),
            ));
        }
    }

    // New occurrences join the list the calendar draws, so an event is never given a second list
    // by being added to.
    if !adds.is_empty() && lists.is_empty() {
        lists.push(("instances", Vec::new(), usual));
    }
    for instance in adds {
        let value = instance.to_value()?;
        let Some(at) = starts_at(&value) else {
            return Err(format!("An instance's `start` {:?} could not be read.", instance.start));
        };
        let whole_day = is_date_only(value.get("start"));
        if lists.iter().any(|(_, list, _)| list.iter().any(|item| is(item, at, whole_day))) {
            return Err(format!(
                "{:?} already lists an occurrence starting at {:?}. To change it, name it in \
                 `remove_instances` as well.",
                args.name, instance.start,
            ));
        }
        if starts(own_start.as_ref(), at, whole_day) {
            return Err(format!(
                "{:?} starts at {:?} itself, so an occurrence listed there would be drawn twice.",
                args.name, instance.start,
            ));
        }
        let (key, list, order) = &mut lists[0];
        let index = place_for(list, at, *order, starts_at);
        list.insert(index, value.clone());
        changes.push(Change::insert(&["events", &args.name, key], index, value));
    }
    Ok(changes)
}

/// Whether a start is a bare date, as `isDateOnly` in `frontend/src/events.ts` tells one.
fn is_date_only(start: Option<&Value>) -> bool {
    start.and_then(Value::as_str).is_some_and(|text| {
        let text = text.trim();
        text.len() == 10
            && text.bytes().enumerate().all(|(index, byte)| {
                if index == 4 || index == 7 { byte == b'-' } else { byte.is_ascii_digit() }
            })
    })
}

/// Which of an event's lists the calendar draws, as `occurrencesOf` in `frontend/src/api.ts` picks
/// it: `instances` unless it is missing or null, else the older `times`. The other is never drawn,
/// so the tools neither search it nor add to it, and an occurrence there does not count as one.
fn drawn_list(event: Option<&Value>) -> Option<&'static str> {
    let event = event?;
    ["instances", "times"].into_iter().find(|key| event.get(*key).is_some_and(|value| !value.is_null()))
}

/// How an occurrence to remove is named: its whole date, then its time if it has one.
static NAMED_START: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}(?:$|[ T][0-9])").unwrap());

/// The order a list keeps its occurrences in. The notes keep both.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Order {
    Ascending,
    Descending,
    /// Neither, or a start that cannot be read.
    None,
}

fn order_of(list: &[Value], starts_at: impl Fn(&Value) -> Option<i64>) -> Order {
    let Some(starts) = list.iter().map(starts_at).collect::<Option<Vec<_>>>() else {
        return Order::None;
    };
    if starts.is_sorted() {
        Order::Ascending
    }
    else if starts.is_sorted_by(|a, b| a >= b) {
        Order::Descending
    }
    else {
        Order::None
    }
}

/// The order taken for a list too short to show one: the order most of the note's other lists
/// keep, else newest first, as 113 of the 152 ordered lists in the real notes do.
fn usual_order(events: Option<&Value>, name: &str, zone: Tz) -> Order {
    let starts_at = |item: &Value| note_events::instant_of(item.get("start"), zone);
    let (mut ascending, mut descending) = (0, 0);
    for (key, event) in events.and_then(Value::as_mapping).into_iter().flatten() {
        let list = drawn_list(Some(event)).and_then(|drawn| event.get(drawn)?.as_sequence());
        let Some(list) = list.filter(|list| list.len() > 1 && key.as_str() != Some(name)) else {
            continue;
        };
        match order_of(list, starts_at) {
            Order::Ascending => ascending += 1,
            Order::Descending => descending += 1,
            Order::None => {},
        }
    }
    if ascending > descending { Order::Ascending } else { Order::Descending }
}

/// Where an occurrence starting at `at` goes in `list`: where its date puts it in the list's
/// order, or at the end of a list that keeps none.
fn place_for(list: &[Value], at: i64, order: Order, starts_at: impl Fn(&Value) -> Option<i64>) -> usize {
    let mut starts = list.iter().map(starts_at);
    let next = match order {
        Order::Ascending => starts.position(|start| start.is_some_and(|start| start > at)),
        Order::Descending => starts.position(|start| start.is_some_and(|start| start < at)),
        Order::None => None,
    };
    next.unwrap_or(list.len())
}

/// Refuses a category `.mory/calendars.yaml` does not configure.
///
/// The web app would draw the event without it and report it as unknown, so an unconfigured id is
/// a typo or an invention either way. A nested id must be configured itself, as the web app
/// requires: were its parent enough, a misspelt child would never be reported.
fn check_category(id: &str, configured: &[String]) -> Result<(), String> {
    if configured.iter().any(|configured| configured == id) {
        return Ok(());
    }
    if configured.is_empty() {
        return Err(format!(
            "No event categories are configured, so {id:?} would be reported as unknown. They \
             are defined under `categories:` in `.mory/calendars.yaml`, which the web app's \
             settings edit.",
        ));
    }
    Err(format!(
        "{id:?} is not a configured event category. Use one of: {}.",
        configured.join(", "),
    ))
}

/// Whether the note already declares an event by this name.
fn has_event(text: &str, name: &str) -> bool {
    event_in(text, name).is_some()
}

/// Refuses a call where the note declares events the calendar draws but these tools cannot reach:
/// items of an `events` written as a list, which it names by their place in it, and an event keyed
/// by a number or a boolean, which it names by the key's text as the listing spells it
/// (`listed_key`, `note_events::declared_events`), as list_events and list_agenda name them too. The tools find an event only by a key that is
/// text, as the in-place editor edits one, so an update or a removal of such an event answered
/// that the note declares none of that name, against the list it was named from, and an add was
/// refused for the shape of the note, without saying what in it.
///
/// Teaching the editor such keys is not worth it: quoting the key, or writing `events` as a
/// mapping, makes the event one the tools change, and the calendar draws it as before.
fn check_reachable(text: &str, name: &str) -> Result<(), String> {
    let events = frontmatter::value(text).and_then(|root| root.get("events").cloned());
    match events {
        Some(Value::Sequence(_)) => Err(format!(
            "`events` in this note's frontmatter is a list, not a mapping: the calendar draws each \
             item as an event named by its place in the list (\"0\", \"1\", ...), but the event \
             tools find an event only by its key in a mapping, so nothing was written. Write \
             `events` as a mapping, each event under its name. {}",
            frontmatter::AS_TEXT,
        )),
        Some(Value::Mapping(events)) => {
            // Named as the listing names it, which list_events names the event by.
            let keyed = events.keys().find(|key| !key.is_string() && crate::listed_key(key).ok().as_deref() == Some(name));
            let Some(key) = keyed else {
                return Ok(());
            };
            let kind = if key.is_bool() { "boolean" } else { "number" };
            // The listing keeps only the later of the two, as JavaScript does, so the tools would
            // edit an event under its text key that nothing draws where that key comes first.
            if events.contains_key(name) {
                return Err(format!(
                    "this note's `events` keys two events {name:?}, one by text and one by the \
                     {kind} {name}, and the listing keeps only the later, as JSON holds one, so \
                     nothing was written. Rename one to keep both. {}",
                    frontmatter::AS_TEXT,
                ));
            }
            Err(format!(
                "{name:?} is keyed by the {kind} {name} in this note's `events`, not by text: the \
                 calendar draws it under that name, but the event tools find an event only by a \
                 key that is text, so nothing was written. Quote its key, as `\"{name}\":`. {}",
                frontmatter::AS_TEXT,
            ))
        },
        _ => Ok(()),
    }
}

fn event_in(text: &str, name: &str) -> Option<Value> {
    frontmatter::value(text).and_then(|root| root.get("events")?.as_mapping()?.get(name).cloned())
}

/// What is wrong with an event's shape, in the terms `frontend/src/metadata-schema.json` sets
/// with its `anyOf` and `dependencies`: something to draw, and a rule under what adjusts it.
///
/// Stricter than the schema in one place: an empty list of instances satisfies it, but draws
/// nothing, so it does not count as an occurrence here, and nor does a list the calendar does not
/// draw.
fn shape_faults(event: Option<&Value>) -> Vec<&'static str> {
    let Some(event) = event else {
        return Vec::new();
    };
    // An event whose last key went is `null` rather than an empty mapping, and has as little.
    let empty = Mapping::new();
    let event = event.as_mapping().unwrap_or(&empty);
    let has = |key: &str| event.get(key).is_some_and(|value| !value.is_null());
    let wrapped = Value::Mapping(event.clone());
    let listed = drawn_list(Some(&wrapped)).is_some_and(|key| {
        event.get(key).and_then(Value::as_sequence).is_some_and(|list| !list.is_empty())
    });
    let mut faults = Vec::new();
    if !has("start") && !listed {
        faults.push(
            "It would have nothing to draw: no `start` and no listed occurrence. Use \
             remove_event to remove an event.",
        );
    }
    if has("repeat") && !has("start") {
        faults.push("A `repeat` rule recurs from the event's `start`, so it needs one.");
    }
    if has("exclusions") && !has("repeat") {
        faults.push("`exclusions` take occurrences out of a `repeat` rule, so they need one.");
    }
    if has("overrides") && !has("repeat") {
        faults.push("`overrides` change occurrences of a `repeat` rule, so they need one.");
    }
    faults
}

/// Refuses an edit that leaves the event in a shape the schema forbids.
///
/// Only a fault the edit brings is refused. A note already in such a shape was written by hand
/// or by an older app, and refusing every later edit to it would leave a model only update_note,
/// which checks nothing.
fn check_shape(text: &str, edited: &str, name: &str) -> Result<(), String> {
    let before = shape_faults(event_in(text, name).as_ref());
    let after = shape_faults(event_in(edited, name).as_ref());
    let brought: Vec<_> = after.into_iter().filter(|fault| !before.contains(fault)).collect();
    if brought.is_empty() {
        return Ok(());
    }
    Err(format!("{name:?} was not changed. {}", brought.join(" ")))
}

/// Why the calendar would draw nothing of an event's rule, as `note_events::rule_fault` says, or
/// `None` when it reads the rule or the event has none to read.
fn rule_fault(event: Option<&Value>, zone: Tz) -> Option<Option<String>> {
    let event = event?.as_mapping()?;
    let (repeat, start) = (note_events::present(event.get("repeat"))?, note_events::present(event.get("start"))?);
    let reader = note_events::Reader { zone, now: chrono::Utc::now() };
    note_events::rule_fault(repeat, start, &reader).err()
}

/// Refuses an edit that leaves the event with a rule `note_events` expands nothing of, and the
/// calendar with it: `Repeat::to_value` checks each part of a rule on its own, and this the rule
/// as a whole, against the event's `start`, by the expander's own checks rather than a copy of
/// them.
///
/// A rule the note already had is let be when the edit neither gives one nor changes what is wrong
/// with it, as `check_shape` lets a fault be, but one the edit gives is held to the check whatever
/// the note had: it is the tool's own writing.
fn check_rule(text: &str, edited: &str, name: &str, gives_rule: bool, zone: Tz) -> Result<(), String> {
    let Some(fault) = rule_fault(event_in(edited, name).as_ref(), zone) else {
        return Ok(());
    };
    if !gives_rule && rule_fault(event_in(text, name).as_ref(), zone).as_ref() == Some(&fault) {
        return Ok(());
    }
    // `note_events` says why only where the crate refuses the rule; these are some of the rules
    // it refuses itself, past what `Repeat::to_value` checks.
    let reason = fault.unwrap_or_else(|| {
        "it is no rule the calendar reads, as one counting past 4294967295 is not, nor one with an \
         ordinal past what its period counts, nor one naming months in `bymonth` that have none of \
         the days in `bymonthday`, as February has no 30th."
            .to_owned()
    });
    Err(format!(
        "{name:?} was not changed. Its `repeat` rule is not one the calendar can expand from its \
         `start`, so none of its occurrences would be drawn or ring: {reason}",
    ))
}

pub async fn add_event(state: &AppState, args: EventArgs) -> Result<CallToolResult, ErrorData> {
    let path = match safe_path(&args.path) {
        Ok(path) => path,
        Err(message) => return Ok(tool_error(message)),
    };
    let Some((text, expected)) = note_to_edit(state, &path).await? else {
        return Ok(tool_error(format!("No note at {path:?}.")));
    };
    // Before looking for the event, which a block these tools do not read would hide, as would a
    // key they do not take.
    if let Err(error) = frontmatter::check_fences(&text) {
        return Ok(tool_error(error.to_string()));
    }
    if let Err(message) = check_reachable(&text, &args.name) {
        return Ok(tool_error(message));
    }
    let zone = crate::urgency::local_zone();
    let made_of = |version: &str| state.content_at_version(version);
    let read = text_at(args.version.as_deref(), &made_of);
    let says_already = says_already(&text, read.as_deref(), &args, Asks::Whole, zone);
    if let Err(message) = check_version(&path, &args.name, args.version.as_deref(), (&expected, &text), says_already, &made_of) {
        return Ok(tool_error(message));
    }
    if says_already {
        return Ok(tool_error(format!("{path:?} already says all of that, so nothing was committed.")));
    }
    if has_event(&text, &args.name) {
        return Ok(tool_error(format!(
            "{:?} already declares an event named {:?}. Use update_event to change it.",
            path, args.name,
        )));
    }
    // An event with no time is not an event; a rule alone has nothing to recur from.
    if args.start.is_none() && args.add_instances.as_ref().is_none_or(Vec::is_empty) {
        return Ok(tool_error(
            "A new event needs a `start`, or occurrences in `add_instances`: a bare date for a \
             whole day, or a datetime carrying its offset.",
        ));
    }
    apply_event(state, &path, (&text, &expected), &args, zone, false).await
}

pub async fn update_event(state: &AppState, args: EventArgs) -> Result<CallToolResult, ErrorData> {
    let path = match safe_path(&args.path) {
        Ok(path) => path,
        Err(message) => return Ok(tool_error(message)),
    };
    let Some((text, expected)) = note_to_edit(state, &path).await? else {
        return Ok(tool_error(format!("No note at {path:?}.")));
    };
    // Before looking for the event, which a block these tools do not read would hide, as would a
    // key they do not take.
    if let Err(error) = frontmatter::check_fences(&text) {
        return Ok(tool_error(error.to_string()));
    }
    if let Err(message) = check_reachable(&text, &args.name) {
        return Ok(tool_error(message));
    }
    let zone = crate::urgency::local_zone();
    let made_of = |version: &str| state.content_at_version(version);
    let read = text_at(args.version.as_deref(), &made_of);
    let says_already = says_already(&text, read.as_deref(), &args, Asks::Part, zone);
    if let Err(message) = check_version(&path, &args.name, args.version.as_deref(), (&expected, &text), says_already, &made_of) {
        return Ok(tool_error(message));
    }
    if !has_event(&text, &args.name) {
        return Ok(tool_error(format!(
            "{:?} declares no event named {:?}. Use list_events to see what it has, or add_event \
             to make one.",
            path, args.name,
        )));
    }
    apply_event(state, &path, (&text, &expected), &args, zone, says_already).await
}

/// Whether a change of the event `name` may be made of the note at `version`, where `read` is the
/// version the note has now and `now` its text: where the event reads in the version named as it
/// does now, whatever else in the note changed since, as the edit is made in place and keeps that.
/// The event is weighed whole, since what one of its keys means hangs on the rest: an exclusion
/// on the rule's occurrences, an occurrence added on the order of the list.
///
/// A change the note already says all of (`says_already`) passes whatever version it names, as
/// it writes nothing and says so: a call made again, as a client makes one whose answer was lost,
/// is then not told the event changed since, when what changed it was the call itself.
fn check_version(
    path: &str,
    name: &str,
    version: Option<&str>,
    (read, now): (&str, &str),
    says_already: bool,
    made_of: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<(), String> {
    // A blank one names no version, rather than one the note has changed since.
    let Some(version) = version.and_then(crate::models::version_named) else {
        return Err(format!(
            "{path:?} was not changed: name the `version` read_note or list_events gave for it, so \
             that a change made there since, in the web app or by another tool, is not undone \
             unseen. Read it with read_note and pass that version. Nothing was written.",
        ));
    };
    if says_already || crate::models::same_version(&version, read) {
        return Ok(());
    }
    let alike = made_of(&version)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .is_some_and(|made_of| event_in(&made_of, name) == event_in(now, name));
    if alike {
        return Ok(());
    }
    Err(format!(
        "{path:?} has changed since that version in the event {name:?}, or the version is not one \
         read_note or list_events gave for it. Nothing was written. Read it again with read_note, \
         and make the change of what it holds now with the version that gives.",
    ))
}

/// How much of its event a change says.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Asks {
    /// All of it, as an add does: a key it does not give, the event it makes does not have.
    Whole,
    /// The keys and the occurrences it names, as an update does, the rest left as it is.
    Part,
}

/// Whether the note `text` already says all `args` asks of its event, which it then has: where
/// the call, made of `text` or of the note it was made of (`read`), leaves the event as `text` has
/// it.
///
/// Made of `text`, a change of keys the note already has finds them. Made of `read`, a call made
/// again after its answer was lost finds itself whatever it did: an occurrence it added is there,
/// and one it took away is gone, so adding or taking it away again would be refused, and the
/// event then reads otherwise than in `read`.
///
/// An add says the whole event, so it is made of the note without it: one of its name made since
/// with more to it, a rule or an alarm, is an event the call has not seen, and taking it for the
/// add made again would tell the model the event is there as it gave it.
fn says_already(text: &str, read: Option<&str>, args: &EventArgs, asks: Asks, zone: Tz) -> bool {
    let Some(event) = event_in(text, &args.name) else {
        return false;
    };
    let leaves_it = |of: &str| {
        let of = match asks {
            Asks::Part => Some(of.to_owned()),
            Asks::Whole => frontmatter::apply(of, &[Change::remove(&["events", &args.name])]).ok(),
        };
        of.and_then(|of| edited_event(&of, args, zone).ok())
            .is_some_and(|made| event_in(&made, &args.name).as_ref() == Some(&event))
    };
    leaves_it(text) || read.is_some_and(leaves_it)
}

/// The note at the version a call names, where the repository holds one.
fn text_at(version: Option<&str>, made_of: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<String> {
    made_of(version?).and_then(|bytes| String::from_utf8(bytes).ok())
}

async fn apply_event(
    state: &AppState,
    path: &str,
    (text, expected): (&str, &str),
    args: &EventArgs,
    zone: Tz,
    says_already: bool,
) -> Result<CallToolResult, ErrorData> {
    if let Some(category) = &args.category {
        let config = match crate::v2::read_calendar_config(state).await {
            Ok(config) => config,
            Err(e) => {
                return Ok(tool_error(format!(
                    "Could not read `.mory/calendars.yaml` to check the category: {e:#}",
                )));
            }
        };
        if let Err(message) = check_category(category, &config.category_ids()) {
            return Ok(tool_error(message));
        }
    }
    if says_already {
        return Ok(tool_error(format!("{path:?} already says all of that, so nothing was committed.")));
    }
    match edited_event(text, args, zone) {
        Ok(edited) if edited == text => {
            Ok(tool_error(format!("{path:?} already says all of that, so nothing was committed.")))
        },
        Ok(edited) => write_note(state, path, &edited, &args.message, expected).await,
        Err(reason) => Ok(tool_error(reason)),
    }
}

/// The note `text` becomes under `args`, or why it cannot. All of an event edit but the checks
/// that need the repository. `text` itself, for a note that already says all of it.
fn edited_event(text: &str, args: &EventArgs, zone: Tz) -> Result<String, String> {
    let mut changes = event_changes(args)?;
    let events = frontmatter::value(text).and_then(|root| root.get("events").cloned());
    let usual = usual_order(events.as_ref(), &args.name, zone);
    changes.extend(instance_changes(args, event_in(text, &args.name).as_ref(), usual, zone)?);
    if changes.is_empty() {
        return Err(
            "Nothing to change. Pass a field to set, an occurrence to add or remove, or a key to \
             `clear`."
                .to_owned(),
        );
    }
    // Checked even where it changes nothing: a rule given as wrong as the one the note has is
    // still refused, which says more than that the note already says it.
    let edited = frontmatter::apply(text, &changes).map_err(|e| e.to_string())?;
    check_shape(text, &edited, &args.name)?;
    check_rule(text, &edited, &args.name, args.repeat.is_some(), zone)?;
    Ok(edited)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveEventArgs {
    /// The note's exact repository path.
    pub path: String,
    /// The event's name, as it is keyed in the note's `events:` map.
    pub name: String,
    /// The commit message.
    pub message: String,
    /// The `version` read_note gave for the note, or list_events for a change made of what it
    /// listed. The event is checked whole: one that changed since, in the web app or by another
    /// tool, is left as it is rather than losing that change, and a change since to the rest of
    /// the note is kept.
    #[schemars(required)]
    pub version: Option<String>,
}

pub async fn remove_event(
    state: &AppState,
    args: RemoveEventArgs,
) -> Result<CallToolResult, ErrorData> {
    let path = match safe_path(&args.path) {
        Ok(path) => path,
        Err(message) => return Ok(tool_error(message)),
    };
    let Some((text, expected)) = note_to_edit(state, &path).await? else {
        return Ok(tool_error(format!("No note at {path:?}.")));
    };
    // Before looking for the event, which a block these tools do not read would hide, as would a
    // key they do not take.
    if let Err(error) = frontmatter::check_fences(&text) {
        return Ok(tool_error(error.to_string()));
    }
    if let Err(message) = check_reachable(&text, &args.name) {
        return Ok(tool_error(message));
    }
    // An event already gone is what a removal made again finds.
    let gone = !has_event(&text, &args.name);
    let made_of = |version: &str| state.content_at_version(version);
    if let Err(message) = check_version(&path, &args.name, args.version.as_deref(), (&expected, &text), gone, &made_of) {
        return Ok(tool_error(message));
    }
    if gone {
        return Ok(tool_error(not_declared(&path, &args.name, text_at(args.version.as_deref(), &made_of).as_deref())));
    }

    let edited = match frontmatter::apply(&text, &[Change::remove(&["events", &args.name])]) {
        Ok(edited) => edited,
        Err(e) => return Ok(tool_error(e.to_string())),
    };
    write_note(state, &path, &edited, &args.message, &expected).await
}

/// What remove_event answers for an event the note at `path` does not declare. One the version
/// named had (`read`) was taken away since, as by this removal made before, whose answer was lost,
/// so nothing is left to do. Any other name is none the note has had there, as one mistyped, and
/// list_events says which it has, as update_event says for a name it does not find.
fn not_declared(path: &str, name: &str, read: Option<&str>) -> String {
    if read.is_some_and(|read| has_event(read, name)) {
        format!(
            "{path:?} no longer declares an event named {name:?}: the version named had it, and \
             it was removed since, by this removal made before or by another change, so nothing \
             was committed.",
        )
    }
    else {
        format!(
            "{path:?} declares no event named {name:?}, so nothing was committed. Use list_events \
             or read_note to see the events it has.",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repeat(freq: &str, byday: &[&str]) -> Repeat {
        Repeat {
            freq: freq.to_owned(),
            interval: None,
            byday: (!byday.is_empty())
                .then(|| byday.iter().map(|d| (*d).to_owned()).collect()),
            bymonthday: None,
            bymonth: None,
            wkst: None,
            tz: None,
            until: None,
            count: None,
        }
    }

    /// iCal's two-letter weekdays are the thing a model reaches for, and they are wrong here.
    #[test]
    fn a_two_letter_weekday_is_refused_with_the_three_letter_spelling() {
        let error = repeat("weekly", &["WE"]).to_value().expect_err("WE is iCal's");
        assert!(error.contains("three letters"), "{error}");
        assert!(error.contains("wed"), "{error}");

        assert!(repeat("weekly", &["wed"]).to_value().is_ok());
        assert!(repeat("weekly", &["WED"]).to_value().is_ok(), "case is forgiven");
    }

    /// Three bytes from the end of `月1` is inside `月`, where a plain split panics.
    #[test]
    fn a_weekday_in_another_script_is_refused_rather_than_split() {
        for day in ["月1", "水曜日", "1水"] {
            let error = repeat("monthly", &[day]).to_value().expect_err("not a weekday");
            assert!(error.contains("three letters"), "{day}: {error}");
        }
    }

    /// What separates "the third Wednesday of each month" from "every three weeks on Wednesday".
    #[test]
    fn an_ordinal_weekday_needs_a_period_to_pick_within() {
        assert!(repeat("monthly", &["3wed"]).to_value().is_ok());
        assert!(repeat("yearly", &["-1fri"]).to_value().is_ok());

        let error = repeat("weekly", &["3wed"]).to_value().expect_err("weekly has no period");
        assert!(error.contains("monthly"), "{error}");
        assert!(error.contains("interval: 3"), "{error}");
    }

    /// An offset here is silently wrong: it works until the series crosses a DST boundary.
    #[test]
    fn a_timezone_must_be_a_zone_name_and_never_an_offset() {
        assert!(check_timezone("Asia/Tokyo").is_ok());
        assert!(check_timezone("Europe/London").is_ok());
        assert!(check_timezone("UTC").is_ok());

        for offset in ["+09:00", "-08:00", "Z", "+0900"] {
            let error = check_timezone(offset).expect_err("{offset} is an offset");
            assert!(error.contains("IANA"), "{offset}: {error}");
        }
        assert!(check_timezone("Middle/Earth").is_err());
    }

    #[test]
    fn a_rule_has_until_or_count_but_never_both() {
        let mut rule = repeat("daily", &[]);
        rule.until = Some("2026-12-31".to_owned());
        assert!(rule.to_value().is_ok());
        rule.count = Some(10);
        assert!(rule.to_value().is_err());
        rule.until = None;
        assert!(rule.to_value().is_ok());
    }

    #[test]
    fn the_out_of_range_parts_of_a_rule_are_refused() {
        let mut rule = repeat("monthly", &[]);
        rule.bymonthday = Some(vec![0]);
        assert!(rule.to_value().is_err());
        rule.bymonthday = Some(vec![32]);
        assert!(rule.to_value().is_err());
        rule.bymonthday = Some(vec![-1, 15]);
        assert!(rule.to_value().is_ok());

        let mut rule = repeat("yearly", &[]);
        rule.bymonth = Some(vec![13]);
        assert!(rule.to_value().is_err());
        rule.bymonth = Some(vec![1, 12]);
        assert!(rule.to_value().is_ok());

        assert!(repeat("fortnightly", &[]).to_value().is_err());
    }

    /// The rule's keys come out in the order the schema lists them, which is the order they are
    /// written by hand.
    #[test]
    fn a_rule_is_written_in_the_order_it_is_read() {
        let mut rule = repeat("weekly", &["mon", "wed"]);
        rule.interval = Some(2);
        rule.tz = Some("Asia/Tokyo".to_owned());
        let Value::Mapping(mapping) = rule.to_value().expect("valid") else {
            panic!("a rule is a mapping");
        };
        let keys = mapping
            .keys()
            .filter_map(|key| key.as_str())
            .collect::<Vec<_>>();
        assert_eq!(keys, ["freq", "interval", "byday", "tz"]);
    }

    #[test]
    fn a_category_must_be_configured_and_names_the_ones_that_are() {
        let configured = ["meeting", "meeting/1on1", "trip"].map(String::from);
        assert!(check_category("meeting", &configured).is_ok());
        assert!(check_category("meeting/1on1", &configured).is_ok());

        let error = check_category("meetnig", &configured).expect_err("a typo");
        assert!(error.contains("meeting, meeting/1on1, trip"), "{error}");
        // Its parent being configured is not enough, as in the web app.
        assert!(check_category("meeting/1no1", &configured).is_err());

        let error = check_category("meeting", &[]).expect_err("none configured");
        assert!(error.contains(".mory/calendars.yaml"), "{error}");
    }

    fn alarms_args(alarms: serde_json::Value) -> EventArgs {
        serde_json::from_value(serde_json::json!({
            "path": "a.md",
            "name": "Standup",
            "message": "m",
            "alarms": alarms,
        }))
        .expect("valid arguments")
    }

    #[test]
    fn alarms_are_written_as_given_and_an_empty_list_silences() {
        let note = "---\nevents:\n    Standup:\n        start: 2026-09-23 09:00:00+09:00\n---\n";
        let edited = frontmatter::apply(
            note,
            &event_changes(&alarms_args(serde_json::json!(["-10m", "-1d 18:00", "09:00", "+1 hour"])))
                .expect("valid changes"),
        )
        .expect("an edit");
        let parsed = frontmatter::value(&edited).expect("valid YAML");
        let written: Vec<&str> = parsed["events"]["Standup"]["alarms"]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|alarm| alarm.as_str().unwrap())
            .collect();
        assert_eq!(written, ["-10m", "-1d 18:00", "09:00", "+1 hour"]);

        let silenced = frontmatter::apply(
            note,
            &event_changes(&alarms_args(serde_json::json!([]))).expect("valid changes"),
        )
        .expect("an edit");
        assert!(silenced.contains("alarms: []"), "{silenced}");
    }

    /// An entry the scheduler and the web app would both drop rings nothing, so it is refused
    /// with the grammar rather than written.
    #[test]
    fn an_alarm_that_is_not_one_is_refused_with_the_grammar() {
        for bad in ["10m", "soon", "-10 mins", "-1d 25:00", "-2y"] {
            let error = event_changes(&alarms_args(serde_json::json!(["-5m", bad]))).expect_err(bad);
            assert!(error.contains(&format!("{bad:?}")), "{bad}: {error}");
            assert!(error.contains("`-10m`"), "{error}");
        }
        let error = event_changes(&alarms_args(serde_json::json!(["10m"]))).expect_err("unsigned");
        assert!(error.contains("needs a sign"), "{error}");
    }

    #[test]
    fn alarms_can_be_cleared_like_any_other_key() {
        let args: EventArgs = serde_json::from_value(serde_json::json!({
            "path": "a.md", "name": "Standup", "message": "m", "clear": ["alarms"],
        }))
        .expect("valid arguments");
        let edited = frontmatter::apply(
            "---\nevents:\n    Standup:\n        start: 2026-09-23\n        alarms: [-10m]\n---\n",
            &event_changes(&args).expect("valid changes"),
        )
        .expect("an edit");
        assert!(!edited.contains("alarms"), "{edited}");
    }

    #[test]
    fn a_category_is_written_and_cleared_like_any_other_key() {
        let args: EventArgs = serde_json::from_value(serde_json::json!({
            "path": "a.md",
            "name": "Weekly sync",
            "message": "m",
            "category": "meeting",
        }))
        .expect("valid arguments");
        let edited = frontmatter::apply(
            "---\nevents:\n    Weekly sync:\n        start: 2026-09-23\n---\n",
            &event_changes(&args).expect("valid changes"),
        )
        .expect("an edit");
        assert!(edited.contains("category: meeting"), "{edited}");

        let args: EventArgs = serde_json::from_value(serde_json::json!({
            "path": "a.md",
            "name": "Weekly sync",
            "message": "m",
            "clear": ["category"],
        }))
        .expect("valid arguments");
        assert!(event_changes(&args).is_ok());
    }

    fn event(fields: serde_json::Value) -> EventArgs {
        let mut args = serde_json::json!({ "path": "a.md", "name": "Standup", "message": "m" });
        args.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        serde_json::from_value(args).expect("valid arguments")
    }

    /// A datetime with no offset would be drawn at an hour that moves with whoever reads it, so
    /// it is refused with both spellings that are right.
    /// list_events names an event keyed by a number or a boolean by the key's text, and an item
    /// of `events` written as a list by its place in it, as the calendar draws them. The tools
    /// find an event only by a key that is text, so they refuse those saying what is in the way
    /// and how to fix it, rather than that the note declares no such event, and an add saying so
    /// rather than that the note's shape is one the editor cannot change.
    #[test]
    fn an_event_the_tools_cannot_reach_is_refused_saying_why() {
        let keyed = "---\nevents:\n    2024:\n        start: 2026-12-20\n    true:\n        start: 2026-12-21\n    Retro:\n        start: 2026-12-22\n---\n";
        let listed = "---\nevents:\n    - start: 2026-12-23\n    - start: 2026-12-24\n---\n";
        // As list_events names them: from the listing, which names a key as JSON spells it.
        let names = |text: &str| {
            let metadata = crate::listable(frontmatter::value(text).unwrap(), None, &mut Vec::new());
            let entry = crate::models::ListEntry { metadata: Some(metadata), ..crate::models::ListEntry::note("a.md", "{}") };
            note_events::declared_events(&entry).into_iter().map(|(name, _)| name).collect::<Vec<_>>()
        };
        assert_eq!(names(keyed), ["2024", "true", "Retro"]);
        assert_eq!(names(listed), ["0", "1"]);
        // A number YAML and JSON spell otherwise is named as the listing spells it.
        let floated = "---\nevents:\n    1e16:\n        start: 2026-12-20\n---\n";
        assert_eq!(names(floated), ["1e+16"]);

        for (text, name, kind) in [(keyed, "2024", "the number 2024"), (keyed, "true", "the boolean true"), (floated, "1e+16", "the number 1e+16")] {
            assert!(!has_event(text, name), "the tools take a text key alone");
            let refused = check_reachable(text, name).expect_err("an event the tools cannot reach");
            assert!(refused.contains(kind), "{refused}");
            assert!(refused.contains(&format!("Quote its key, as `\"{name}\":`")), "{refused}");
            assert!(refused.contains("with read_note and update_note, or by hand"), "{refused}");
        }
        for name in ["0", "1", "Standup"] {
            let refused = check_reachable(listed, name).expect_err("no event of a list is reachable");
            assert!(refused.contains("Write `events` as a mapping"), "{refused}");
        }
        // An event keyed by text, beside them, is one the tools change, and so is a name to add.
        assert_eq!(check_reachable(keyed, "Retro"), Ok(()));
        assert_eq!(check_reachable(keyed, "Standup"), Ok(()));
        assert!(frontmatter::apply(keyed, &[Change::set(&["events", "Retro", "location"], "Room 4")]).is_ok());
        // Quoted, the key is one the tools find.
        let quoted = keyed.replace("    2024:", "    \"2024\":");
        assert_eq!(names(&quoted), ["2024", "true", "Retro"]);
        assert_eq!(check_reachable(&quoted, "2024"), Ok(()));
        assert!(has_event(&quoted, "2024"));
        assert_eq!(check_reachable("# No frontmatter\n", "Standup"), Ok(()));
    }

    /// The listing keeps only the later of two keys it names alike, as JSON holds one, and the
    /// calendar and list_events read it, so an event keyed both by text and by a number or a
    /// boolean is refused, rather than edited where its text key stands, which nothing draws when
    /// that key comes first.
    #[test]
    fn an_event_keyed_twice_is_refused() {
        let twice = "---\nevents:\n    \"2024\":\n        start: 2026-12-20\n    2024:\n        start: 2026-12-21\n---\n";
        let mut left_out = Vec::new();
        let listed = crate::listable(frontmatter::value(twice).unwrap(), None, &mut left_out);
        assert_eq!(listed["events"]["2024"]["start"], "2026-12-21", "the later is listed");
        assert_eq!(left_out.len(), 1, "{left_out:?}");
        assert!(has_event(twice, "2024"), "the text key is the one the tools would edit");
        let refused = check_reachable(twice, "2024").expect_err("a name keyed twice");
        assert!(refused.contains("keys two events \"2024\", one by text and one by the number 2024"), "{refused}");
        assert!(refused.contains("Rename one to keep both"), "{refused}");
    }

    /// A removal made again finds the event gone, and is told it was removed since the version it
    /// names, rather than as a name mistyped is; a name the note has not had is pointed to the
    /// names it has.
    #[test]
    fn a_removal_tells_an_event_removed_since_from_a_name_never_there() {
        let read = "---\nevents:\n    Standup:\n        start: 2026-12-21\n    Retro:\n        start: 2026-12-22\n---\n";
        let now = "---\nevents:\n    Retro:\n        start: 2026-12-22\n---\n";
        let again = not_declared("a.md", "Standup", Some(read));
        assert!(again.contains("no longer declares an event named \"Standup\""), "{again}");
        assert!(again.contains("removed since"), "{again}");
        assert!(!again.contains("list_events"), "{again}");
        for read in [Some(read), Some(now), None] {
            let mistyped = not_declared("a.md", "Stand-up", read);
            assert!(mistyped.contains("declares no event named \"Stand-up\""), "{mistyped}");
            assert!(mistyped.contains("Use list_events"), "{mistyped}");
        }
        // Named by the version it left, a removal made again is told the note has no such event.
        assert!(not_declared("a.md", "Standup", Some(now)).contains("Use list_events"));
    }

    #[test]
    fn a_moment_is_a_bare_date_or_a_datetime_carrying_its_offset() {
        for start in ["2026-03-12", "2026-03-12 19:00:00+09:00", "2026-03-12 19:00+09:00", "2026-03-12T10:00:00Z"] {
            assert!(event_changes(&event(serde_json::json!({ "start": start }))).is_ok(), "{start}");
        }
        // A fraction of a second is read by urgency, but the calendar draws no such start.
        for start in ["2026-03-12 19:00", "2026-03-12 19:00:00", "2026-02-30", "tomorrow", "19:00", "2026-03-12T10:00:00.000Z"] {
            let error = event_changes(&event(serde_json::json!({ "start": start })))
                .expect_err("not a moment as the notes spell one");
            assert!(error.contains("+09:00"), "{start}: {error}");
        }

        let rule = |until: &str| serde_json::json!({ "repeat": { "freq": "weekly", "until": until } });
        assert!(event_changes(&event(rule("2026-12-31"))).is_ok());
        assert!(event_changes(&event(rule("2026-12-31 23:59"))).is_err());

        let exclusions = |at: &str| serde_json::json!({ "exclusions": ["2026-03-19 19:00:00+09:00", at] });
        assert!(event_changes(&event(exclusions("2026-03-26"))).is_ok());
        assert!(event_changes(&event(exclusions("2026-03-26 19:00"))).is_err());
    }

    /// `end` takes the three spellings `normalizeEndTime` reads, as well as a moment.
    #[test]
    fn an_end_is_a_moment_a_time_of_day_or_a_duration() {
        for end in [
            "2026-03-12 20:30:00+09:00", "2026-03-14", "20:30", "9:05", "20:30:15",
            "+90m", "+1.5h", "+2 days", "+1 Week", "+1M",
        ] {
            assert!(event_changes(&event(serde_json::json!({ "end": end }))).is_ok(), "{end}");
        }
        for end in ["2026-03-12 20:30", "24:00", "90m", "+1 fortnight", "later"] {
            let error = event_changes(&event(serde_json::json!({ "end": end })))
                .expect_err("not an end");
            assert!(error.contains("duration"), "{end}: {error}");
        }
    }

    /// The web app drops each of these with its occurrence, refuses the rule, or draws the end
    /// as "Invalid Date", which the calendar throws on, so none is written.
    #[test]
    fn a_value_the_calendar_cannot_read_is_refused() {
        for end in ["+.h", "+..m", "+.d", "+99999999999999999999y", "+1001y", "+90m ", " 18:30", "+١h"] {
            assert!(check_end(end).is_err(), "{end:?}");
        }
        for end in ["+1.h", "+.5h", "+1000y", "+500 years", "+90 Minutes"] {
            assert!(check_end(end).is_ok(), "{end:?}");
        }
        for start in [" 2026-09-24", "2026-09-24 "] {
            assert!(event_changes(&event(serde_json::json!({ "start": start }))).is_err(), "{start:?}");
        }
        for day in ["+1wed", "0wed", "-0fri", "-wed"] {
            assert!(repeat("monthly", &[day]).to_value().is_err(), "{day}");
        }
        assert!(repeat("monthly", &["01wed"]).to_value().is_ok(), "as toWeekday reads it");
        let mut rule = repeat("daily", &[]);
        rule.interval = Some(65_536);
        assert!(rule.to_value().is_err());
        rule.interval = Some(65_535);
        assert!(rule.to_value().is_ok());
    }

    fn edit_and_check(note: &str, fields: serde_json::Value) -> Result<String, String> {
        edited_event(note, &event(fields), chrono_tz::Asia::Tokyo)
    }

    /// Clearing what an event occurs at leaves nothing to draw, and clearing a rule strands what
    /// adjusts it. Both are what the schema forbids, so neither is written.
    #[test]
    fn an_edit_that_breaks_the_event_shape_is_refused() {
        let lone = "---\nevents:\n    Standup:\n        start: 2026-09-23\n---\n";
        let error = edit_and_check(lone, serde_json::json!({ "clear": ["start"] }))
            .expect_err("nothing left to draw");
        assert!(error.contains("remove_event"), "{error}");

        let listed = "---\nevents:\n    Standup:\n        start: 2026-09-23\n        times:\n            - start: 2026-09-30\n---\n";
        assert!(edit_and_check(listed, serde_json::json!({ "clear": ["start"] })).is_ok());

        let ruled = "---\nevents:\n    Standup:\n        start: 2026-09-23\n        repeat:\n            freq: weekly\n        exclusions:\n            - 2026-09-30\n---\n";
        let error = edit_and_check(ruled, serde_json::json!({ "clear": ["repeat"] }))
            .expect_err("exclusions without a rule");
        assert!(error.contains("`exclusions`"), "{error}");
        let error = edit_and_check(ruled, serde_json::json!({ "clear": ["start"] }))
            .expect_err("a rule without a start");
        assert!(error.contains("`repeat`"), "{error}");
        assert!(edit_and_check(ruled, serde_json::json!({ "clear": ["repeat", "exclusions"] })).is_ok());
    }

    /// An argument the tools do not know would be dropped, and the rest committed as if it had
    /// been written.
    #[test]
    fn an_argument_the_tools_do_not_know_is_refused() {
        let base = serde_json::json!({ "path": "a.md", "name": "Standup", "message": "m" });
        for (key, value) in [
            ("instances", serde_json::json!([{ "start": "2026-09-30" }])),
            ("tz", serde_json::json!("Asia/Tokyo")),
            ("add_instances", serde_json::json!([{ "start": "2026-09-30", "category": "meeting" }])),
            ("repeat", serde_json::json!({ "freq": "weekly", "byweekday": ["wed"] })),
        ] {
            let mut args = base.clone();
            args.as_object_mut().unwrap().insert(key.into(), value);
            let error = serde_json::from_value::<EventArgs>(args).expect_err(key).to_string();
            assert!(error.contains("unknown field"), "{key}: {error}");
        }
        let mut args = base;
        args.as_object_mut().unwrap().insert("recursive".into(), true.into());
        assert!(serde_json::from_value::<RemoveEventArgs>(args).is_err());
    }

    /// Shaped as real notes keep a series: newest first, under the older `times`, its starts
    /// written without an offset.
    const LISTED: &str = "---\nevents:\n    Standup:\n        times:\n            - start: 2025-09-09 10:00\n              end: 11:30\n            - { start: 2024-09-30 13:00, end: +1h }\n---\n";

    fn starts(note: &str) -> Vec<String> {
        let event = event_in(note, "Standup").expect("the event");
        ["instances", "times"]
            .into_iter()
            .flat_map(|key| {
                let list = event.get(key).and_then(Value::as_sequence).cloned().unwrap_or_default();
                list.into_iter().map(move |item| format!("{key} {}", item["start"].as_str().unwrap()))
            })
            .collect()
    }

    /// An occurrence joins the list the event keeps, where its date puts it in whichever order
    /// the list is in.
    #[test]
    fn an_occurrence_joins_the_list_in_its_order() {
        let newer = edit_and_check(LISTED, serde_json::json!({
            "add_instances": [{ "start": "2026-01-15 10:00:00+09:00", "end": "+1h" }],
        }))
        .expect("an addition");
        assert_eq!(starts(&newer), ["times 2026-01-15 10:00:00+09:00", "times 2025-09-09 10:00", "times 2024-09-30 13:00"]);
        assert!(newer.contains("            - { start: 2024-09-30 13:00, end: +1h }\n"), "{newer}");

        let between = edit_and_check(LISTED, serde_json::json!({ "add_instances": [{ "start": "2025-01-10" }] }))
            .expect("an addition");
        assert_eq!(starts(&between), ["times 2025-09-09 10:00", "times 2025-01-10", "times 2024-09-30 13:00"]);

        let oldest_first = "---\nevents:\n    Standup:\n        instances:\n            - start: 2026-01-08\n            - start: 2026-01-15\n---\n";
        let both = edit_and_check(oldest_first, serde_json::json!({
            "add_instances": [{ "start": "2026-01-22" }, { "start": "2026-01-01" }],
        }))
        .expect("two additions");
        assert_eq!(
            starts(&both),
            ["instances 2026-01-01", "instances 2026-01-08", "instances 2026-01-15", "instances 2026-01-22"],
        );
    }

    /// An event without a list is given one under the current spelling, entry keys in the
    /// schema's order and every value checked as the event's own would be.
    #[test]
    fn an_occurrence_is_written_and_checked_like_the_event() {
        let lone = "---\nevents:\n    Standup:\n        start: 2026-09-23\n---\n";
        let after = edit_and_check(lone, serde_json::json!({
            "add_instances": [{ "start": "2026-09-30 09:00:00+09:00", "location": "Room 4", "end": "+30m", "alarms": ["-10m"] }],
        }))
        .expect("a first occurrence");
        assert!(
            after.ends_with("        instances:\n            - start: 2026-09-30 09:00:00+09:00\n              end: +30m\n              location: Room 4\n              alarms:\n                  - -10m\n---\n"),
            "{after}",
        );

        for (bad, says) in [
            (serde_json::json!({ "start": "2026-09-30 09:00" }), "+09:00"),
            (serde_json::json!({ "start": "2026-09-30", "end": "later" }), "duration"),
            (serde_json::json!({ "start": "2026-09-30", "alarms": ["10m"] }), "needs a sign"),
        ] {
            let error = edit_and_check(lone, serde_json::json!({ "add_instances": [bad] })).expect_err("refused");
            assert!(error.contains(says), "{error}");
        }
    }

    /// The note's own spelling and the moment with its offset name the same occurrence, and
    /// taking one out while adding another is a move, in one commit.
    #[test]
    fn an_occurrence_is_removed_by_its_moment() {
        for spelling in ["2024-09-30 13:00", "2024-09-30 13:00:00+09:00", "2024-09-30T04:00:00Z"] {
            let after = edit_and_check(LISTED, serde_json::json!({ "remove_instances": [spelling] }))
                .expect("a removal");
            assert_eq!(after, LISTED.replace("            - { start: 2024-09-30 13:00, end: +1h }\n", ""), "{spelling}");
        }

        let moved = edit_and_check(LISTED, serde_json::json!({
            "remove_instances": ["2025-09-09 10:00"],
            "add_instances": [{ "start": "2025-09-10 10:00:00+09:00", "end": "11:30" }],
        }))
        .expect("a move");
        assert_eq!(starts(&moved), ["times 2025-09-10 10:00:00+09:00", "times 2024-09-30 13:00"]);
    }

    #[test]
    fn a_list_edit_that_cannot_be_made_says_why() {
        let error = edit_and_check(LISTED, serde_json::json!({ "remove_instances": ["2025-09-10 10:00"] }))
            .expect_err("not listed");
        assert!(error.contains("2025-09-09 10:00, 2024-09-30 13:00"), "{error}");

        let error = edit_and_check(LISTED, serde_json::json!({ "add_instances": [{ "start": "2025-09-09 10:00:00+09:00" }] }))
            .expect_err("listed already");
        assert!(error.contains("remove_instances"), "{error}");

        let error = edit_and_check(LISTED, serde_json::json!({
            "clear": ["times"], "add_instances": [{ "start": "2026-01-15" }],
        }))
        .expect_err("both at once");
        assert!(error.contains("not both"), "{error}");

        // Taking every occurrence from an event that has nothing else leaves it nothing to draw.
        let error = edit_and_check(LISTED, serde_json::json!({
            "remove_instances": ["2025-09-09 10:00", "2024-09-30 13:00"],
        }))
        .expect_err("nothing left");
        assert!(error.contains("remove_event"), "{error}");
    }

    /// The calendar draws `instances` when an event has both lists, so that is the list edited,
    /// and the one that has to keep an occurrence.
    #[test]
    fn the_list_edited_is_the_one_the_calendar_draws() {
        let both = "---\nevents:\n    Standup:\n        instances:\n            - start: 2026-01-08\n        times:\n            - start: 2025-01-08\n---\n";
        let error = edit_and_check(both, serde_json::json!({ "remove_instances": ["2026-01-08"] }))
            .expect_err("times is not drawn");
        assert!(error.contains("remove_event"), "{error}");
        let error = edit_and_check(both, serde_json::json!({ "remove_instances": ["2025-01-08"] }))
            .expect_err("not in the drawn list");
        assert!(error.contains("Those it lists start at: 2026-01-08."), "{error}");
        let added = edit_and_check(both, serde_json::json!({ "add_instances": [{ "start": "2025-01-08" }] }))
            .expect("not a duplicate of what is not drawn");
        assert_eq!(starts(&added), ["instances 2026-01-08", "instances 2025-01-08", "times 2025-01-08"]);

        // An empty `instances` hides `times`, so it is the one added to.
        let hidden = both.replace("        instances:\n            - start: 2026-01-08\n", "        instances: []\n");
        let added = edit_and_check(&hidden, serde_json::json!({ "add_instances": [{ "start": "2026-01-15" }] }))
            .expect("an addition");
        assert_eq!(starts(&added), ["instances 2026-01-15", "times 2025-01-08"]);
        // Clearing the list the calendar does not draw is no conflict.
        assert!(edit_and_check(both, serde_json::json!({ "clear": ["times"], "add_instances": [{ "start": "2026-01-15" }] })).is_ok());
    }

    /// A whole day and midnight on it are the same instant, and two occurrences on the calendar.
    #[test]
    fn a_whole_day_is_not_midnight() {
        let mixed = "---\nevents:\n    Standup:\n        instances:\n            - start: 2024-05-01\n            - start: 2024-05-01 00:00:00+09:00\n              location: Room 4\n            - start: 2024-05-08\n---\n";
        let removed = edit_and_check(mixed, serde_json::json!({ "remove_instances": ["2024-05-01"] })).expect("a removal");
        assert_eq!(starts(&removed), ["instances 2024-05-01 00:00:00+09:00", "instances 2024-05-08"]);
        let removed = edit_and_check(mixed, serde_json::json!({ "remove_instances": ["2024-04-30T15:00:00Z"] })).expect("a removal");
        assert_eq!(starts(&removed), ["instances 2024-05-01", "instances 2024-05-08"]);
        let lone = "---\nevents:\n    Standup:\n        instances:\n            - start: 2024-05-01\n---\n";
        let added = edit_and_check(lone, serde_json::json!({ "add_instances": [{ "start": "2024-05-01 00:00:00+09:00" }] }))
            .expect("not a duplicate");
        assert_eq!(starts(&added), ["instances 2024-05-01", "instances 2024-05-01 00:00:00+09:00"]);
    }

    /// A list of one shows no order, so it takes the note's, or the notes'.
    #[test]
    fn a_list_too_short_to_show_an_order_takes_the_notes() {
        let one = "    Retro:\n        times:\n            - start: 2026-01-08\n";
        let add = serde_json::json!({ "add_instances": [{ "start": "2026-01-15" }, { "start": "2026-01-01" }] });
        let alone = format!("---\nevents:\n{one}---\n");
        let newest_first = edited_event(&alone, &EventArgs { name: "Retro".into(), ..event(add.clone()) }, chrono_tz::Asia::Tokyo)
            .expect("additions");
        assert!(newest_first.contains("- start: 2026-01-15\n            - start: 2026-01-08\n            - start: 2026-01-01\n"), "{newest_first}");

        let beside = format!("---\nevents:\n    Standup:\n        times:\n            - start: 2025-01-01\n            - start: 2025-01-08\n{one}---\n");
        let oldest_first = edited_event(&beside, &EventArgs { name: "Retro".into(), ..event(add) }, chrono_tz::Asia::Tokyo)
            .expect("additions");
        assert!(oldest_first.contains("- start: 2026-01-01\n            - start: 2026-01-08\n            - start: 2026-01-15\n"), "{oldest_first}");
    }

    #[test]
    fn an_occurrence_to_remove_is_named_by_its_whole_date() {
        let listed = "---\nevents:\n    Standup:\n        instances:\n            - start: 2024-05-01\n            - start: 2024-05-08\n---\n";
        for vague in ["2024-05", "20240501", "2024-5-1", "2024/05/01", " 2024-05-01", "2024-05-01x"] {
            let error = edit_and_check(listed, serde_json::json!({ "remove_instances": [vague] })).expect_err(vague);
            assert!(error.contains("is not a moment"), "{vague}: {error}");
        }
        assert!(edit_and_check(listed, serde_json::json!({ "remove_instances": ["2024-05-01"] })).is_ok());
    }

    /// The calendar draws an event's own `start` beside the occurrences it lists.
    #[test]
    fn an_occurrence_at_the_events_own_start_is_refused() {
        let lone = "---\nevents:\n    Standup:\n        start: 2026-09-23 09:00\n---\n";
        let error = edit_and_check(lone, serde_json::json!({ "add_instances": [{ "start": "2026-09-23 09:00:00+09:00" }] }))
            .expect_err("drawn twice");
        assert!(error.contains("drawn twice"), "{error}");
        // Moving the event's own occurrence into its list is no duplicate.
        let moved = edit_and_check(lone, serde_json::json!({
            "start": "2026-09-16 09:00:00+09:00", "add_instances": [{ "start": "2026-09-23 09:00:00+09:00" }],
        }))
        .expect("a move");
        assert_eq!(starts(&moved), ["instances 2026-09-23 09:00:00+09:00"]);
        assert!(edit_and_check(lone, serde_json::json!({ "add_instances": [{ "start": "2026-09-23" }] })).is_ok());
    }

    /// Each part of these is a rule's on its own; together, or against the start, they are no
    /// rule `note_events` expands, and the calendar draws none of them either.
    #[test]
    fn a_rule_the_calendar_expands_nothing_of_is_refused() {
        let note = "---\nevents:\n    Standup:\n        start: 2026-09-23\n---\n";
        let edit = |repeat: serde_json::Value| edit_and_check(note, serde_json::json!({ "repeat": repeat }));
        for repeat in [
            serde_json::json!({ "freq": "monthly", "byday": ["-6fri"] }),
            serde_json::json!({ "freq": "monthly", "byday": ["9mon"] }),
            serde_json::json!({ "freq": "monthly", "byday": ["-5fri"] }),
            serde_json::json!({ "freq": "yearly", "byday": ["54mon"] }),
            serde_json::json!({ "freq": "weekly", "bymonthday": [1] }),
            serde_json::json!({ "freq": "yearly", "bymonth": [2], "bymonthday": [30] }),
            serde_json::json!({ "freq": "daily", "count": 4_294_967_296_i64 }),
            serde_json::json!({ "freq": "daily", "until": "2026-09-01" }),
        ] {
            let error = edit(repeat.clone()).expect_err(&repeat.to_string());
            assert!(error.contains("calendar can expand"), "{repeat}: {error}");
        }
        for repeat in [
            serde_json::json!({ "freq": "monthly", "byday": ["-1fri", "4mon"] }),
            serde_json::json!({ "freq": "yearly", "byday": ["53mon"] }),
            serde_json::json!({ "freq": "monthly", "bymonthday": [1] }),
            serde_json::json!({ "freq": "yearly", "bymonth": [2], "bymonthday": [29] }),
            serde_json::json!({ "freq": "daily", "count": 4_294_967_295_i64 }),
        ] {
            assert!(edit(repeat.clone()).is_ok(), "{repeat}");
        }

        // A rule the note already had is the author's to fix; an edit beside it goes through, but
        // one that gives a rule writes it, and a rule as wrong as the one there is still refused.
        let broken = "---\nevents:\n    Standup:\n        start: 2026-09-23\n        repeat:\n            freq: weekly\n            bymonthday: [1]\n---\n";
        assert!(edit_and_check(broken, serde_json::json!({ "color": "red" })).is_ok());
        let again = edit_and_check(broken, serde_json::json!({ "repeat": { "freq": "weekly", "bymonthday": [1] } }));
        assert!(again.is_err(), "{again:?}");
        let never = "---\nevents:\n    Standup:\n        start: 2026-09-23\n        repeat:\n            freq: yearly\n            bymonth: [2]\n            bymonthday: [30]\n---\n";
        let again = edit_and_check(never, serde_json::json!({ "repeat": { "freq": "yearly", "bymonth": [2], "bymonthday": [31] } }));
        assert!(again.is_err_and(|error| error.contains("February has no 30th")));
        // Moving the start past the rule's end breaks one that was fine, and is said in the note's
        // terms rather than in the UTC the crate compares the two in.
        let ending = "---\nevents:\n    Standup:\n        start: 2026-09-23\n        repeat:\n            freq: daily\n            until: 2026-10-01\n---\n";
        let error = edit_and_check(ending, serde_json::json!({ "start": "2026-10-02" })).unwrap_err();
        assert!(error.contains("`until` is before its `start`") && !error.contains("UTC") && !error.contains("+00:00"), "{error}");
    }

    /// A note already out of shape is not the edit's doing, and refusing every later edit to it
    /// would leave only update_note.
    #[test]
    fn a_fault_the_note_already_had_does_not_block_an_edit() {
        let stranded = "---\nevents:\n    Standup:\n        start: 2026-09-23\n        exclusions:\n            - 2026-09-30\n---\n";
        let edited = edit_and_check(stranded, serde_json::json!({ "location": "Room 4" }))
            .expect("the stray exclusions were there before");
        assert!(edited.contains("location: Room 4"), "{edited}");
    }

    /// The web app's editor names the version it read with every save, and so does every event
    /// tool: the event is checked whole against it, and a change since elsewhere in the note is
    /// kept, as the edit is made in place.
    #[test]
    fn an_event_is_changed_only_where_it_reads_as_in_the_version_named() {
        let blob = |text: &str| format!("\"{}\"", git2::Oid::hash_object(git2::ObjectType::Blob, text.as_bytes()).unwrap());
        let read = "---\nevents:\n    Standup:\n        start: 2026-09-23 09:30:00+09:00\n---\n\nNotes\n";
        let elsewhere = "---\nevents:\n    Standup:\n        start: 2026-09-23 09:30:00+09:00\n    Retro:\n        start: 2026-09-25\n---\n\nNotes, edited\n";
        let moved = "---\nevents:\n    Standup:\n        start: 2026-09-23 10:00:00+09:00\n---\n\nNotes\n";
        // Spelt another way, it is the same event.
        let respelt = "---\nevents:\n    Standup: {start: '2026-09-23 09:30:00+09:00'}\n---\n\nNotes\n";
        let made_of = |version: &str| [read, elsewhere, moved, respelt].into_iter()
            .find(|text| crate::models::same_version(&blob(text), version))
            .map(|text| text.as_bytes().to_vec());
        let check = |version: Option<&str>, now: &str, name: &str, says_already: bool| {
            check_version("a.md", name, version, (&blob(now), now), says_already, &made_of)
        };

        assert_eq!(check(Some(&blob(read)), read, "Standup", false), Ok(()));
        assert_eq!(check(Some(&blob(read)), elsewhere, "Standup", false), Ok(()));
        assert_eq!(check(Some(&blob(read)), respelt, "Standup", false), Ok(()));
        // As list_events and read_note spell it, bare, and as a browser behind a proxy does.
        assert_eq!(check(Some(blob(read).trim_matches('"')), elsewhere, "Standup", false), Ok(()));
        assert_eq!(check(Some(&format!("W/{}", blob(read))), elsewhere, "Standup", false), Ok(()));

        let stale = check(Some(&blob(read)), moved, "Standup", false).expect_err("the event moved since");
        assert!(stale.contains("changed since that version in the event \"Standup\""), "{stale}");
        // An event added since is one the call has not seen, and nor is one removed since.
        assert!(check(Some(&blob(read)), elsewhere, "Retro", false).is_err());
        assert!(check(Some(&blob(elsewhere)), read, "Retro", false).is_err());
        // Neither version has it, so nothing of it changed: an add of one.
        assert_eq!(check(Some(&blob(read)), elsewhere, "Review", false), Ok(()));
        assert!(check(Some("0123456789abcdef0123456789abcdef01234567"), read, "Standup", false).is_err());

        // A call made again after its answer was lost finds its own change, and writes nothing.
        assert_eq!(check(Some(&blob(read)), moved, "Standup", true), Ok(()));

        for missing in [None, Some(""), Some("\"\""), Some("  ")] {
            let refused = check(missing, read, "Standup", true).expect_err("no version named");
            assert!(refused.contains("name the `version` read_note or list_events gave"), "{missing:?}: {refused}");
        }
    }

    /// What a call made again after its answer was lost finds: the note saying all it asks, which
    /// is then written as it is.
    #[test]
    fn a_change_the_note_already_says_is_found_as_such() {
        let note = "---\nevents:\n    Standup:\n        start: 2026-09-23\n        location: Room 4\n---\n";
        let zone = chrono_tz::Asia::Tokyo;
        assert_eq!(edit_and_check(note, serde_json::json!({ "location": "Room 4" })).as_deref(), Ok(note));
        assert!(says_already(note, None, &event(serde_json::json!({ "location": "Room 4" })), Asks::Part, zone));
        assert!(says_already(note, None, &event(serde_json::json!({ "start": "2026-09-23" })), Asks::Part, zone));
        assert!(!says_already(note, None, &event(serde_json::json!({ "location": "Room 5" })), Asks::Part, zone));
        assert!(!says_already(note, None, &event(serde_json::json!({ "location": "Room 4", "end": "+1h" })), Asks::Part, zone));
        // An event the note does not have is made by the change, never already said.
        let other = EventArgs { name: "Retro".into(), ..event(serde_json::json!({ "start": "2026-09-23" })) };
        for asks in [Asks::Part, Asks::Whole] {
            assert!(!says_already(note, None, &other, asks, zone));
        }
    }

    /// An add says the whole event, so it is already said only where the event is what the add
    /// makes: an event of its name made since with more to it, which the call has not seen, is no
    /// add made again, and is refused as a change since rather than taken for one.
    #[test]
    fn an_add_is_already_said_only_by_the_event_it_makes() {
        let zone = chrono_tz::Asia::Tokyo;
        let add = event(serde_json::json!({ "start": "2026-12-21 09:30:00+09:00", "location": "Room 4" }));
        let made = "---\nevents:\n    Standup:\n        start: 2026-12-21 09:30:00+09:00\n        location: Room 4\n---\n";
        assert!(says_already(made, None, &add, Asks::Whole, zone));
        // Beside another event, and respelt.
        let beside = "---\nevents:\n    Retro:\n        start: 2026-12-22\n    Standup: {location: Room 4, start: '2026-12-21 09:30:00+09:00'}\n---\n";
        assert!(says_already(beside, None, &add, Asks::Whole, zone));

        // Made since in the web app as a weekly series: an update of those keys would change
        // nothing, but the add would have made a lone occurrence.
        let weekly = "---\nevents:\n    Standup:\n        start: 2026-12-21 09:30:00+09:00\n        location: Room 4\n        repeat:\n            freq: weekly\n---\n";
        assert!(says_already(weekly, None, &add, Asks::Part, zone));
        assert!(!says_already(weekly, None, &add, Asks::Whole, zone));
        let blob = |text: &str| format!("\"{}\"", git2::Oid::hash_object(git2::ObjectType::Blob, text.as_bytes()).unwrap());
        let read = "---\nevents:\n    Retro:\n        start: 2026-12-22\n---\n";
        let made_of = |version: &str| crate::models::same_version(&blob(read), version).then(|| read.as_bytes().to_vec());
        let refused = check_version("a.md", "Standup", Some(&blob(read)), (&blob(weekly), weekly), false, &made_of)
            .expect_err("the event was made since");
        assert!(refused.contains("changed since that version in the event \"Standup\""), "{refused}");

        // An add of listed occurrences makes them in the order it gives them a place in.
        let listed = event(serde_json::json!({ "add_instances": [{ "start": "2026-12-22" }, { "start": "2026-12-29" }] }));
        let made = "---\nevents:\n    Standup:\n        instances:\n            - start: 2026-12-29\n            - start: 2026-12-22\n---\n";
        assert!(says_already(made, None, &listed, Asks::Whole, zone));
        let more = "---\nevents:\n    Standup:\n        instances:\n            - start: 2027-01-05\n            - start: 2026-12-29\n            - start: 2026-12-22\n---\n";
        assert!(!says_already(more, None, &listed, Asks::Whole, zone));
    }

    /// A call made again after its answer was lost, with the version it was first made of, finds
    /// itself whatever it did, an occurrence added or taken away included, which made again of
    /// the note as it stands would be refused as already listed or as not listed: it is not told
    /// the event changed since, when what changed it was the call itself.
    #[test]
    fn a_list_edit_made_again_finds_itself() {
        let zone = chrono_tz::Asia::Tokyo;
        let retro = |fields: serde_json::Value| EventArgs { name: "Retro".into(), ..event(fields) };
        let read = "---\nevents:\n    Retro:\n        instances:\n            - start: 2026-12-29\n            - start: 2026-12-22\n---\n";
        let blob = |text: &str| format!("\"{}\"", git2::Oid::hash_object(git2::ObjectType::Blob, text.as_bytes()).unwrap());
        let made_of = |version: &str| crate::models::same_version(&blob(read), version).then(|| read.as_bytes().to_vec());

        let add = retro(serde_json::json!({ "add_instances": [{ "start": "2027-01-05" }] }));
        let remove = retro(serde_json::json!({ "remove_instances": ["2026-12-22"] }));
        let both = retro(serde_json::json!({ "remove_instances": ["2026-12-22"], "add_instances": [{ "start": "2027-01-05" }], "location": "Room 4" }));
        for args in [&add, &remove, &both] {
            let made = edited_event(read, args, zone).expect("a change");
            // Made again of the note as it stands, it is refused as already listed or not listed.
            assert!(edited_event(&made, args, zone).is_err());
            assert!(!says_already(&made, None, args, Asks::Part, zone));
            let already = says_already(&made, text_at(Some(&blob(read)), &made_of).as_deref(), args, Asks::Part, zone);
            assert!(already, "{made}");
            assert_eq!(check_version("a.md", "Retro", Some(&blob(read)), (&blob(&made), &made), already, &made_of), Ok(()));

            // The event changed since beyond what the call did: no call made again.
            let since = made.replace("        instances:", "        alarms: [-10m]\n        instances:");
            assert!(!says_already(&since, Some(read), args, Asks::Part, zone), "{since}");
        }
        // A new call, named with the version the note is at, is no call made again.
        assert!(!says_already(read, Some(read), &add, Asks::Part, zone));
        assert!(!says_already(read, Some(read), &remove, Asks::Part, zone));

        // An add made again finds its event as made of the note it was made of, and one made
        // since with more to it, as made of neither.
        let lone = "---\nevents:\n    Other:\n        start: 2026-12-22\n---\n";
        let standup = event(serde_json::json!({ "start": "2026-12-21 09:30:00+09:00" }));
        let made = edited_event(lone, &standup, zone).expect("an add");
        assert!(says_already(&made, Some(lone), &standup, Asks::Whole, zone));
        let weekly = made.replace("09:30:00+09:00\n", "09:30:00+09:00\n        repeat: {freq: weekly}\n");
        assert!(!says_already(&weekly, Some(lone), &standup, Asks::Whole, zone), "{weekly}");
    }
}
