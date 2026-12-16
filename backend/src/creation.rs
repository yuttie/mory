//! A note's `created_at`: when it was made, which moried says once and nothing changes after.
//!
//! Every reader takes the key for the time the note was made, so a value sent with a note --
//! typed into it, or written by a model -- is not that: it is whatever was sent. A note made
//! through moried is given the time moried made it, and one saved through moried keeps what it
//! holds. `held` is that rule, and `models::commit_save` applies it to every save, whoever asks:
//! the web app, the MCP tools, and anything added later; `models::commit_files` to every note an
//! upload makes; and `moved` holds a rename to it. A file changed with Git, outside moried, is
//! the author's own to answer for.

use serde_yaml::Value;

use crate::mcp::frontmatter;

/// Why a save was refused, in words its author can act on.
#[derive(Debug)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// Whether the file at `path` is a note, which carries a creation time: Markdown, and not one of
/// the files under `.mory/`, which are settings even when written as Markdown, as the task
/// assessment's prompt is.
///
/// Markdown by its type, as the web app opens a note and `note_moves` takes one, so `.markdown`
/// and `.MD` as well as `.md`: a note under either that kept a time sent with it would be one made
/// through moried with whatever time its author chose.
pub fn applies(path: &str) -> bool {
    crate::guess_mime_from_path(path) == "text/markdown" && !path.starts_with(".mory/")
}

/// What a note says of when it was made.
#[derive(Debug, PartialEq)]
enum Said {
    /// No such key.
    Nothing,
    /// The key, with no value: `created_at:`.
    Empty,
    Time(Value),
}

impl Said {
    fn time(&self) -> Option<&Value> {
        match self {
            Said::Time(time) => Some(time),
            Said::Nothing | Said::Empty => None,
        }
    }
}

/// The YAML of `text`'s frontmatter as the listing finds it, which is how every reader of the
/// listing has a note's time: after a byte-order mark too, and between fences with blanks after
/// them, which the in-place editor takes for none. Read the editor's way, a time in such a note
/// would be no time at all, and a save could change it as if mending a note that does not read.
fn listed_yaml(text: &str) -> Option<String> {
    let tree = crate::markdown_tree(text).or_else(|| crate::frontmatter_tree(text))?;
    match crate::get_frontmatter_node(&tree)? {
        markdown::mdast::Node::Yaml(yaml) => Some(yaml.value.clone()),
        _ => None,
    }
}

/// What `text` says, or why its frontmatter does not read: one left open, or a block that is not
/// a YAML mapping.
fn said(text: &str) -> Result<Said, String> {
    let Some(block) = listed_yaml(text) else {
        let unmarked = text.strip_prefix('\u{feff}').unwrap_or(text);
        if unmarked.split_inclusive('\n').next().is_some_and(|line| crate::is_fence(line, "---")) {
            return Err("its frontmatter opens with `---` and is never closed".to_owned());
        }
        return Ok(Said::Nothing);
    };
    match serde_yaml::from_str::<Value>(&block) {
        Ok(Value::Null) => Ok(Said::Nothing),
        Ok(Value::Mapping(keys)) => Ok(match keys.get("created_at") {
            None => Said::Nothing,
            Some(Value::Null) => Said::Empty,
            Some(time) => Said::Time(time.clone()),
        }),
        Ok(_) => Err("its frontmatter is not a mapping of keys".to_owned()),
        Err(error) => Err(format!("its frontmatter is not YAML: {error}")),
    }
}

/// Why the frontmatter of `text` does not read, if it does not: for a tool that writes a note
/// whole to refuse one no reader would take the keys of, or whose fences the other tools would not
/// edit between.
pub fn fault(text: &str) -> Option<String> {
    match frontmatter::check_fences(text) {
        Err(error) => Some(error.to_string()),
        Ok(()) => said(text).err(),
    }
}

fn spelt(time: &Value) -> String {
    serde_yaml::to_string(time).map(|text| text.trim().to_owned()).unwrap_or_default()
}

/// Why the file at `from`, holding `content`, is not renamed to `to`, if it is not.
///
/// A rename writes nothing, so it gives a note no time and changes none, and a note moved to
/// another note's path keeps what it holds. But a file that is no note, a text file or a setting
/// under `.mory/`, holds whatever it was saved with, `created_at` included: made a note by a
/// rename, it could be one carrying a time moried never gave it. Which it is cannot be told from
/// the file -- a note renamed to a text file and back holds the time it was given -- so that
/// rename is refused while the listing would read a time in it, rather than the file rewritten,
/// which a rename is not.
pub fn moved(from: &str, to: &str, content: &[u8]) -> Result<(), Refused> {
    if applies(from) || !applies(to) {
        return Ok(());
    }
    let Some(Ok(Said::Time(time))) = std::str::from_utf8(content).ok().map(said) else {
        return Ok(());
    };
    Err(Refused(format!(
        "{from:?} carries `created_at: {}`, and as {to:?} it would be a note holding that time. \
         It is no note, so it holds whatever it was saved with, and moried cannot tell whether \
         the time is one it gave: it gives a note its `created_at` only as it makes the note, \
         and a rename makes nothing. Remove the key from {from:?} first, and then rename it.",
        spelt(&time),
    )))
}

/// The content to write at `path`, given `content` for it over `existing`, the file there now.
///
/// A note being made is given the present time, and is refused if it carries a `created_at` of
/// its own, or frontmatter that does not read, which could be given none. A note being replaced
/// keeps its time: content without the key has it put back, and content with another value, or
/// with one where the note had none, is refused, naming what it holds.
///
/// Where the frontmatter of either side does not read on a replacement, the content is written
/// as it is: the note holds no time a reader takes then, and replacing it whole is how such a
/// note is mended. Anything that is not a note, or not text, is written as it is too.
pub fn held<'a>(path: &str, content: &'a [u8], existing: Option<&[u8]>) -> Result<std::borrow::Cow<'a, [u8]>, Refused> {
    use std::borrow::Cow;
    if !applies(path) {
        return Ok(Cow::Borrowed(content));
    }
    let Ok(text) = std::str::from_utf8(content) else {
        return Ok(Cow::Borrowed(content));
    };
    let Some(existing) = existing else {
        return match said(text) {
            Ok(Said::Nothing) => frontmatter::with_created_at(text, crate::note_time::now_local().into())
                .map(|stamped| Cow::Owned(stamped.into_bytes()))
                .map_err(|error| Refused(format!("{path:?} was not made: {error}"))),
            Ok(Said::Empty | Said::Time(_)) => Err(Refused(format!(
                "{path:?} was not made: a new note is given its `created_at` by moried, the time \
                 it is made, so it cannot carry one of its own. Remove the key from its \
                 frontmatter.",
            ))),
            Err(why) => Err(Refused(format!(
                "{path:?} was not made: {why}, so moried cannot give it its `created_at`.",
            ))),
        };
    };
    let (Some(Ok(before)), Ok(after)) = (std::str::from_utf8(existing).ok().map(said), said(text)) else {
        return Ok(Cow::Borrowed(content));
    };
    match (before.time(), &after) {
        (None, Said::Nothing | Said::Empty) => Ok(Cow::Borrowed(content)),
        (Some(time), Said::Time(sent)) if time == sent => Ok(Cow::Borrowed(content)),
        (Some(time), Said::Nothing) => frontmatter::with_created_at(text, time.clone())
            .map(|kept| Cow::Owned(kept.into_bytes()))
            .map_err(|error| Refused(format!("{path:?} was not saved: {error}"))),
        (Some(time), Said::Empty | Said::Time(_)) => Err(Refused(format!(
            "{path:?} was not saved: `created_at` says when the note was made, so it is not \
             changed. It is `{}`: write it so, or leave the key out and it is kept. To change it \
             all the same, edit the file with Git, outside moried.",
            spelt(time),
        ))),
        (None, Said::Time(_)) => Err(Refused(format!(
            "{path:?} was not saved: this note has no `created_at`, and one is given only when a \
             note is made. Remove the key. To give it one all the same, edit the file with Git, \
             outside moried.",
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MADE: &str = "---\ncreated_at: 2026-10-04 14:05:12+09:00\ntags: [work]\n---\n\n# Note\n";

    fn held_text(path: &str, content: &str, existing: Option<&str>) -> Result<String, String> {
        held(path, content.as_bytes(), existing.map(str::as_bytes))
            .map(|written| String::from_utf8(written.into_owned()).unwrap())
            .map_err(|refused| refused.0)
    }

    fn time_of(text: &str) -> Value {
        frontmatter::value(text).unwrap()["created_at"].clone()
    }

    /// The time is moried's, written as the first key, and the rest of the note is as sent.
    #[test]
    fn a_new_note_is_given_the_time_it_is_made() {
        let before = crate::note_time::now_local();
        for (sent, rest) in [
            ("# Plain\n", "---\n\n# Plain\n"),
            ("---\n# Keep\ntags: [work]\n---\n\n# Note\n", "# Keep\ntags: [work]\n---\n\n# Note\n"),
            ("---\r\ntags: [work]\r\n---\r\n# Note\r\n", "tags: [work]\r\n---\r\n# Note\r\n"),
            ("---\n---\n# Empty\n", "---\n# Empty\n"),
        ] {
            let written = held_text("ideas/draft.md", sent, None).unwrap();
            assert!(written.starts_with("---\ncreated_at: ") || written.starts_with("---\r\ncreated_at: "), "{written:?}");
            assert!(written.ends_with(rest), "{written:?}");
            let time = time_of(&written);
            let time = time.as_str().unwrap();
            assert!(before.as_str() <= time && time <= crate::note_time::now_local().as_str(), "{time}");
        }
    }

    /// Whatever it says: a time of its own is what was sent, not when the note was made.
    #[test]
    fn a_new_note_carrying_a_time_is_refused() {
        for sent in [
            MADE,
            "---\ncreated_at:\n---\n# Empty\n",
            "---\ncreated_at: yesterday\n---\n# Words\n",
            "---\ncreated_at: [2026]\n---\n# List\n",
        ] {
            let why = held_text("ideas/draft.md", sent, None).unwrap_err();
            assert!(why.contains("given its `created_at` by moried"), "{sent:?}: {why}");
        }
    }

    /// It could be given no time, and would be listed as a note without one.
    #[test]
    fn a_new_note_whose_frontmatter_does_not_read_is_refused() {
        for sent in [
            "---\ntags: [\n---\n# Broken\n",
            "---\n- a\n---\n# List\n",
            "---\ntags: [a]\n# Open\n",
            "\u{feff}---\ntags: [a]\n---\n# Mark\n",
            "--- \ntags: [a]\n---\n# Space\n",
        ] {
            let why = held_text("ideas/draft.md", sent, None).unwrap_err();
            assert!(why.contains("was not made"), "{sent:?}: {why}");
        }
    }

    #[test]
    fn a_saved_note_keeps_its_time() {
        // Sent as it is, however the rest changed.
        let edited = MADE.replace("# Note", "# Note, edited").replace("[work]", "[home]");
        assert_eq!(held_text("n.md", &edited, Some(MADE)).unwrap(), edited);
        // The same value spelt another way is the same time.
        let quoted = MADE.replace("2026-10-04 14:05:12+09:00", "\"2026-10-04 14:05:12+09:00\"");
        assert_eq!(held_text("n.md", &quoted, Some(MADE)).unwrap(), quoted);

        // Left out, it is put back, with the rest as sent.
        for (sent, rest) in [
            ("---\n# Keep\ntags: [home]\n---\n\n# Rewritten\n", "# Keep\ntags: [home]\n---\n\n# Rewritten\n"),
            ("# No frontmatter\n", "---\n\n# No frontmatter\n"),
        ] {
            let written = held_text("n.md", sent, Some(MADE)).unwrap();
            assert_eq!(time_of(&written), time_of(MADE), "{written:?}");
            assert!(written.ends_with(rest), "{written:?}");
        }
    }

    #[test]
    fn a_saved_note_is_refused_another_time() {
        for sent in [
            MADE.replace("14:05:12", "14:05:13"),
            MADE.replace("2026-10-04 14:05:12+09:00", "2026-10-04T14:05:12+09:00"),
            MADE.replace(" 2026-10-04 14:05:12+09:00", ""),
        ] {
            let why = held_text("n.md", &sent, Some(MADE)).unwrap_err();
            assert!(why.contains("It is `2026-10-04 14:05:12+09:00`"), "{sent:?}: {why}");
        }
    }

    /// An older note, or one written by hand: it stays without one through moried.
    #[test]
    fn a_note_made_without_a_time_is_given_none_later() {
        for old in ["# Old\n", "---\ntags: [a]\n---\n# Old\n", "---\ncreated_at:\n---\n# Old\n"] {
            assert_eq!(held_text("n.md", "---\ntags: [b]\n---\n# Old, edited\n", Some(old)).unwrap(), "---\ntags: [b]\n---\n# Old, edited\n");
            assert_eq!(held_text("n.md", "---\ncreated_at:\n---\n# Old\n", Some(old)).unwrap(), "---\ncreated_at:\n---\n# Old\n");
            let why = held_text("n.md", MADE, Some(old)).unwrap_err();
            assert!(why.contains("this note has no `created_at`"), "{old:?}: {why}");
        }
    }

    /// Replacing a note whole is how one that does not read is mended, and how a reader leaves a
    /// draft they are half way through: neither side holds a time to keep then.
    #[test]
    fn a_note_that_does_not_read_is_written_as_sent() {
        for broken in ["---\ncreated_at: 2026-10-04 14:05:12+09:00\ntags: [\n---\n# Broken\n", "---\ncreated_at: 2026-10-04 14:05:12+09:00\n# Open\n", "\u{feff}---\ncreated_at: 2020-01-01\n# Marked and open\n"] {
            assert_eq!(held_text("n.md", MADE, Some(broken)).unwrap(), MADE);
            assert_eq!(held_text("n.md", broken, Some(MADE)).unwrap(), broken);
        }
        assert_eq!(held(".x.md", b"\xff\xfe", Some(MADE.as_bytes())).unwrap().as_ref(), b"\xff\xfe");
        assert_eq!(held("n.md", MADE.as_bytes(), Some(b"\xff\xfe")).unwrap().as_ref(), MADE.as_bytes());
    }

    /// The listing reads frontmatter after a byte-order mark, and between fences with blanks after
    /// them, where the in-place editor does not: a time there is one a reader takes, and is held as
    /// any other rather than written over as frontmatter that does not read.
    #[test]
    fn a_time_the_listing_reads_is_held_whatever_its_fences() {
        let other = "2020-01-01 00:00:00+09:00";
        for fenced in [
            format!("\u{feff}---\ncreated_at: {other}\ntags: [a]\n---\n\n# Note\n"),
            format!("--- \ncreated_at: {other}\ntags: [a]\n---\n\n# Note\n"),
            format!("---\ncreated_at: {other}\ntags: [a]\n--- \n\n# Note\n"),
        ] {
            let (listed, _) = crate::extract_metadata(fenced.as_bytes(), "text/markdown");
            assert_eq!(listed.unwrap()["created_at"], other, "the listing reads {fenced:?}");

            // Sent over a note made at another time, it would give the note this one.
            let why = held_text("n.md", &fenced, Some(MADE)).unwrap_err();
            assert!(why.contains("It is `2026-10-04 14:05:12+09:00`"), "{fenced:?}: {why}");
            // Without the key, it could not be put back without changing a fence.
            let unkeyed = fenced.replace(&format!("created_at: {other}\n"), "");
            assert!(held_text("n.md", &unkeyed, Some(MADE)).unwrap_err().contains("was not saved"), "{unkeyed:?}");
            // With the time it holds, it is the same time.
            let same = fenced.replace(other, "2026-10-04 14:05:12+09:00");
            assert_eq!(held_text("n.md", &same, Some(MADE)).unwrap(), same);

            // A note holding a time so keeps it as any note does.
            let why = held_text("n.md", MADE, Some(&fenced)).unwrap_err();
            assert!(why.contains(&format!("It is `{other}`")), "{fenced:?}: {why}");
            let kept = held_text("n.md", "# Rewritten\n", Some(&fenced)).unwrap();
            assert_eq!(kept, format!("---\ncreated_at: {other}\n---\n\n# Rewritten\n"));
        }
    }

    /// A note is what the web app opens as one, and what moried's other code takes for one: a file
    /// of the type `text/markdown`, whichever extension gives it that.
    #[test]
    fn a_note_by_any_markdown_extension_is_held_to_it() {
        for path in ["ideas/draft.markdown", "Draft.MD", "notes/x.Markdown"] {
            assert_eq!(crate::guess_mime_from_path(path), "text/markdown", "{path}");
            assert!(applies(path), "{path}");
            let why = held_text(path, MADE, None).unwrap_err();
            assert!(why.contains("given its `created_at` by moried"), "{path}: {why}");
            let why = held_text(path, &MADE.replace("14:05:12", "14:05:13"), Some(MADE)).unwrap_err();
            assert!(why.contains("It is `2026-10-04 14:05:12+09:00`"), "{path}: {why}");
        }
    }

    /// A rename writes nothing, so only one that would make a note holding a time it was not given
    /// is refused: a note moved keeps its own, and a time the listing does not read is none.
    #[test]
    fn a_rename_makes_no_note_of_a_file_carrying_a_time() {
        let why = moved("draft.txt", "draft.md", MADE.as_bytes()).unwrap_err().0;
        assert!(why.contains("`created_at: 2026-10-04 14:05:12+09:00`") && why.contains("Remove the key"), "{why}");
        assert!(moved(".mory/x.md", "x.MD", MADE.as_bytes()).is_err());
        // Behind a fence the listing reads, the time is read as any other.
        assert!(moved("draft.txt", "draft.md", format!("\u{feff}{MADE}").as_bytes()).is_err());

        for (from, to) in [("n.md", "ideas/n.md"), ("n.md", "n.txt"), ("n.md", ".mory/n.md"), ("a.txt", "a.yaml")] {
            assert!(moved(from, to, MADE.as_bytes()).is_ok(), "{from} to {to}");
        }
        for content in ["# Plain\n", "---\ntags: [a]\n---\n# Tagged\n", "---\ncreated_at:\n---\n# Empty\n", "---\ncreated_at: [\n---\n# Broken\n"] {
            assert!(moved("draft.txt", "draft.md", content.as_bytes()).is_ok(), "{content:?}");
        }
        assert!(moved("draft.bin", "draft.md", b"\xff\xfe").is_ok());
    }

    /// A note renamed to a text file holds the time moried gave it, and is refused its way back
    /// all the same: what the refusal says of the time must hold of that one too.
    #[test]
    fn a_rename_refused_claims_nothing_of_where_the_time_came_from() {
        assert!(moved("rv/kana.md", "rv/kana.txt", MADE.as_bytes()).is_ok());
        let why = moved("rv/kana.txt", "rv/kana.md", MADE.as_bytes()).unwrap_err().0;
        assert!(!why.contains("did not give"), "{why}");
        assert!(why.contains("cannot tell"), "{why}");
    }

    /// Settings, templates and other files hold whatever they are given.
    #[test]
    fn only_a_note_is_held_to_it() {
        assert!(applies("n.md") && applies(".tasks/a.md") && applies(".events/b.md") && applies("ideas/draft.md"));
        for path in [".mory/task-assessment.md", ".mory/plans/2026-10.yaml", "meeting.template", "plot.png", "n.md.bak"] {
            assert!(!applies(path), "{path}");
            assert_eq!(held_text(path, MADE, None).unwrap(), MADE);
            assert_eq!(held_text(path, "# Plain\n", Some(MADE)).unwrap(), "# Plain\n");
        }
    }
}
