//! Editing a note's YAML frontmatter in place, one key at a time.
//!
//! The obvious implementation -- parse the block, change the value, serialize it back -- was
//! measured against the real repository and rejected. Of the 952 notes that carried frontmatter
//! then, a `serde_yaml` round-trip reproduced 61 byte for byte. A post-processor tuned to the house
//! style (four-space nesting, sequences indented under their key, an empty value left empty rather
//! than spelled `null`) reached 494. The remaining 458 cannot be reached at all, because what they
//! lose is not formatting: comments are dropped, block scalars are reflowed, and flow-style
//! entries such as `{ start: 2025-10-06 13:00, end: +1.5h }` are expanded. One real note keeps a
//! commented-out list of candidate interview dates directly under its `events:` block; a
//! round-trip deletes it. "The notes must outlive the app" is not compatible with rewriting nine
//! notes in ten every time a task's status changes.
//!
//! So the edit is textual: find the key's line, change that line, leave every other byte alone.
//! Text manipulation being what it is, the result is then checked against an oracle --
//! `serde_yaml` parses both the intended result and the edited text, and the edit is refused
//! unless they are the same value. `serde_yaml` decides what the file *means*; the text decides
//! what it *looks like*, and neither is trusted on its own.

use serde_yaml::{Mapping, Value};

/// The default indentation for a level the note does not already demonstrate.
const DEFAULT_INDENT: usize = 4;

/// A note split into its frontmatter and its body.
#[derive(Debug, Clone)]
pub struct Note {
    /// The YAML between the fences, fence lines excluded. Always ends in a newline when
    /// non-empty.
    pub block: String,
    /// Everything after the closing fence.
    pub body: String,
    /// False when the note had no frontmatter at all, so rendering knows whether adding one is a
    /// change to the body's leading whitespace.
    had_frontmatter: bool,
}

impl Note {
    /// Split `text` at its frontmatter fences.
    ///
    /// A note with no frontmatter is all body, which is the ordinary case for a note that has
    /// never carried tags or a task.
    pub fn parse(text: &str) -> Self {
        let Some(rest) = text.strip_prefix("---\n") else {
            return Self {
                block: String::new(),
                body: text.to_owned(),
                had_frontmatter: false,
            };
        };
        // The closing fence is a line that is exactly `---`. YAML's `...` ends a document too, but
        // the listing does not take it for a fence, so neither does an edit: one made through it
        // would bring keys the web app never read into play.
        let mut offset = 0;
        for line in rest.split_inclusive('\n') {
            let trimmed = line.strip_suffix('\n').unwrap_or(line);
            if trimmed == "---" {
                return Self {
                    block: rest[..offset].to_owned(),
                    body: rest[offset + line.len()..].to_owned(),
                    had_frontmatter: true,
                };
            }
            offset += line.len();
        }
        // An unterminated fence is not frontmatter; treat the whole file as body rather than
        // guessing where the author meant it to end.
        Self {
            block: String::new(),
            body: text.to_owned(),
            had_frontmatter: false,
        }
    }

    pub fn render(&self) -> String {
        if self.block.trim().is_empty() {
            return self.body.clone();
        }
        let mut block = self.block.clone();
        if !block.is_empty() && !block.ends_with('\n') {
            block.push('\n');
        }
        // A note that is *gaining* frontmatter needs a blank line before its heading, which is
        // how every note in the repository is written. One that already had frontmatter keeps
        // whatever separator it already had.
        let body = if self.had_frontmatter || self.body.starts_with('\n') || self.body.is_empty() {
            self.body.clone()
        }
        else {
            format!("\n{}", self.body)
        };
        format!("---\n{block}---\n{body}")
    }
}

/// One change to a note's frontmatter.
#[derive(Debug, Clone)]
pub enum Change {
    /// Set the key at `path`, creating the mappings above it if they are missing.
    Set { path: Vec<String>, value: Value },
    /// Remove the key at `path`. Removing something absent is not an error.
    Remove { path: Vec<String> },
    /// Insert `value` into the list at `path` so that it becomes item `index`, creating the list
    /// if it is missing. The items around it keep their lines, comments and flow style included,
    /// which setting the whole list would not.
    Insert { path: Vec<String>, index: usize, value: Value },
    /// Remove item `index` from the list at `path`.
    RemoveItem { path: Vec<String>, index: usize },
}

impl Change {
    pub fn set(path: &[&str], value: impl Into<Value>) -> Self {
        Self::Set {
            path: path.iter().map(|part| (*part).to_owned()).collect(),
            value: value.into(),
        }
    }

    pub fn remove(path: &[&str]) -> Self {
        Self::Remove {
            path: path.iter().map(|part| (*part).to_owned()).collect(),
        }
    }

    pub fn insert(path: &[&str], index: usize, value: impl Into<Value>) -> Self {
        Self::Insert {
            path: path.iter().map(|part| (*part).to_owned()).collect(),
            index,
            value: value.into(),
        }
    }

    pub fn remove_item(path: &[&str], index: usize) -> Self {
        Self::RemoveItem {
            path: path.iter().map(|part| (*part).to_owned()).collect(),
            index,
        }
    }

    fn path(&self) -> &[String] {
        match self {
            Change::Set { path, .. }
            | Change::Remove { path }
            | Change::Insert { path, .. }
            | Change::RemoveItem { path, .. } => path,
        }
    }
}

/// What the note's frontmatter says, for a tool that only looks: `None` when it is not valid YAML,
/// and `Null` when there is none, which asks nothing of a caller that reads keys by `get`. An edit
/// has its own reasons to refuse a block and says them, so it does not come through here.
pub fn value(text: &str) -> Option<Value> {
    if let Some((_, block, _)) = creation_block(text) {
        serde_yaml::from_str(block).ok()
    }
    else {
        serde_yaml::from_str(&Note::parse(text).block).ok()
    }
}

/// Why an edit was refused, in words a model can act on, and the web app's reader too: its task
/// changes are edited here as the tools' are, and it shows a refusal as it comes.
#[derive(Debug)]
pub struct EditError(pub String);

/// What to do with a note this module will not edit: change it as text, as whoever is told can,
/// in the web app or through the tools, or with any editor.
pub(super) const AS_TEXT: &str = "Change it as text instead: in the note's own view in the web app, with read_note \
                       and update_note, or by hand.";

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn refuse(message: impl Into<String>) -> EditError {
    EditError(message.into())
}

/// A fence as the listing reads one, its line ending already taken off.
fn is_listed_fence(line: &str) -> bool {
    crate::is_fence(line, "---")
}

/// Refuses a note whose frontmatter the listing reads but this module would not find: one after a
/// byte-order mark, or behind a fence with white space after it.
///
/// `Note::parse` takes neither for a fence, so an edit would put a second block above the first,
/// and the note's own tags, task and events would become body text. Teaching it those spellings
/// would only spread them, so the note is refused instead, for its author to fix.
pub fn check_fences(text: &str) -> Result<(), EditError> {
    let mut lines = text.split_inclusive('\n');
    let first = lines.next().unwrap_or_default();
    let unmarked = first.strip_prefix('\u{feff}');
    let opening = unmarked.unwrap_or(first).trim_end_matches(['\n', '\r']);
    if !is_listed_fence(opening) {
        return Ok(());
    }
    let fault = if unmarked.is_some() {
        "opens with a byte-order mark before its `---`"
    }
    else if opening != "---" {
        "opens with a `---` that has white space after it"
    }
    else {
        match lines.map(|line| line.trim_end_matches(['\n', '\r'])).find(|line| is_listed_fence(line)) {
            Some(closing) if closing != "---" => "closes with a `---` that has white space after it",
            _ => return Ok(()),
        }
    };
    Err(refuse(format!(
        "this note's frontmatter {fault}, which the web app reads but an edit in place does not, so \
         nothing was written. Each fence must be a line that is exactly `---`. {AS_TEXT}",
    )))
}

/// Apply `changes` to `text`'s frontmatter and return the whole note.
pub fn apply(text: &str, changes: &[Change]) -> Result<String, EditError> {
    check_fences(text)?;
    if text.starts_with("---\r\n") {
        return Err(refuse(format!("CRLF frontmatter cannot be edited safely in place, so nothing was written. {AS_TEXT}")));
    }
    let mut note = Note::parse(text);
    // `parse` reads a fence it sees no close to as body, and the edit would then put a second
    // block above it, turning the note's own frontmatter into text. A closing `---\r` is one
    // such close, in a note whose lines end in CRLF after its opening fence.
    if !note.had_frontmatter && text.starts_with("---\n") {
        return Err(refuse(format!(
            "this note opens its frontmatter with `---` but has no closing `---` line the editor \
             can find, so nothing was written. {AS_TEXT}",
        )));
    }

    let before: Value = if note.block.trim().is_empty() {
        Value::Mapping(Mapping::new())
    }
    else {
        serde_yaml::from_str(&note.block)
            .map_err(|e| refuse(format!("the note's frontmatter is not valid YAML: {e}")))?
    };
    let before = match before {
        Value::Mapping(mapping) => mapping,
        Value::Null => Mapping::new(),
        _ => return Err(refuse("the note's frontmatter is not a mapping")),
    };

    // A change the note already satisfies is dropped before any text is touched. Without this a
    // no-op set still rewrites its line, and rewriting a `note: |` block scalar as a quoted
    // one-liner is a change the oracle cannot object to -- it means the same thing -- but which
    // the author would not recognise as their file.
    let changes = changes
        .iter()
        .filter(|change| !already_satisfied(&before, change))
        .cloned()
        .collect::<Vec<_>>();
    if changes.is_empty() {
        return Ok(text.to_owned());
    }

    // What the result must mean, computed in memory and never written out.
    let expected = expected_value(&before, &changes)?;

    let mut lines = block_lines(&note.block);
    let step = detect_indent(&lines);
    for change in &changes {
        apply_one(&mut lines, step, change)?;
    }
    let edited = lines.join("");

    // The oracle. A textual edit that parses to anything other than the intended value is a bug
    // in this module, and a bug here would quietly corrupt a note.
    let actual: Value = if edited.trim().is_empty() {
        Value::Mapping(Mapping::new())
    }
    else {
        serde_yaml::from_str(&edited).map_err(|e| {
            refuse(format!(
                "editing this note's frontmatter would have made it invalid YAML ({e}); \
                 nothing was written. {AS_TEXT}",
            ))
        })?
    };
    let actual = match actual {
        Value::Mapping(mapping) => mapping,
        Value::Null => Mapping::new(),
        _ => return Err(refuse("the edited frontmatter is not a mapping")),
    };
    if actual != expected {
        return Err(refuse(format!(
            "this note's frontmatter is shaped in a way the in-place editor cannot change \
             safely, so nothing was written. {AS_TEXT}",
        )));
    }

    // `had_frontmatter` deliberately keeps its original value: `render` uses it to decide
    // whether the body needs a blank line put in front of a heading that never had one.
    note.block = edited;
    Ok(note.render())
}

/// Whether the note already says what the change asks for.
fn already_satisfied(before: &Mapping, change: &Change) -> bool {
    let path = change.path();
    let Some((last, parents)) = path.split_last() else {
        return false;
    };
    let mut cursor = before;
    for part in parents {
        match cursor.get(Value::String(part.clone())) {
            Some(Value::Mapping(next)) => cursor = next,
            // A missing parent means a Set has work to do and a Remove does not.
            _ => return matches!(change, Change::Remove { .. }),
        }
    }
    let existing = cursor.get(Value::String(last.clone()));
    match change {
        Change::Set { value, .. } => existing == Some(value),
        Change::Remove { .. } => existing.is_none(),
        // A list edit always changes the list.
        Change::Insert { .. } | Change::RemoveItem { .. } => false,
    }
}

/// The mapping the edited block must parse to.
fn expected_value(before: &Mapping, changes: &[Change]) -> Result<Mapping, EditError> {
    let mut result = before.clone();
    for change in changes {
        let path = change.path();
        let Some((last, parents)) = path.split_last() else {
            return Err(refuse("a frontmatter change needs a key to change"));
        };

        // Removing a key under a parent that does not exist is already done, and must not
        // create the parent on its way to discovering that.
        if matches!(change, Change::Remove { .. }) {
            remove_under(&mut result, parents, last);
            continue;
        }
        if let Change::RemoveItem { index, .. } = change {
            let Some(list) = list_under(&mut result, parents, last) else {
                return Err(refuse(format!("there is no list at `{}`", path.join("."))));
            };
            if *index >= list.len() {
                return Err(refuse(format!("`{}` has no item {index}", path.join("."))));
            }
            list.remove(*index);
            continue;
        }

        let mut cursor = &mut result;
        for part in parents {
            let key = Value::String(part.clone());
            // A missing or empty level becomes a mapping; `events:` with nothing under it is the
            // ordinary state of a note that has never had an event.
            let entry = cursor.entry(key.clone()).or_insert(Value::Null);
            if matches!(entry, Value::Null) {
                *entry = Value::Mapping(Mapping::new());
            }
            let Value::Mapping(next) = entry else {
                return Err(refuse(format!(
                    "`{part}` in this note's frontmatter is not a mapping, so `{}` cannot be \
                     set under it",
                    path.join("."),
                )));
            };
            cursor = next;
        }

        match change {
            Change::Set { value, .. } => {
                cursor.insert(Value::String(last.clone()), value.clone());
            },
            Change::Insert { index, value, .. } => {
                let entry = cursor.entry(Value::String(last.clone())).or_insert(Value::Null);
                // `key:` with nothing after it is how a note spells an empty list too.
                if entry.is_null() {
                    *entry = Value::Sequence(Vec::new());
                }
                let Value::Sequence(list) = entry else {
                    return Err(refuse(format!(
                        "`{}` in this note's frontmatter is not a list",
                        path.join("."),
                    )));
                };
                if *index > list.len() {
                    return Err(refuse(format!("`{}` has no place {index}", path.join("."))));
                }
                list.insert(*index, value.clone());
            },
            Change::Remove { .. } | Change::RemoveItem { .. } => {},
        }
    }
    Ok(result)
}

/// The list at `last` under the mapping `parents` leads to, if there is one.
fn list_under<'a>(mapping: &'a mut Mapping, parents: &[String], last: &str) -> Option<&'a mut Vec<Value>> {
    let mut cursor = mapping;
    for part in parents {
        cursor = cursor.get_mut(Value::String(part.clone()))?.as_mapping_mut()?;
    }
    cursor.get_mut(Value::String(last.to_owned()))?.as_sequence_mut()
}

/// Removes `last` from the mapping `parents` leads to, if it is there, and says whether it was.
///
/// A parent the removal leaves with nothing in it becomes `null`, not `{}`: the text has nothing
/// after the key, which is how a note spells an empty one and which `serde_yaml` reads as `null`.
/// Expecting `{}` made the oracle refuse the removal of an event's only key, or of the last of a
/// task's alarms, though the edit was exactly what was asked. Only a parent that the removal
/// emptied is changed so: `events: {}` that the note wrote itself keeps meaning a mapping.
fn remove_under(mapping: &mut Mapping, parents: &[String], last: &str) -> bool {
    let Some((first, rest)) = parents.split_first() else {
        return mapping.remove(Value::String(last.to_owned())).is_some();
    };
    let key = Value::String(first.clone());
    let (removed, emptied) = match mapping.get_mut(&key) {
        Some(Value::Mapping(child)) => {
            let removed = remove_under(child, rest, last);
            (removed, child.is_empty())
        },
        _ => (false, false),
    };
    if removed && emptied {
        mapping.insert(key, Value::Null);
    }
    removed
}

// ---------------------------------------------------------------------------------------------
// The textual engine
// ---------------------------------------------------------------------------------------------

/// The block as lines, each keeping its own newline so joining is lossless.
fn block_lines(block: &str) -> Vec<String> {
    block.split_inclusive('\n').map(str::to_owned).collect()
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Whether a line carries no structure of its own, so it belongs to whatever surrounds it.
fn is_filler(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.is_empty() || trimmed.starts_with('#')
}

/// The note's own step for a *new* level of nesting.
///
/// Only mapping-under-mapping transitions count. A note that indents its sequences by two and
/// its mappings by four -- which real notes do -- would otherwise teach this the wrong number,
/// and the levels that already exist are measured directly anyway.
fn detect_indent(lines: &[String]) -> usize {
    let mut previous = None;
    for line in lines {
        if is_filler(line) {
            continue;
        }
        let indent = indent_of(line);
        if let Some(previous) = previous {
            if indent > previous && !line.trim_start().starts_with("- ") {
                return indent - previous;
            }
        }
        previous = Some(indent);
    }
    DEFAULT_INDENT
}

/// Whether a line, leading white space removed, is a list item's dash. `-1on1:` is a key.
fn is_dash(trimmed: &str) -> bool {
    trimmed.strip_prefix('-').is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

/// Where the `:` that ends a line's key is, the line's leading white space removed: the first one
/// at the end of the line or followed by white space, past the closing quote of a quoted key.
///
/// A quote opens a quoted key only at its start. `Mom's birthday:` is a plain key with an
/// apostrophe in it, and `'Talk: intro':` a quoted one with a colon in it.
fn key_end(trimmed: &str) -> Option<usize> {
    let bytes = trimmed.as_bytes();
    let mut from = 0;
    if let Some(&quote @ (b'"' | b'\'')) = bytes.first() {
        let mut i = 1;
        loop {
            let &byte = bytes.get(i)?;
            if quote == b'"' && byte == b'\\' {
                i += 2;
                continue;
            }
            // `''` is a quote inside a single-quoted key.
            if quote == b'\'' && byte == b'\'' && bytes.get(i + 1) == Some(&b'\'') {
                i += 2;
                continue;
            }
            if byte == quote {
                break;
            }
            i += 1;
        }
        from = i + 1;
    }
    (from..bytes.len()).find(|&i| {
        bytes[i] == b':' && bytes.get(i + 1).is_none_or(|next| next.is_ascii_whitespace())
    })
}

/// The key a line declares, or `None` when it declares none.
///
/// The key is parsed rather than compared as text, so a quoted key matches the name it spells.
fn key_of(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    if is_filler(line) || is_dash(trimmed) {
        return None;
    }
    let raw = &trimmed[..key_end(trimmed)?];
    serde_yaml::from_str::<Value>(raw)
        .ok()
        .and_then(|value| match value {
            Value::String(key) => Some(key),
            other => serde_yaml::to_string(&other)
                .ok()
                .map(|text| text.trim().to_owned()),
        })
}

/// The half-open range of lines belonging to the value nested under `lines[at]`.
///
/// That is every line indented past the key, and the dashes of a list written at the key's own
/// indentation, which YAML allows and older notes do (`times:` over `- start: …`). Nothing else
/// at that indentation can belong to the key, so a mapping's range is what it always was.
///
/// Trailing filler is left outside the range, so a comment that separates two blocks stays where
/// the author put it rather than being swept into the one above. A block scalar's lines are never
/// filler, however they read.
fn child_range(lines: &[String], at: usize) -> (usize, usize) {
    if let Some(end) = block_scalar_end(lines, at) {
        return (at + 1, end);
    }
    let parent = indent_of(&lines[at]);
    let mut end = at + 1;
    let mut last_real = at + 1;
    while end < lines.len() {
        if is_filler(&lines[end]) {
            end += 1;
            continue;
        }
        let indent = indent_of(&lines[end]);
        let trimmed = lines[end].trim();
        let dash = trimmed == "-" || trimmed.starts_with("- ");
        if indent < parent || (indent == parent && !dash) {
            break;
        }
        end = block_scalar_end(lines, end).unwrap_or(end + 1);
        last_real = end;
    }
    (at + 1, last_real)
}

/// Where the block scalar `lines[at]` opens ends (`note: |`, `- >-`, `- note: |+`), or `None`
/// when it opens none.
///
/// Every line indented past what owns the scalar -- the key, or the dash of an item that is the
/// scalar -- is its content however it reads: an event's `note` is Markdown, and a heading in it
/// starts with `#`. So is a blank line between two of them, and the blank lines after them when
/// the scalar keeps its trailing newlines (`|+`).
fn block_scalar_end(lines: &[String], at: usize) -> Option<usize> {
    let line = &lines[at];
    let mut column = indent_of(line);
    let mut rest = line[column..].trim_end_matches('\n');
    let mut owner = column;
    while is_dash(rest) {
        owner = column;
        let after = rest[1..].trim_start();
        column += rest.len() - after.len();
        rest = after;
    }
    let header = if rest.starts_with(['|', '>']) {
        rest.split(" #").next().unwrap_or(rest).trim_end()
    }
    else {
        owner = column;
        inline_value(rest)?
    };
    let mut indicators = header.chars();
    let opens = matches!(indicators.next(), Some('|' | '>'))
        && header.len() <= 3
        && indicators.all(|c| matches!(c, '+' | '-' | '1'..='9'));
    if !opens {
        return None;
    }
    let keep = header.contains('+');
    let mut end = at + 1;
    for (i, content) in lines.iter().enumerate().skip(at + 1) {
        if content.trim().is_empty() {
            if keep {
                end = i + 1;
            }
            continue;
        }
        if indent_of(content) <= owner {
            break;
        }
        end = i + 1;
    }
    Some(end)
}

/// Where `key` is declared within `[from, to)` at exactly `indent`.
fn find_key(lines: &[String], from: usize, to: usize, indent: usize, key: &str) -> Option<usize> {
    (from..to).find(|&i| {
        !is_filler(&lines[i])
            && indent_of(&lines[i]) == indent
            && key_of(&lines[i]).as_deref() == Some(key)
    })
}

/// Whether a key line's value continues onto following lines rather than sitting on the line:
/// what follows the key's colon, its comment left out.
fn inline_value(line: &str) -> Option<&str> {
    let (value, _) = value_and_comment(line)?;
    Some(value)
}

/// What follows a key line's colon, apart from the comment that ends the line, which keeps the
/// white space in front of it so that a line rewritten around it keeps its spacing.
///
/// A `#` starts a comment only after white space. One inside a quoted or flow value may be taken
/// for a comment, but what is left of the value is then still one that every caller refuses.
fn value_and_comment(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim_start().trim_end_matches('\n').trim_end();
    let rest = &trimmed[key_end(trimmed)? + 1..];
    let hash = rest
        .char_indices()
        .find(|&(i, c)| c == '#' && rest[..i].ends_with(char::is_whitespace))
        .map(|(i, _)| i);
    Some(match hash {
        Some(i) => (rest[..i].trim(), &rest[rest[..i].trim_end().len()..]),
        None => (rest.trim(), ""),
    })
}

/// A key line with its value replaced, keeping the key as the note spells it and its comment.
fn with_value(line: &str, value: &str) -> String {
    let indent = indent_of(line);
    let trimmed = line[indent..].trim_end_matches('\n').trim_end();
    let colon = key_end(trimmed).unwrap_or(trimmed.len().saturating_sub(1));
    let comment = value_and_comment(line).map_or("", |(_, comment)| comment);
    let space = if value.is_empty() { "" } else { " " };
    format!("{}{}{space}{value}{comment}\n", &line[..indent], &trimmed[..=colon])
}

/// Refuses a list written other than as a block list, which the item edits do not read: flow
/// style, an anchor or a tag on the key's line.
fn check_block_list(line: &str, path: &[String]) -> Result<(), EditError> {
    if ["", "[]", "null", "~"].contains(&inline_value(line).unwrap_or("")) {
        return Ok(());
    }
    Err(refuse(format!(
        "`{}` is written in flow style in this note, which the in-place editor will not edit \
         an item at a time. {AS_TEXT}",
        path.join("."),
    )))
}

fn apply_one(
    lines: &mut Vec<String>,
    default_step: usize,
    change: &Change,
) -> Result<(), EditError> {
    let path = change.path();
    let Some((last, parents)) = path.split_last() else {
        return Err(refuse("a frontmatter change needs a key to change"));
    };

    // Descend to the mapping that holds `last`, creating levels that are missing.
    //
    // `level` is the indentation keys actually sit at in the current range, read off the note
    // rather than computed: a note that indents one level by two spaces and the next by four is
    // still a note, and guessing a single step for the whole file corrupts it.
    let mut from = 0usize;
    let mut to = lines.len();
    let mut level = 0usize;
    let mut step = default_step;
    for part in parents {
        match find_key(lines, from, to, level, part) {
            Some(at) => {
                let value = inline_value(&lines[at]).unwrap_or("");
                if value.starts_with('{') || value.starts_with('[') {
                    return Err(refuse(format!(
                        "`{part}` is written in flow style in this note, which the in-place \
                         editor will not edit. {AS_TEXT}",
                    )));
                }
                if !value.is_empty() && value != "null" && value != "~" {
                    return Err(refuse(format!(
                        "`{part}` holds a plain value in this note, so `{}` cannot be set under \
                         it.",
                        path.join("."),
                    )));
                }
                // `part: null` is the same emptiness as `part:`, spelled out; make it the shape
                // a child can go under.
                if value == "null" || value == "~" {
                    lines[at] = with_value(&lines[at], "");
                }
                let (child_from, child_to) = child_range(lines, at);
                let child_level = (child_from..child_to)
                    .find(|&i| !is_filler(&lines[i]))
                    .map(|i| indent_of(&lines[i]))
                    .unwrap_or(level + step);
                if child_level <= level {
                    return Err(refuse(format!(
                        "`{part}` in this note is not indented the way the in-place editor \
                         expects.",
                    )));
                }
                step = child_level - level;
                from = child_from;
                to = child_to;
                level = child_level;
            },
            None => {
                match change {
                    // Removing something whose parent does not exist is already done.
                    Change::Remove { .. } => return Ok(()),
                    Change::RemoveItem { .. } => {
                        return Err(refuse(format!("there is no list at `{}`", path.join("."))));
                    },
                    Change::Set { .. } | Change::Insert { .. } => {},
                }
                let at = insertion_point(lines, from, to);
                lines.insert(at, format!("{}{}:\n", " ".repeat(level), spell_key(part)));
                from = at + 1;
                to = at + 1;
                level += step;
            },
        }
    }

    let existing = find_key(lines, from, to, level, last);
    match change {
        Change::Remove { .. } => {
            if let Some(at) = existing {
                let (_, end) = child_range(lines, at);
                lines.drain(at..end);
            }
        },
        Change::Set { value, .. } => {
            match existing {
                Some(at) => {
                    // Replacing a value that already spans lines -- a sequence, a nested
                    // mapping, a block scalar -- reuses the indentation those lines already
                    // have. A note that indented a block scalar's body by eight keeps eight.
                    let (child_from, child_to) = child_range(lines, at);
                    let child_step = (child_from..child_to)
                        .find(|&i| !is_filler(&lines[i]))
                        .map(|i| indent_of(&lines[i]).saturating_sub(level))
                        .filter(|depth| *depth > 0)
                        .unwrap_or(step);
                    let rendered = render_entry(last, value, level, child_step);
                    lines.splice(at..child_to, rendered);
                },
                None => {
                    let at = insertion_point(lines, from, to);
                    lines.splice(at..at, render_entry(last, value, level, step));
                },
            }
        },
        Change::Insert { index, value, .. } => {
            let whole = || Value::Sequence(vec![value.clone()]);
            let Some(at) = existing else {
                let at = insertion_point(lines, from, to);
                lines.splice(at..at, render_entry(last, &whole(), level, step));
                return Ok(());
            };
            check_block_list(&lines[at], path)?;
            let items = list_items(lines, at, last)?;
            let Some(&(first, _)) = items.first() else {
                // An empty list becomes a block list of one, under the key line as it was.
                let mut list = vec![with_value(&lines[at], "")];
                list.extend(render_item(value, level + step, step));
                lines.splice(at..at + 1, list);
                return Ok(());
            };
            let before = match items.get(*index) {
                Some(&(start, _)) => start,
                None => items[items.len() - 1].1,
            };
            lines.splice(before..before, render_item(value, indent_of(&lines[first]), step));
        },
        Change::RemoveItem { index, .. } => {
            let Some(at) = existing else {
                return Err(refuse(format!("there is no list at `{}`", path.join("."))));
            };
            check_block_list(&lines[at], path)?;
            let items = list_items(lines, at, last)?;
            let Some(&(start, end)) = items.get(*index) else {
                return Err(refuse(format!("`{}` has no item {index}", path.join("."))));
            };
            lines.drain(start..end);
            // `key:` with nothing under it would read as null; the list is empty, and says so.
            if items.len() == 1 {
                lines[at] = with_value(&lines[at], "[]");
            }
        },
    }
    Ok(())
}

/// The half-open range of lines each item of the block list under `lines[at]` occupies.
///
/// An item runs from its dash to its last real line, so a comment between two items stays
/// where it is when either goes. Anything at the items' indentation that is not an item means
/// the list is not shaped as this expects, and is refused rather than guessed at.
fn list_items(lines: &[String], at: usize, key: &str) -> Result<Vec<(usize, usize)>, EditError> {
    let (from, to) = child_range(lines, at);
    let mut items: Vec<(usize, usize)> = Vec::new();
    let mut item_indent = None;
    let mut i = from;
    while i < to {
        let line = &lines[i];
        if is_filler(line) {
            if is_items_comment(line, item_indent) {
                if let Some(item) = items.last_mut() {
                    item.1 = i + 1;
                }
            }
            i += 1;
            continue;
        }
        let indent = indent_of(line);
        let expected = *item_indent.get_or_insert(indent);
        let trimmed = line.trim();
        if indent < expected || (indent == expected && trimmed != "-" && !trimmed.starts_with("- ")) {
            return Err(refuse(format!(
                "`{key}` in this note is not a list the in-place editor can change. {AS_TEXT}",
            )));
        }
        let next = block_scalar_end(lines, i).unwrap_or(i + 1);
        match items.last_mut() {
            Some(item) if indent > expected => item.1 = next,
            _ => items.push((i, next)),
        }
        i = next;
    }
    // `child_range` leaves trailing comments out of the list, and the last item's are its own.
    if let Some(item) = items.last_mut() {
        while item.1 < lines.len() && is_items_comment(&lines[item.1], item_indent) {
            item.1 += 1;
        }
    }
    Ok(items)
}

/// Whether a line is a comment indented past the items' dashes, such as a field written out of
/// use (`# end: 12:00` under `- start: …`), which goes with the item above it rather than staying
/// behind when it is removed or ending up under the next one added.
fn is_items_comment(line: &str, item_indent: Option<usize>) -> bool {
    line.trim_start().starts_with('#') && item_indent.is_some_and(|dash| indent_of(line) > dash)
}

/// Where a new key at `level` goes: after the last real line of the range, before its trailing
/// filler, so a comment that trails a block stays below what it comments on.
fn insertion_point(lines: &[String], from: usize, to: usize) -> usize {
    let mut at = to.min(lines.len());
    while at > from && is_filler(&lines[at - 1]) {
        at -= 1;
    }
    at
}

/// A key, quoted only when it needs to be, and always as `key_of` reads it back: a key the
/// editor writes and then cannot find is an event no tool can change or remove.
fn spell_key(key: &str) -> String {
    let spelled = spell_key_plainly(key);
    if key_of(&format!("{spelled}:\n")).as_deref() == Some(key) {
        return spelled;
    }
    // YAML's double-quoted style takes JSON's escapes.
    serde_json::to_string(key).unwrap_or(spelled)
}

fn spell_key_plainly(key: &str) -> String {
    let simple = !key.is_empty()
        && !key.starts_with(['#', '-', '?', '&', '*', '!', '|', '>', '%', '@', '`', '"', '\''])
        && !key.contains(':')
        && !key.contains('\n')
        && key.trim() == key;
    if simple {
        // Round-trip it: a bare word that YAML would read as a bool, a number or a date must be
        // quoted, and `serde_yaml` is the authority on which those are.
        let reads_back = serde_yaml::from_str::<Value>(key)
            .is_ok_and(|value| value == Value::String(key.to_owned()));
        if reads_back {
            return key.to_owned();
        }
    }
    serde_yaml::to_string(&Value::String(key.to_owned()))
        .map(|text| text.trim().to_owned())
        .unwrap_or_else(|_| format!("{key:?}"))
}

/// One key and its value, as the lines they occupy.
fn render_entry(key: &str, value: &Value, level: usize, indent: usize) -> Vec<String> {
    let pad = " ".repeat(level);
    let key = spell_key(key);
    match value {
        Value::Sequence(items) if items.is_empty() => vec![format!("{pad}{key}: []\n")],
        Value::Sequence(items) => {
            let mut lines = vec![format!("{pad}{key}:\n")];
            for item in items {
                lines.extend(render_item(item, level + indent, indent));
            }
            lines
        },
        Value::Mapping(entries) if entries.is_empty() => vec![format!("{pad}{key}: {{}}\n")],
        Value::Mapping(entries) => {
            let mut lines = vec![format!("{pad}{key}:\n")];
            for (child_key, child_value) in entries {
                lines.extend(render_entry(&key_text(child_key), child_value, level + indent, indent));
            }
            lines
        },
        Value::Null => vec![format!("{pad}{key}:\n")],
        // A multi-line string written as a quoted one-liner full of \n escapes is unreadable in
        // a file meant to be edited by hand, and these are exactly the `note:` fields an event
        // carries.
        Value::String(text) if is_block_scalar_safe(text) => {
            let body_pad = " ".repeat(level + indent);
            // `|` keeps the single trailing newline the string ends with; `|-` says there is
            // none. Getting this wrong changes the value, which the oracle would catch -- but it
            // is cheaper to be right than to be refused.
            let (header, content) = match text.strip_suffix('\n') {
                Some(content) if !content.ends_with('\n') => ("|", content),
                _ => ("|-", text.as_str()),
            };
            let mut lines = vec![format!("{pad}{key}: {header}\n")];
            for line in content.split('\n') {
                if line.is_empty() {
                    lines.push("\n".to_owned());
                }
                else {
                    lines.push(format!("{body_pad}{line}\n"));
                }
            }
            lines
        },
        scalar => vec![format!("{pad}{key}: {}\n", spell_scalar(scalar))],
    }
}

/// A mapping key as text, for `render_entry` to spell.
fn key_text(key: &Value) -> String {
    match key {
        Value::String(text) => text.clone(),
        other => serde_yaml::to_string(other).map(|text| text.trim().to_owned()).unwrap_or_default(),
    }
}

/// One list item, as the lines it occupies, its dash at `level`.
///
/// A mapping or a list is written at the level its contents sit at, two past the dash, and the
/// dash then takes the place of its first line's indentation: `- start: …` with `end: …` lined
/// up under `start`, as the notes write their `times:`.
fn render_item(value: &Value, level: usize, indent: usize) -> Vec<String> {
    let pad = " ".repeat(level);
    let mut lines: Vec<String> = match value {
        Value::Mapping(entries) if !entries.is_empty() => entries
            .iter()
            .flat_map(|(key, child)| render_entry(&key_text(key), child, level + 2, indent))
            .collect(),
        Value::Sequence(items) if !items.is_empty() => {
            items.iter().flat_map(|item| render_item(item, level + 2, indent)).collect()
        },
        scalar => return vec![format!("{pad}- {}\n", spell_scalar(scalar))],
    };
    lines[0] = format!("{pad}- {}", &lines[0][level + 2..]);
    lines
}

/// Whether a string can be written as a plain block scalar and read back unchanged.
///
/// YAML takes a literal block's indentation from its first non-empty line, so a value whose
/// first line is empty or starts with white space would need an explicit indentation indicator
/// (`|2`), and one ending in more than one newline would need `|+`. Those are spelled as a quoted
/// string instead, by `spell_scalar`: uglier, but never wrong.
///
/// A line that is only white space is fine, and worth allowing: the notes use two trailing
/// spaces as a Markdown hard line break, and a "blank" line in such a value is really two
/// spaces. Written at the block's own indentation plus its own content it reads back verbatim,
/// which was measured rather than assumed.
fn is_block_scalar_safe(text: &str) -> bool {
    let Some(first) = text.split('\n').next() else {
        return false;
    };
    text.contains('\n') && !first.is_empty() && !first.starts_with([' ', '\t']) && !text.ends_with("\n\n")
}

/// A scalar on one line, quoted only when it needs to be.
///
/// Only empty sequences and mappings reach this, as `[]` and `{}`: `render_entry` and
/// `render_item` write the rest as blocks, so nothing here has to fit a collection onto a line.
/// A string of several lines is double-quoted with its escapes, since `serde_yaml` would write it
/// as a block scalar, which needs lines of its own.
fn spell_scalar(value: &Value) -> String {
    if let Value::String(text) = value {
        if text.contains('\n') {
            // YAML's double-quoted style takes JSON's escapes.
            return serde_json::to_string(text).unwrap_or_default();
        }
    }
    serde_yaml::to_string(value)
        .map(|text| text.trim_end().trim_end_matches("\n...").trim().to_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_value_of_a_note_is_its_frontmatter_read_as_yaml() {
        let note = "---\ntask:\n    alarms:\n        due_by: [09:00]\n---\n# Body\n\nnot: yaml: at all\n";
        let read = value(note).expect("valid YAML");
        assert_eq!(read["task"]["alarms"]["due_by"][0], "09:00");
        // Nothing past the closing fence is the frontmatter's, however it reads.
        assert_eq!(read.as_mapping().map(Mapping::len), Some(1));

        // No frontmatter is nothing to look at, not a failure to read it.
        let bare = value("# Just a note\n").expect("nothing to read is not an error");
        assert!(bare.is_null(), "{bare:?}");
        assert!(bare.get("events").is_none());
        // And a block that is not YAML says nothing at all.
        assert_eq!(value("---\ntags: [unclosed\n---\n"), None);
    }

    fn set(text: &str, path: &[&str], value: impl Into<Value>) -> String {
        apply(text, &[Change::set(path, value)]).expect("the edit should apply")
    }

    /// The point of the whole module: everything the author wrote that was not asked about comes
    /// back byte for byte.
    #[test]
    fn an_edit_changes_one_line_and_leaves_every_other_byte_alone() {
        let before = "---\n\
                      tags:\n  - 就活\n  - 公募\n\
                      events:\n\
                      \x20   面接日:\n\
                      \x20       start: 2025-07-07 17:00\n\
                      \x20       end: 18:00\n\
                      \x20       color: orange\n\
                      # 面接候補日:\n\
                      #     times:\n\
                      #         - { start: 2025-07-01 16:00, end: 19:00 }\n\
                      ---\n\n# Interview\n\nBody text.\n";
        let after = set(before, &["events", "面接日", "color"], "indigo");

        assert_eq!(after, before.replace("color: orange", "color: indigo"));
        // The commented-out block, the two-space `tags:` list and the body all survive.
        assert!(after.contains("#         - { start: 2025-07-01 16:00, end: 19:00 }"));
        assert!(after.contains("tags:\n  - 就活"));
        assert!(after.ends_with("\n# Interview\n\nBody text.\n"));
    }

    #[test]
    fn a_note_keeps_its_own_indentation_step() {
        let two = "---\ntask:\n  progress: 0\n---\n\n# T\n";
        assert!(set(two, &["task", "importance"], 3).contains("\n  importance: 3\n"));

        let four = "---\ntask:\n    progress: 0\n---\n\n# T\n";
        assert!(set(four, &["task", "importance"], 3).contains("\n    importance: 3\n"));
    }

    /// `events:` with nothing under it is the ordinary state of a note that never had one.
    #[test]
    fn an_empty_key_becomes_the_parent_of_what_is_added_under_it() {
        let before = "---\ntags:\n    - x\nevents:\n---\n\n# N\n";
        let after = apply(
            before,
            &[
                Change::set(&["events", "Book club", "start"], "2026-03-12 19:00"),
                Change::set(&["events", "Book club", "color"], "indigo"),
            ],
        )
        .expect("the edit should apply");
        assert_eq!(
            after,
            "---\ntags:\n    - x\nevents:\n    Book club:\n        start: 2026-03-12 19:00\n\
             \x20       color: indigo\n---\n\n# N\n",
        );
    }

    #[test]
    fn a_note_with_no_frontmatter_gains_one() {
        let after = set("# Just a heading\n", &["task", "progress"], 0);
        assert_eq!(after, "---\ntask:\n    progress: 0\n---\n\n# Just a heading\n");
    }

    #[test]
    fn a_sequence_is_written_in_the_house_style() {
        let before = "---\ntask:\n    scheduled_dates: []\n---\n\n# T\n";
        let after = set(
            before,
            &["task", "scheduled_dates"],
            Value::Sequence(vec!["2026-03-01".into(), "2026-03-02".into()]),
        );
        assert_eq!(
            after,
            "---\ntask:\n    scheduled_dates:\n        - 2026-03-01\n        - 2026-03-02\n\
             ---\n\n# T\n",
        );
        // And back to empty, which must not leave the old items behind.
        let emptied = set(&after, &["task", "scheduled_dates"], Value::Sequence(vec![]));
        assert_eq!(emptied, before);
    }

    #[test]
    fn removing_a_key_takes_its_children_with_it() {
        let before = "---\nevents:\n    A:\n        start: 2026-01-01\n    B:\n        \
                      start: 2026-02-01\n---\n\n# N\n";
        let after = apply(before, &[Change::remove(&["events", "A"])])
            .expect("the removal should apply");
        assert_eq!(after, "---\nevents:\n    B:\n        start: 2026-02-01\n---\n\n# N\n");

        // Removing something absent is not an error, and changes nothing.
        assert_eq!(
            apply(before, &[Change::remove(&["events", "Z"])]).expect("no-op"),
            before,
        );
        assert_eq!(
            apply(before, &[Change::remove(&["task", "progress"])]).expect("no-op"),
            before,
        );
    }

    /// The last thing under a key going leaves the key with nothing after it, which is how a note
    /// spells an empty one, and is what the edit means: `events:` with no events.
    #[test]
    fn removing_the_last_key_under_a_parent_leaves_the_parent_empty() {
        let before = "---\nevents:\n    A:\n        start: 2026-01-01\n---\n\n# N\n";
        let after = apply(before, &[Change::remove(&["events", "A"])])
            .expect("emptying a mapping is not a shape the editor cannot change");
        assert_eq!(after, "---\nevents:\n---\n\n# N\n");

        // Under a parent that is itself under another, with siblings and comments around it.
        let before = "---\ntask:\n    alarms:\n        due_by: [09:00]\n    # Kept.\n    progress: 0\n\
                      tags: [x]\n---\n\n# N\n";
        let after = apply(before, &[Change::remove(&["task", "alarms", "due_by"])])
            .expect("the removal should apply");
        assert_eq!(after, "---\ntask:\n    alarms:\n    # Kept.\n    progress: 0\ntags: [x]\n---\n\n# N\n");

        // And the empty parent is one a later change can fill again, in the same batch or not.
        let again = apply(&after, &[Change::set(&["task", "alarms", "deadline"], "x")])
            .expect("an empty key takes children");
        assert!(again.contains("    alarms:\n        deadline: x\n"), "{again}");
        let batch = apply(
            before,
            &[
                Change::remove(&["task", "alarms", "due_by"]),
                Change::set(&["task", "alarms", "deadline"], "x"),
            ],
        )
        .expect("a batch that empties a parent and refills it");
        assert!(batch.contains("    alarms:\n        deadline: x\n"), "{batch}");
    }

    /// Only a parent the removal emptied is treated so: one the note wrote as `{}` is left alone.
    #[test]
    fn a_removal_that_removes_nothing_does_not_change_what_a_parent_is() {
        let before = "---\nevents: {}\n---\n\n# N\n";
        assert_eq!(apply(before, &[Change::remove(&["events", "A"])]).expect("no-op"), before);
    }

    #[test]
    fn a_block_scalar_is_replaced_whole_rather_than_half() {
        let before = "---\nevents:\n    A:\n        note: |\n            line one\n            \
                      line two\n        color: red\n---\n\n# N\n";
        let after = set(before, &["events", "A", "note"], "short");
        assert_eq!(
            after,
            "---\nevents:\n    A:\n        note: short\n        color: red\n---\n\n# N\n",
        );
    }

    #[test]
    fn a_string_no_plain_block_can_hold_is_quoted() {
        let lone = "---\nevents:\n    A:\n        start: 2025-01-01\n---\n";
        for note in ["\nafter a blank line", " indented\nsecond", "two trailing\n\n"] {
            let edited = apply(lone, &[Change::set(&["events", "A", "note"], note)]).unwrap_or_else(|e| panic!("{note:?}: {e}"));
            assert_eq!(value(&edited).unwrap()["events"]["A"]["note"], note);
            let item = Value::Mapping(Mapping::from_iter([("start".into(), "2025-01-02".into()), ("note".into(), note.into())]));
            apply(lone, &[Change::insert(&["events", "A", "times"], 0, item)]).unwrap_or_else(|e| panic!("{note:?} in an item: {e}"));
            apply(lone, &[Change::insert(&["events", "A", "times"], 0, note)]).unwrap_or_else(|e| panic!("{note:?} as an item: {e}"));
        }
    }

    /// A key whose name YAML would read as something else has to be quoted, or the note would
    /// come back meaning something different.
    #[test]
    fn a_key_that_is_not_a_plain_string_is_quoted() {
        let after = set("---\nevents:\n---\n\n# N\n", &["events", "2026-01-01"], Value::Null);
        assert!(after.contains("2026-01-01"), "{after}");
        // Whatever spelling was chosen, it must read back as the name that was asked for.
        let parsed: Value = serde_yaml::from_str(&Note::parse(&after).block).expect("valid YAML");
        assert!(parsed["events"].as_mapping().unwrap().contains_key("2026-01-01"));
    }

    #[test]
    fn a_key_the_editor_writes_is_one_it_finds_again() {
        // An apostrophe is not a quote after the key's start, a dash not followed by a space is
        // not an item, and a colon inside a quoted key does not end it.
        for name in ["Mom's birthday", "-1on1", "Talk: intro", "'quoted'", "say \"hi\"", "a\\b"] {
            let created = apply("---\nevents:\n---\n", &[Change::set(&["events", name, "start"], "2026-01-01")])
                .unwrap_or_else(|e| panic!("{name:?}: {e}"));
            for change in [
                Change::set(&["events", name, "color"], "red"),
                Change::insert(&["events", name, "instances"], 0, Value::Mapping(Mapping::from_iter([("start".into(), "2026-01-08".into())]))),
                Change::remove(&["events", name]),
            ] {
                apply(&created, &[change]).unwrap_or_else(|e| panic!("{name:?}: {e}\n{created}"));
            }
        }
    }

    /// Flow style is the shape the editor cannot reach into, and it says so instead of guessing.
    #[test]
    fn a_flow_mapping_is_refused_rather_than_mangled() {
        let before = "---\nevents: { A: { start: 2026-01-01 } }\n---\n\n# N\n";
        let error = apply(before, &[Change::set(&["events", "A", "color"], "red")])
            .expect_err("flow style should be refused");
        assert!(error.0.contains("flow style"), "{error}");
    }

    #[test]
    fn a_scalar_cannot_be_given_children() {
        let before = "---\ntask: not a mapping\n---\n\n# N\n";
        assert!(apply(before, &[Change::set(&["task", "progress"], 0)]).is_err());
    }

    #[test]
    fn invalid_yaml_is_reported_rather_than_edited() {
        let before = "---\ntags: [unclosed\n---\n\n# N\n";
        let error = apply(before, &[Change::set(&["task", "progress"], 0)])
            .expect_err("invalid YAML should be refused");
        assert!(error.0.contains("not valid YAML"), "{error}");
    }

    #[test]
    fn a_fence_that_does_not_close_is_refused_rather_than_doubled() {
        // A note whose lines end in CRLF past its opening fence closes with `---\r`.
        let mixed = "---\nevents:\r\n    A:\r\n        start: 2026-09-23\r\n---\r\n\r\n# Body\r\n";
        let error = apply(mixed, &[Change::set(&["events", "A", "start"], "2026-09-24")]).expect_err("no close seen");
        assert!(error.0.contains("no closing"), "{error}");
        let unterminated = "---\ntags: [a]\n\n# Body\n";
        assert!(apply(unterminated, &[Change::set(&["tags"], Value::Sequence(vec!["b".into()]))]).is_err());
        // A note with no fence at all still gains a block.
        assert!(apply("# Body\n", &[Change::set(&["tags"], Value::Sequence(vec!["b".into()]))]).is_ok());
    }

    #[test]
    fn a_comment_on_a_keys_line_stays_and_is_not_its_value() {
        let before = "---\nevents:  # the calendar\n    A:\n        start: 2025-01-02\n---\n";
        let added = apply(before, &[Change::set(&["events", "A", "color"], "red")]).expect("a set under it");
        assert_eq!(added, before.replace("2025-01-02\n", "2025-01-02\n        color: red\n"));
        let empty = "---\nevents: ~   # none yet\n---\n";
        let filled = apply(empty, &[Change::set(&["events", "A", "start"], "2025-01-02")]).expect("a set under it");
        assert_eq!(filled, "---\nevents:   # none yet\n    A:\n        start: 2025-01-02\n---\n");
    }

    #[test]
    fn a_block_scalars_lines_go_with_it_however_they_read() {
        // A Markdown heading in an event's note, and a blank line inside it.
        let lone = "---\nevents:\n    A:\n        note: |\n            Agenda\n\n            # Minutes\n        start: 2025-01-01\n---\n";
        let replaced = apply(lone, &[Change::set(&["events", "A", "note"], "short")]).expect("a set");
        assert_eq!(replaced, "---\nevents:\n    A:\n        note: short\n        start: 2025-01-01\n---\n");
        let removed = apply(lone, &[Change::remove(&["events", "A", "note"])]).expect("a removal");
        assert_eq!(removed, "---\nevents:\n    A:\n        start: 2025-01-01\n---\n");
    }

    #[test]
    fn the_body_is_never_touched() {
        let before = "---\ntask:\n    progress: 0\n---\n\n# T\n\n---\n\nA horizontal rule above.\n";
        let after = set(before, &["task", "progress"], 50);
        assert!(after.ends_with("\n# T\n\n---\n\nA horizontal rule above.\n"));
        assert!(after.contains("progress: 50"));
    }

    /// Older notes write a list's dashes at its key's own indentation, which YAML allows. Those
    /// dashes are the key's, to remove with it and to replace with it.
    #[test]
    fn a_list_at_its_keys_indentation_is_the_keys() {
        let before = "---\nevents:\n  Meeting:\n    color: light-green\n    times:\n    - start: 2021-01-20 11:00\n    - { start: 2021-01-13 10:00, end: +1h }\n---\n";
        let after = apply(before, &[Change::remove(&["events", "Meeting", "times"])])
            .expect("the whole list");
        assert_eq!(after, "---\nevents:\n  Meeting:\n    color: light-green\n---\n");

        let tags = "---\ntags:\n- 研究室\n- 学生\n---\n\n# Meeting\n";
        let after = set(tags, &["tags"], Value::Sequence(vec!["研究室".into()]));
        assert_eq!(after, "---\ntags:\n    - 研究室\n---\n\n# Meeting\n");

        // A key added after such a list goes after its dashes, not among them.
        let after = set(before, &["events", "Meeting", "location"], "Room 4");
        assert!(after.ends_with("    - { start: 2021-01-13 10:00, end: +1h }\n    location: Room 4\n---\n"), "{after}");
    }

    fn occurrence(fields: &[(&str, &str)]) -> Value {
        let mut mapping = Mapping::new();
        for (key, value) in fields {
            mapping.insert((*key).into(), (*value).into());
        }
        Value::Mapping(mapping)
    }

    /// Shaped as real notes write their `times:`: block items and flow items in one list, a
    /// multi-line note, and a commented-out candidate between two items.
    const LISTED: &str = "---\n\
                          events:\n\
                          \x20   Committee:\n\
                          \x20       times:\n\
                          \x20           - { start: 2024-12-02 13:00, end: +1.5h }\n\
                          \x20           - start: 2025-03-14 16:00\n\
                          \x20             note: |\n\
                          \x20               Room 826\n\
                          \x20               bring the minutes\n\
                          \x20           # - start: 2025-04-01 10:00\n\
                          \x20           - start: 2025-05-20 14:50\n\
                          \x20             end: 16:20\n\
                          ---\n\n# Committee\n";
    const TIMES: &[&str] = &["events", "Committee", "times"];

    /// One item goes in among the others, which keep their lines: a flow item stays a flow item
    /// and the comment stays where it was.
    #[test]
    fn an_item_is_inserted_without_touching_the_others() {
        let item = occurrence(&[("start", "2025-04-08 10:00:00+09:00"), ("end", "+1h")]);
        let after = apply(LISTED, &[Change::insert(TIMES, 2, item)]).expect("an insert");
        assert_eq!(
            after,
            LISTED.replace(
                "            - start: 2025-05-20 14:50\n",
                "            - start: 2025-04-08 10:00:00+09:00\n              end: +1h\n            - start: 2025-05-20 14:50\n",
            ),
        );

        let last = occurrence(&[("start", "2025-06-01")]);
        let after = apply(LISTED, &[Change::insert(TIMES, 3, last)]).expect("an append");
        assert_eq!(
            after,
            LISTED.replace("              end: 16:20\n", "              end: 16:20\n            - start: 2025-06-01\n"),
        );
    }

    /// An item takes the list's own indentation, here two past its key rather than four.
    #[test]
    fn an_item_is_written_at_the_lists_own_indentation() {
        let before = "---\nevents:\n    Lab:\n        times:\n          - start: 2021-02-10 15:00\n---\n";
        let item = occurrence(&[("start", "2021-02-17"), ("note", "E-B-340")]);
        let after = apply(before, &[Change::insert(&["events", "Lab", "times"], 1, item)]).expect("an insert");
        assert!(
            after.ends_with("          - start: 2021-02-10 15:00\n          - start: 2021-02-17\n            note: E-B-340\n---\n"),
            "{after}",
        );
    }

    /// A list that is not there, or is empty, becomes a block list of one, with a multi-line
    /// value kept as a block scalar inside the item.
    #[test]
    fn a_missing_or_empty_list_is_started() {
        let before = "---\nevents:\n    Talk:\n        color: teal\n---\n";
        let item = occurrence(&[("start", "2026-11-05 10:00:00+09:00"), ("note", "Room 4\nbring slides\n")]);
        let after = apply(before, &[Change::insert(&["events", "Talk", "instances"], 0, item.clone())])
            .expect("a new list");
        assert!(
            after.contains(
                "        instances:\n            - start: 2026-11-05 10:00:00+09:00\n              note: |\n                  Room 4\n                  bring slides\n",
            ),
            "{after}",
        );

        let empty = "---\nevents:\n    Talk:\n        instances: []\n---\n";
        let after = apply(empty, &[Change::insert(&["events", "Talk", "instances"], 0, item)])
            .expect("the first item");
        assert!(after.contains("        instances:\n            - start: 2026-11-05"), "{after}");
    }

    /// An item goes with every line it spans, block scalar included, and the comment above the
    /// next one stays. The last one going leaves `[]` rather than a key that reads as null.
    #[test]
    fn an_item_is_removed_with_its_lines_and_nothing_else() {
        let after = apply(LISTED, &[Change::remove_item(TIMES, 1)]).expect("a removal");
        assert_eq!(
            after,
            LISTED.replace(
                "            - start: 2025-03-14 16:00\n              note: |\n                Room 826\n                bring the minutes\n",
                "",
            ),
        );

        let lone = "---\nevents:\n    Lab:\n        times:\n            - start: 2021-02-10 15:00\n        color: teal\n---\n";
        let after = apply(lone, &[Change::remove_item(&["events", "Lab", "times"], 0)]).expect("a removal");
        assert_eq!(after, "---\nevents:\n    Lab:\n        times: []\n        color: teal\n---\n");
    }

    /// Older notes write a list's dashes at its key's own indentation, and an item goes in or
    /// comes out at the same indentation.
    #[test]
    fn a_list_at_its_keys_indentation_takes_items_at_it() {
        let before = "---\nevents:\n  Meeting:\n    color: light-green\n    times:\n    - start: 2021-01-20 11:00\n    - { start: 2021-01-13 10:00, end: +1h }\n---\n";
        let list = &["events", "Meeting", "times"];

        let after = apply(before, &[Change::insert(list, 0, occurrence(&[("start", "2021-01-27"), ("end", "+1h")]))])
            .expect("an insert");
        assert_eq!(
            after,
            before.replace("    times:\n", "    times:\n    - start: 2021-01-27\n      end: +1h\n"),
        );

        let after = apply(before, &[Change::remove_item(list, 1)]).expect("a removal");
        assert_eq!(after, before.replace("    - { start: 2021-01-13 10:00, end: +1h }\n", ""));
    }

    #[test]
    fn a_comment_on_a_list_keys_line_stays_through_its_item_edits() {
        let times = ["events", "A", "times"];
        let before = "---\nevents:  # the calendar\n    A:\n        times:   # newest first\n            - start: 2025-01-02\n        color: red\n---\n";
        let added = apply(before, &[Change::insert(&times, 0, occurrence(&[("start", "2025-01-03")]))]).expect("an insert");
        assert_eq!(added, before.replace("            - start: 2025-01-02\n", "            - start: 2025-01-03\n            - start: 2025-01-02\n"));
        let emptied = apply(before, &[Change::remove_item(&times, 0)]).expect("a removal");
        assert_eq!(emptied, "---\nevents:  # the calendar\n    A:\n        times: []   # newest first\n        color: red\n---\n");
        let refilled = apply(&emptied, &[Change::insert(&times, 0, occurrence(&[("start", "2025-01-04")]))]).expect("an insert");
        assert_eq!(refilled, before.replace("2025-01-02", "2025-01-04"));
    }

    #[test]
    fn removing_from_a_flow_list_says_it_is_flow_style() {
        let flow = "---\nevents:\n    A:\n        times: [{ start: 2025-01-02 }, { start: 2025-01-01 }]\n---\n";
        let error = apply(flow, &[Change::remove_item(&["events", "A", "times"], 0)]).expect_err("flow style");
        assert!(error.0.contains("flow style"), "{error}");
    }

    #[test]
    fn an_items_block_scalar_goes_with_it_however_it_reads() {
        let times = ["events", "A", "times"];
        // A Markdown heading in an occurrence's note, and a blank line inside it.
        let before = "---\nevents:\n    A:\n        times:\n            - start: 2025-01-01\n              note: |\n                  Agenda\n\n                  # Minutes\n---\n";
        let appended = apply(before, &[Change::insert(&times, 1, occurrence(&[("start", "2025-01-02")]))]).expect("an append");
        assert_eq!(appended, before.replace("# Minutes\n---", "# Minutes\n            - start: 2025-01-02\n---"));
        let removed = apply(before, &[Change::remove_item(&times, 0)]).expect("a removal");
        assert_eq!(removed, "---\nevents:\n    A:\n        times: []\n---\n");
        // A scalar that keeps its trailing newlines keeps the blank lines after it.
        let kept = "---\nevents:\n    A:\n        times:\n            - start: 2025-01-01\n              note: |+\n                  Agenda\n\n---\n";
        let appended = apply(kept, &[Change::insert(&times, 1, occurrence(&[("start", "2025-01-02")]))]).expect("an append");
        assert!(appended.ends_with("Agenda\n\n            - start: 2025-01-02\n---\n"), "{appended}");
    }

    #[test]
    fn a_comment_under_an_item_goes_with_it() {
        let times = ["events", "A", "times"];
        let before = "---\nevents:\n    A:\n        times:\n            - start: 2025-01-01\n              # end: 2025-01-01 12:00\n            - start: 2025-01-08\n              # end: 2025-01-08 12:00\n        color: red\n---\n";
        let appended = apply(before, &[Change::insert(&times, 2, occurrence(&[("start", "2025-01-15")]))]).expect("an append");
        assert_eq!(appended, before.replace("        color", "            - start: 2025-01-15\n        color"));
        let first = apply(before, &[Change::remove_item(&times, 0)]).expect("a removal");
        assert_eq!(first, before.replace("            - start: 2025-01-01\n              # end: 2025-01-01 12:00\n", ""));
        let last = apply(before, &[Change::remove_item(&times, 1)]).expect("a removal");
        assert_eq!(last, before.replace("            - start: 2025-01-08\n              # end: 2025-01-08 12:00\n", ""));
        // One at the dashes' own indentation is the list's, and stays.
        let between = "---\nevents:\n    A:\n        times:\n            - start: 2025-01-01\n            # - start: 2025-01-04\n            - start: 2025-01-08\n---\n";
        let removed = apply(between, &[Change::remove_item(&times, 0)]).expect("a removal");
        assert_eq!(removed, between.replace("            - start: 2025-01-01\n", ""));
    }

    /// Several list edits apply in order, each to the list the one before left.
    #[test]
    fn list_edits_apply_in_order() {
        let moved = occurrence(&[("start", "2025-03-21 16:00:00+09:00")]);
        let after = apply(LISTED, &[Change::remove_item(TIMES, 1), Change::insert(TIMES, 1, moved)])
            .expect("a move");
        let times = value(&after).unwrap()["events"]["Committee"]["times"].clone();
        let starts: Vec<_> = times.as_sequence().unwrap().iter().map(|item| item["start"].as_str().unwrap()).collect();
        assert_eq!(starts, ["2024-12-02 13:00", "2025-03-21 16:00:00+09:00", "2025-05-20 14:50"]);
    }

    /// A flow list would have to be rewritten whole, and a missing item is a mistake to report.
    #[test]
    fn a_list_the_editor_cannot_change_is_refused() {
        let flow = "---\nevents:\n    Lab:\n        times: [{ start: 2021-02-10 15:00 }]\n---\n";
        let error = apply(flow, &[Change::insert(&["events", "Lab", "times"], 1, occurrence(&[("start", "2021-02-17")]))])
            .expect_err("flow style");
        assert!(error.0.contains("flow style"), "{error}");

        let error = apply(LISTED, &[Change::remove_item(TIMES, 3)]).expect_err("there are three");
        assert!(error.0.contains("no item 3"), "{error}");
        let error = apply(LISTED, &[Change::remove_item(&["events", "Committee", "instances"], 0)])
            .expect_err("no such list");
        assert!(error.0.contains("no list"), "{error}");
    }
}

/// Where the frontmatter of `text` is: the length of its opening fence, the block between the
/// fences, and the note's line ending. `None` where the note opens with no fence, or never closes
/// the one it opens with.
fn creation_block(text: &str) -> Option<(usize, &str, &str)> {
    let opening = if text.starts_with("---\r\n") { 5 } else if text.starts_with("---\n") { 4 } else { return None; };
    let rest = &text[opening..];
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']) == "---" {
            return Some((opening, &rest[..offset], if opening == 5 { "\r\n" } else { "\n" }));
        }
        offset += line.len();
    }
    None
}

/// `text` with `created_at: <timestamp>` as its first key, every other byte kept: comments, the
/// layout and the line endings of a note written by hand. A note that has the key is returned as
/// it is, and one without frontmatter gains a block. Which time a note is given, and when one is
/// refused, is `creation::held`'s to say.
pub fn with_created_at(text: &str, timestamp: Value) -> Result<String, EditError> {
    check_fences(text)?;
    if let Some((opening, block, eol)) = creation_block(text) {
        let before: Value = serde_yaml::from_str(block).map_err(|error| refuse(format!("Invalid frontmatter: {error}")))?;
        let mut expected = match before {
            Value::Mapping(mapping) => mapping,
            Value::Null => Mapping::new(),
            _ => return Err(refuse("The frontmatter must be a mapping.")),
        };
        if expected.contains_key("created_at") {
            return Ok(text.to_owned());
        }
        expected.insert("created_at".into(), timestamp.clone());
        let scalar = serde_yaml::to_string(&timestamp).map_err(|error| refuse(error.to_string()))?;
        let inserted = format!("created_at: {}{eol}{block}", scalar.trim());
        if serde_yaml::from_str::<Value>(&inserted).ok() != Some(Value::Mapping(expected)) {
            return Err(refuse("Adding created_at would change other frontmatter."));
        }
        return Ok(format!("{}created_at: {}{eol}{}", &text[..opening], scalar.trim(), &text[opening..]));
    }
    if text.starts_with("---\n") || text.starts_with("---\r\n") {
        return Err(refuse("Unclosed frontmatter; refusing to add a second block."));
    }
    apply(text, &[Change::set(&["created_at"], timestamp)])
}

#[cfg(test)]
mod creation_tests {
    use super::*;

    const NOW: &str = "2026-10-04 14:05:12+09:00";

    #[test]
    fn creation_preserves_crlf_frontmatter_and_refuses_unclosed_fences() {
        let before = "---\r\n# Keep\r\ntags: [work]\r\n---\r\n\r\n# Body\r\n";
        let after = with_created_at(before, NOW.into()).unwrap();
        assert!(after.ends_with(&before[5..]));
        assert_eq!(value(&after).unwrap()["tags"], value(before).unwrap()["tags"]);
        assert_eq!(with_created_at(&after, "another".into()).unwrap(), after);
        assert!(with_created_at("---\nmissing fence\n", NOW.into()).is_err());
        assert!(apply(before, &[Change::set(&["tags"], "other")]).is_err());
    }

    #[test]
    fn a_creation_time_is_written_as_the_first_key() {
        let original = "---\ncreated_at: 2026-10-04 14:05:12+09:00\n---\nOld\n";
        let replacement = "---\n# Keep this comment\ntags: [work]\n---\nNew\n";
        let stamped = with_created_at(replacement, value(original).unwrap()["created_at"].clone()).unwrap();
        assert_eq!(stamped, "---\ncreated_at: 2026-10-04 14:05:12+09:00\n# Keep this comment\ntags: [work]\n---\nNew\n");
        assert_eq!(with_created_at(original, NOW.into()).unwrap(), original);
        assert_eq!(with_created_at("# Plain\n", NOW.into()).unwrap(), format!("---\ncreated_at: {NOW}\n---\n\n# Plain\n"));
        assert!(with_created_at("---\ntags: [\n---\n", NOW.into()).is_err());
    }

    /// A fence the listing reads and the editor does not is refused rather than read past: an
    /// edit would have put a second block on top, and the note's own keys would have become text.
    #[test]
    fn frontmatter_the_listing_reads_and_the_editor_does_not_is_refused() {
        for note in [
            "\u{feff}---\ntags: [a]\n---\n# T\n",
            "--- \ntags: [a]\n---\n# T\n",
            "---\t\ntags: [a]\n---\n# T\n",
            "---\ntags: [a]\n--- \n# T\n\n---\n",
        ] {
            let (listed, _) = crate::extract_metadata(note.as_bytes(), "text/markdown");
            assert_eq!(listed.unwrap()["tags"][0], "a", "the listing reads {note:?}");
            let error = apply(note, &[Change::set(&["task", "status", "kind"], "todo")]).unwrap_err();
            assert!(error.0.contains("exactly `---`"), "{note:?}: {error}");
            assert!(with_created_at(note, NOW.into()).is_err(), "{note:?}");
        }
        // A fence the editor reads is still edited, and a note without one gains one.
        assert!(apply("---\ntags: [a]\n---\n# T\n", &[Change::set(&["tags"], "b")]).is_ok());
        assert!(apply("\u{feff}# T\n", &[Change::set(&["tags"], "b")]).is_ok());
    }

    /// `...` ends a YAML document, but the listing takes no such line for a closing fence, so an
    /// edit does not either: it would put keys the web app never read into play.
    #[test]
    fn three_dots_do_not_close_the_frontmatter() {
        let note = "---\ntags: [a]\n...\n# T\n";
        assert_eq!(crate::extract_metadata(note.as_bytes(), "text/markdown").0, None);
        assert!(apply(note, &[Change::set(&["tags"], "b")]).is_err());
        assert!(with_created_at(note, NOW.into()).is_err());
        assert_eq!(value(note), Some(Value::Null), "no frontmatter, as the listing reads it");
    }
}
