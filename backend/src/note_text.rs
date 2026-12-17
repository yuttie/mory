//! A note's title and the text under it, changed in place: what `update_task` writes when it is
//! given a `title` or a `body`.
//!
//! A task is read as the task editor reads one (`extractFrontmatterH1AndRest` in
//! `frontend/src/markdown-utils.ts`): its title is the note's first top-level level-1 heading, and
//! its note is what follows that. So a change of title replaces that heading's lines and a change
//! of body what follows them, and the frontmatter and whatever stands before the heading keep
//! every byte. Each result is parsed again and refused unless it reads back as what was asked
//! for, the way `mcp::frontmatter` checks its own edits, so nothing here needs to know which
//! titles Markdown reads as something else.

use markdown::mdast::Node;

/// Where the parts of a note are, in bytes.
struct Layout {
    /// The end of the frontmatter's closing fence, or 0 for a note without frontmatter.
    frontmatter_end: usize,
    /// The first top-level level-1 heading: where it starts and ends, and its text as written.
    heading: Option<(usize, usize, String)>,
}

fn layout(text: &str) -> Result<Layout, String> {
    let tree = crate::markdown_tree(text)
        .ok_or_else(|| "The note's Markdown cannot be read, so it was not edited.".to_owned())?;
    let children = tree.children().map(Vec::as_slice).unwrap_or_default();
    let frontmatter_end = match children.first() {
        Some(Node::Yaml(yaml)) => yaml.position.as_ref().map_or(0, |position| position.end.offset),
        _ => 0,
    };
    let heading = children.iter().find_map(|node| match node {
        Node::Heading(heading) if heading.depth == 1 => {
            let position = heading.position.as_ref()?;
            // As written rather than as plain text, as the editor holds a title: emphasis, code
            // and links are part of it.
            let written = match (heading.children.first(), heading.children.last()) {
                (Some(first), Some(last)) => {
                    let start = first.position()?.start.offset;
                    let end = last.position()?.end.offset;
                    text.get(start..end)?.trim().to_owned()
                },
                _ => String::new(),
            };
            Some((position.start.offset, position.end.offset, written))
        },
        _ => None,
    });
    Ok(Layout { frontmatter_end, heading })
}

/// The title of `text` as the task editor reads it, or `""` for a note without one.
pub fn title(text: &str) -> Result<String, String> {
    Ok(layout(text)?.heading.map(|(_, _, written)| written).unwrap_or_default())
}

/// `text` without the blank lines it begins with.
fn without_leading_blank_lines(text: &str) -> &str {
    let mut rest = text;
    while let Some(end) = rest.find('\n') {
        if !rest[..end].trim().is_empty() {
            break;
        }
        rest = &rest[end + 1..];
    }
    if rest.trim().is_empty() { "" } else { rest }
}

/// `text` with `title` as its title: in place of its first top-level level-1 heading, or, for a
/// note without one, as a heading put right after the frontmatter.
pub fn with_title(text: &str, title: &str) -> Result<String, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("A task needs a title; the web app's task editor will not save one without it.".to_owned());
    }
    if title.contains(['\n', '\r']) {
        return Err("A title is one line. Put the rest in `body`.".to_owned());
    }
    let layout = layout(text)?;
    let edited = match layout.heading {
        Some((start, end, _)) => format!("{}# {title}{}", &text[..start], &text[end..]),
        None => {
            let rest = without_leading_blank_lines(&text[layout.frontmatter_end..]);
            let head = &text[..layout.frontmatter_end];
            let gap = if head.is_empty() { "" } else { "\n\n" };
            let rest = if rest.is_empty() { String::new() } else { format!("\n{rest}") };
            format!("{head}{gap}# {title}\n{rest}")
        },
    };
    if self::title(&edited)? != title {
        return Err(format!(
            "{title:?} would not be read back as the title it is written as: Markdown reads it as \
             something else after `# `. Nothing was written.",
        ));
    }
    Ok(edited)
}

/// Where what follows the title begins, which `with_body` replaces: after the title, or after the
/// frontmatter for a note without one. An empty `#` is no title, as the listing reads it, but it
/// is a line of the note, which the editor keeps at the start of the body: there the body begins.
fn body_start(layout: &Layout) -> usize {
    match &layout.heading {
        Some((_, end, written)) if !written.is_empty() => *end,
        Some((start, _, _)) => *start,
        None => layout.frontmatter_end,
    }
}

/// What follows the title of `text`, as `with_body` would replace it, byte for byte.
pub fn body(text: &str) -> Result<String, String> {
    let layout = layout(text)?;
    Ok(text[body_start(&layout)..].to_owned())
}

/// `text` with `body` as what follows its title, or, for a note without a title, as everything
/// after the frontmatter. An empty `body` leaves the title alone.
pub fn with_body(text: &str, body: &str) -> Result<String, String> {
    let layout = layout(text)?;
    let title = layout.heading.as_ref().map(|(_, _, written)| written.clone()).unwrap_or_default();
    let keep = body_start(&layout);
    let head = text[..keep].trim_end_matches(['\n', '\r', ' ', '\t']);
    let body = without_leading_blank_lines(body).trim_end();
    let edited = match (head.is_empty(), body.is_empty()) {
        (_, true) if head.is_empty() => String::new(),
        (_, true) => format!("{head}\n"),
        (true, false) => format!("{body}\n"),
        (false, false) => format!("{head}\n\n{body}\n"),
    };
    let after = self::layout(&edited)?;
    // A body that begins with a heading of its own, under a note without a title, would become
    // the title; so would one whose first line underlines the line above it.
    if after.heading.map(|(_, _, written)| written).unwrap_or_default() != title {
        return Err(
            "That body would change the task's title: its text is read as part of the first \
             level-1 heading. Pass the title as `title`, and start the body below it. Nothing was \
             written."
                .to_owned(),
        );
    }
    // And one that begins the note, where it has neither frontmatter nor a title, would be read as
    // frontmatter if it opens with a fence: a block no check was made of.
    if after.frontmatter_end != layout.frontmatter_end
        || edited.get(..layout.frontmatter_end) != text.get(..layout.frontmatter_end)
    {
        return Err(
            "That body would change the note's frontmatter: a note with neither frontmatter nor a \
             title begins with its body, and a body opening with a `---` line would be read as \
             frontmatter. Give the task a title with `title`, or start the body another way. \
             Nothing was written."
                .to_owned(),
        );
    }
    Ok(edited)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &str = "---\n# why\ntask:\n    status: {kind: todo}\n---\n\n# Old *title*\n\nFirst.\n\n## Part\n\nSecond.\n";

    #[test]
    fn a_title_is_read_as_written() {
        assert_eq!(title(NOTE).unwrap(), "Old *title*");
        assert_eq!(title("Setext `code`\n===\n\nBody\n").unwrap(), "Setext `code`");
        assert_eq!(title("---\ntask: {}\n---\n\nNo heading.\n").unwrap(), "");
        // Not top-level, so body, as the listing reads it.
        assert_eq!(title("> # Quoted\n\n- # Listed\n").unwrap(), "");
        assert_eq!(title("#\n\nBody\n").unwrap(), "");
    }

    #[test]
    fn the_body_is_what_a_new_one_would_replace() {
        assert_eq!(body(NOTE).unwrap(), "\n\nFirst.\n\n## Part\n\nSecond.\n");
        // From the end of the closing fence, as the frontmatter ends there.
        assert_eq!(body("---\ntask: {}\n---\nNo heading.\n").unwrap(), "\nNo heading.\n");
        assert_eq!(body("#\nKept.\n").unwrap(), "#\nKept.\n");
        for text in [NOTE, "---\ntask: {}\n---\nNo heading.\n", "#\nKept.\n"] {
            let replaced = with_body(text, "New.").unwrap();
            assert_eq!(replaced.strip_suffix(&body(&replaced).unwrap()), text.strip_suffix(&body(text).unwrap()), "{text:?}");
        }
    }

    #[test]
    fn a_title_replaces_the_heading_and_nothing_else() {
        assert_eq!(with_title(NOTE, " New `title` ").unwrap(), NOTE.replace("# Old *title*", "# New `title`"));
        // Both lines of a Setext heading go, and what stands before the heading stays.
        assert_eq!(
            with_title("---\ntask: {}\n---\n\nBefore.\n\nOld\n===\n\nBody\n", "New").unwrap(),
            "---\ntask: {}\n---\n\nBefore.\n\n# New\n\nBody\n",
        );
        assert_eq!(with_title("# Old ##\n", "New").unwrap(), "# New\n");
        // The first of two, as the title is.
        assert_eq!(with_title("# A\n\n# B\n", "C").unwrap(), "# C\n\n# B\n");
    }

    #[test]
    fn a_note_without_a_title_is_given_one_after_its_frontmatter() {
        assert_eq!(
            with_title("---\ntask: {}\n---\n\n\nBody.\n", "New").unwrap(),
            "---\ntask: {}\n---\n\n# New\n\nBody.\n",
        );
        assert_eq!(with_title("---\ntask: {}\n---\n", "New").unwrap(), "---\ntask: {}\n---\n\n# New\n");
        assert_eq!(with_title("Body.\n", "New").unwrap(), "# New\n\nBody.\n");
        assert_eq!(with_title("", "New").unwrap(), "# New\n");
        // An empty heading is where the title goes.
        assert_eq!(with_title("---\ntask: {}\n---\n\n#\n\nBody.\n", "New").unwrap(), "---\ntask: {}\n---\n\n# New\n\nBody.\n");
    }

    #[test]
    fn a_title_markdown_reads_otherwise_is_refused() {
        assert!(with_title(NOTE, "  ").unwrap_err().starts_with("A task needs a title"));
        assert!(with_title(NOTE, "One\nTwo").unwrap_err().starts_with("A title is one line"));
        // A closing sequence of `#` is not part of a heading's text.
        assert!(with_title(NOTE, "Issue #").unwrap_err().contains("would not be read back"));
        assert_eq!(with_title(NOTE, "Issue #12").unwrap(), NOTE.replace("Old *title*", "Issue #12"));
        assert_eq!(with_title(NOTE, "C#").unwrap(), NOTE.replace("Old *title*", "C#"));
    }

    #[test]
    fn a_body_replaces_what_follows_the_title() {
        assert_eq!(
            with_body(NOTE, "\n\nAll new.\n\n- one\n- two\n\n").unwrap(),
            "---\n# why\ntask:\n    status: {kind: todo}\n---\n\n# Old *title*\n\nAll new.\n\n- one\n- two\n",
        );
        assert_eq!(with_body(NOTE, " \n").unwrap(), "---\n# why\ntask:\n    status: {kind: todo}\n---\n\n# Old *title*\n");
        assert_eq!(
            with_body("---\ntask: {}\n---\n\nBefore.\n\nOld\n===\nBody\n", "New.").unwrap(),
            "---\ntask: {}\n---\n\nBefore.\n\nOld\n===\n\nNew.\n",
        );
        // Without a title, everything after the frontmatter is the body.
        assert_eq!(with_body("---\ntask: {}\n---\n\nOld.\n", "New.").unwrap(), "---\ntask: {}\n---\n\nNew.\n");
        assert_eq!(with_body("---\ntask: {}\n---\n\n#\n\nOld.\n", "New.").unwrap(), "---\ntask: {}\n---\n\nNew.\n");
        assert_eq!(with_body("Old.\n", "New.").unwrap(), "New.\n");
        // Lower headings and indented first lines are the body's own.
        assert_eq!(with_body("# T\n", "## Part\n\nText.").unwrap(), "# T\n\n## Part\n\nText.\n");
        assert_eq!(with_body("# T\n", "    code\n").unwrap(), "# T\n\n    code\n");
    }

    #[test]
    fn a_body_that_would_become_the_title_is_refused() {
        let refused = with_body("---\ntask: {}\n---\n\nOld.\n", "# Heading\n\nText.").unwrap_err();
        assert!(refused.starts_with("That body would change the task's title"));
        // Under a title, a level-1 heading in the body is only the second one.
        assert_eq!(with_body("# T\n\nOld.\n", "# Heading\n").unwrap(), "# T\n\n# Heading\n");
    }

    /// A note with neither frontmatter nor a title is all body, so a body opening with a fence
    /// would begin the note with one: the listing would read a `task:` block no check was made of.
    #[test]
    fn a_body_that_would_become_frontmatter_is_refused() {
        for note in ["Old.\n", "", "#\n\nOld.\n"] {
            for body in ["---\ntask:\n    status: {kind: done}\n---\n\nText", "--- \ntags: [a]\n---\n"] {
                let refused = with_body(note, body).expect_err(&format!("{note:?} took {body:?}"));
                assert!(refused.contains("frontmatter"), "{refused}");
            }
        }
        // Below frontmatter or a title, the same lines are only body.
        assert!(with_body("# T\n", "---\ntags: [a]\n---\n").is_ok());
        assert!(with_body("---\ntask: {}\n---\n", "---\ntags: [a]\n---\n").is_ok());
    }
}
