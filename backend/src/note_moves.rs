//! Where a note goes in the note tree: the renames that make it a child of another note, put it
//! in a folder, or make it a top-level one. The web app's Move and the `move_note` tool both ask
//! this, so a move is the same whichever asks for it.
//!
//! A note's place in the note tree is its path. A Markdown file covers the directory named as it
//! is without its extension, and the files in that directory are drawn under it
//! (`frontend/src/path-forest.ts`), so a note goes under another by being renamed into the
//! directory that one covers, and the files in its own directory go with it. A directory no note
//! covers is drawn as a folder, and a note goes into one the same way, whether or not anything is
//! in it yet: Git keeps no empty directory, so a new folder is made by the first file put in it.

use std::collections::BTreeSet;

/// Why a move is not made, as the reader is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// A path with its last extension removed, as `stripExtension` in `frontend/src/path-forest.ts`
/// removes it: a dotfile without one (`.gitignore`) is left alone.
fn strip_extension(path: &str) -> &str {
    let name_start = path.rfind('/').map_or(0, |slash| slash + 1);
    match path.rfind('.') {
        Some(dot) if dot > name_start => &path[..dot],
        _ => path,
    }
}

/// Whether the path is in one of the application's own directories -- `.tasks/`, `.mory/`,
/// `.events/` -- which the note tree leaves out, as `isHiddenPath` in
/// `frontend/src/note-forest.ts` does.
fn is_hidden(path: &str) -> bool {
    path.split('/').any(|segment| segment.starts_with('.'))
}

/// The directory whose files the note tree draws under `path`, for a file that has one: only a
/// Markdown file covers a directory, so `photo.jpg` does not take `photo/`.
fn cover_of(path: &str) -> Option<&str> {
    (crate::guess_mime_from_path(path) == "text/markdown").then(|| strip_extension(path))
}

fn name_of(path: &str) -> &str {
    path.rfind('/').map_or(path, |slash| &path[slash + 1..])
}

/// Where a move puts a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination<'a> {
    /// Under the note at this path: in the directory it covers.
    Under(&'a str),
    /// In this folder, whether a note covers it or not and whether anything is in it yet, or at
    /// the top level for `""`.
    Into(&'a str),
}

/// The folder a move into `folder` puts a note in, without a slash at either end: `""` for the
/// top level. One of the application's own directories is refused, as is a path no folder has.
fn folder_of(folder: &str) -> Result<&str, Refused> {
    let folder = folder.trim_matches('/');
    if folder.is_empty() {
        return Ok(folder);
    }
    if folder.split('/').any(|segment| segment.is_empty() || segment == "." || segment == "..") {
        return Err(Refused(format!("{folder} is no folder's path.")));
    }
    if is_hidden(folder) {
        return Err(Refused(format!(
            "{folder} is not in the note tree: the application's own directories are laid out as \
             their readers need.",
        )));
    }
    Ok(folder)
}

/// The renames that put the note at `path` where `destination` says, among `files`, the paths
/// HEAD holds: its own first, then one for each file in the directory it covers. The note keeps
/// its file name. Empty for a note already there.
///
/// `None` when there is no file at `path`. What is at the paths the files go to is not looked at
/// here: making the renames refuses a file or a directory already there, as any rename does. What
/// is refused here is what would be made and then drawn as nobody asked: a note under itself, or
/// files taken from, or given to, a note they were not under.
pub fn plan(
    files: &BTreeSet<String>,
    path: &str,
    destination: Destination,
) -> Result<Option<Vec<(String, String)>>, Refused> {
    if !files.contains(path) {
        return Ok(None);
    }
    if is_hidden(path) {
        return Err(Refused(format!(
            "{path} is not in the note tree: the application's own directories are laid out as \
             their readers need.",
        )));
    }
    let directory = match destination {
        Destination::Under(parent) => {
            if !files.contains(parent) {
                return Err(Refused(format!("There is no note at {parent} to move it under.")));
            }
            let Some(directory) = cover_of(parent).filter(|_| !is_hidden(parent)) else {
                return Err(Refused(format!("{parent} cannot have a note under it.")));
            };
            directory
        },
        Destination::Into(folder) => folder_of(folder)?,
    };
    let new_path = match directory {
        "" => name_of(path).to_owned(),
        directory => format!("{directory}/{}", name_of(path)),
    };
    if new_path == path {
        return Ok(Some(Vec::new()));
    }

    if let Some(own) = cover_of(path) {
        if directory == own || directory.starts_with(&format!("{own}/")) {
            return Err(Refused("A note cannot be moved under itself or a note under it.".to_owned()));
        }
    }
    let cover = |file: &str| cover_of(file).map(str::to_owned);
    relocate(files, path, &new_path, &cover).map(Some)
}

/// The renames that take the file at `path` to `new_path` with the files in the directory it
/// covers, as `cover_of` says which directory a file's children are in: its own first, then one
/// for each file there. The rule the note tree and the task tree share, each with its own
/// `cover_of`, so a note and a task move alike.
///
/// What is at the paths the files go to is not looked at here: making the renames refuses a file
/// or a directory already there, as any rename does. What is refused here is what would be made
/// and then drawn as nobody asked: files taken from, or given to, a file they were not under.
pub(crate) fn relocate(
    files: &BTreeSet<String>,
    path: &str,
    new_path: &str,
    cover_of: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<(String, String)>, Refused> {
    let mut renames = vec![(path.to_owned(), new_path.to_owned())];
    let (Some(old_directory), Some(new_directory)) = (cover_of(path), cover_of(new_path)) else {
        return Ok(renames);
    };
    let old_prefix = format!("{old_directory}/");
    let new_prefix = format!("{new_directory}/");
    let rival_for = |directory: &str| {
        files.iter().find(|file| file.as_str() != path && cover_of(file).as_deref() == Some(directory))
    };

    let carried: Vec<&String> = files.iter().filter(|file| file.starts_with(&old_prefix)).collect();
    if !carried.is_empty() {
        // Two files may cover one directory, `a.md` and `a.markdown`, or a task's file under two
        // names, and the tree draws its files under whichever its listing holds first, which is
        // not the same in every browser. Taking them along could take them from the other, and
        // leaving them could leave this one's behind.
        if let Some(rival) = rival_for(&old_directory) {
            return Err(Refused(format!(
                "{rival} has {old_directory} for what is under it too, so which of the two the \
                 files there are under is not known. Rename one of them first.",
            )));
        }
        // Nor into a directory another file covers already, for the same reason.
        if let Some(rival) = rival_for(&new_directory) {
            return Err(Refused(format!(
                "{rival} already has {new_directory} for what is under it.",
            )));
        }
    }
    // A directory already where the file's own would go: nothing would be overwritten, but it
    // would take the files in it for its own, and moving it back would carry them off with it.
    // What the move itself takes away does not count: a note moved up out of a directory holding
    // nothing but itself leaves it to the files it brings.
    let leaves = |file: &str| file == path || file.starts_with(&old_prefix);
    if files.iter().any(|file| file.starts_with(&new_prefix) && !leaves(file)) {
        return Err(Refused(format!("There is already a directory at {new_directory}.")));
    }

    renames.extend(carried.into_iter().map(|file| {
        (file.clone(), format!("{new_directory}{}", &file[old_directory.len()..]))
    }));
    Ok(renames)
}

/// The message of the commit that makes `renames`: the first, which is the note moved, and below
/// it the files that went with it, so the log says what the one commit did.
pub fn message(renames: &[(String, String)]) -> String {
    let Some(((from, to), rest)) = renames.split_first() else {
        return String::new();
    };
    let mut message = format!("Move {} to {}", from, to);
    if !rest.is_empty() {
        message.push_str("\n\nWith it:\n");
        for (from, to) in rest {
            message.push_str(&format!("\n- {} to {}", from, to));
        }
        message.push('\n');
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;
    use Destination::{Into, Under};

    const TOP: Destination = Into("");

    fn files(paths: &[&str]) -> BTreeSet<String> {
        paths.iter().map(|path| (*path).to_owned()).collect()
    }

    fn renames(pairs: &[(&str, &str)]) -> Option<Vec<(String, String)>> {
        Some(pairs.iter().map(|(from, to)| ((*from).to_owned(), (*to).to_owned())).collect())
    }

    fn notes() -> BTreeSet<String> {
        files(&[
            "projects.md",
            "projects/plan.md",
            "projects/plan/step.md",
            "projects/plan/step/detail.md",
            "projects/plan/figure.png",
            "projects/planning.md",
            "ideas.md",
            "archive.md",
            "archive/ideas.md",
            "stray/note.md",
            ".mory/tasks.yaml",
        ])
    }

    fn refused(result: Result<Option<Vec<(String, String)>>, Refused>) -> String {
        result.expect_err("the move should be refused").0
    }

    #[test]
    fn a_note_takes_everything_under_it_along() {
        assert_eq!(
            plan(&notes(), "projects/plan.md", Under("ideas.md")).unwrap(),
            renames(&[
                ("projects/plan.md", "ideas/plan.md"),
                ("projects/plan/figure.png", "ideas/plan/figure.png"),
                ("projects/plan/step.md", "ideas/plan/step.md"),
                ("projects/plan/step/detail.md", "ideas/plan/step/detail.md"),
            ]),
        );
    }

    #[test]
    fn a_note_moves_to_the_top_level() {
        assert_eq!(
            plan(&notes(), "projects/plan/step.md", TOP).unwrap(),
            renames(&[
                ("projects/plan/step.md", "step.md"),
                ("projects/plan/step/detail.md", "step/detail.md"),
            ]),
        );
    }

    #[test]
    fn a_note_with_a_like_name_stays_where_it_is() {
        let planned = plan(&notes(), "projects/plan.md", TOP).unwrap().unwrap();
        assert!(planned.iter().all(|(from, _)| !from.starts_with("projects/planning")));
        assert_eq!(planned.len(), 4);
    }

    #[test]
    fn a_note_already_there_moves_nowhere() {
        assert_eq!(plan(&notes(), "projects/plan.md", Under("projects.md")).unwrap(), renames(&[]));
        assert_eq!(plan(&notes(), "ideas.md", TOP).unwrap(), renames(&[]));
    }

    #[test]
    fn a_file_that_is_not_there_is_not_found() {
        assert_eq!(plan(&notes(), "absent.md", TOP).unwrap(), None);
        assert_eq!(plan(&notes(), "projects", TOP).unwrap(), None);
    }

    #[test]
    fn a_note_does_not_go_under_itself() {
        refused(plan(&notes(), "projects/plan.md", Under("projects/plan.md")));
        refused(plan(&notes(), "projects/plan.md", Under("projects/plan/step/detail.md")));
    }

    #[test]
    fn a_parent_must_be_a_note_of_the_tree() {
        refused(plan(&notes(), "ideas.md", Under(".mory/tasks.yaml")));
        refused(plan(&notes(), "ideas.md", Under("projects/plan/figure.png")));
        assert_eq!(
            refused(plan(&notes(), "ideas.md", Under("absent.md"))),
            "There is no note at absent.md to move it under.",
        );
    }

    #[test]
    fn a_file_of_the_application_is_not_moved() {
        refused(plan(&notes(), ".mory/tasks.yaml", Under("ideas.md")));
    }

    #[test]
    fn a_note_goes_into_a_folder_whether_or_not_one_is_there() {
        // One no note covers, with a note in it already.
        assert_eq!(
            plan(&notes(), "ideas.md", Into("stray")).unwrap(),
            renames(&[("ideas.md", "stray/ideas.md")]),
        );
        // One nothing is in yet, which the move makes, and the notes under it go too.
        assert_eq!(
            plan(&notes(), "projects/plan/step.md", Into("/archive/2026/")).unwrap(),
            renames(&[
                ("projects/plan/step.md", "archive/2026/step.md"),
                ("projects/plan/step/detail.md", "archive/2026/step/detail.md"),
            ]),
        );
        // One a note covers, as under that note.
        assert_eq!(
            plan(&notes(), "ideas.md", Into("projects")).unwrap(),
            plan(&notes(), "ideas.md", Under("projects.md")).unwrap(),
        );
        assert_eq!(plan(&notes(), "stray/note.md", Into("stray")).unwrap(), renames(&[]));
    }

    #[test]
    fn a_folder_is_one_of_the_note_tree() {
        assert_eq!(refused(plan(&notes(), "ideas.md", Into("a//b"))), "a//b is no folder's path.");
        refused(plan(&notes(), "ideas.md", Into("../outside")));
        refused(plan(&notes(), "ideas.md", Into(".events")));
        refused(plan(&notes(), "ideas.md", Into("archive/.hidden")));
        // Nor the folder the note itself covers, nor one under it.
        refused(plan(&notes(), "projects/plan.md", Into("projects/plan")));
        refused(plan(&notes(), "projects/plan.md", Into("projects/plan/step/new")));
        assert_eq!(
            plan(&notes(), "projects/plan.md", Into("projects/planned")).unwrap().unwrap()[0],
            ("projects/plan.md".to_owned(), "projects/planned/plan.md".to_owned()),
        );
    }

    #[test]
    fn a_file_that_covers_nothing_moves_alone() {
        let mut held = notes();
        held.insert("ideas/plan.png".to_owned());
        held.insert("ideas/plan/x.md".to_owned());
        assert_eq!(
            plan(&held, "ideas/plan.png", Under("archive.md")).unwrap(),
            renames(&[("ideas/plan.png", "archive/plan.png")]),
        );
    }

    #[test]
    fn a_directory_already_there_is_not_taken_over() {
        let mut held = notes();
        held.insert("deep/stray.md".to_owned());
        assert_eq!(
            refused(plan(&held, "deep/stray.md", TOP)),
            "There is already a directory at stray.",
        );
    }

    #[test]
    fn a_note_may_take_the_directory_it_leaves() {
        let held = files(&["t/t.md", "t/t/x.md"]);
        assert_eq!(
            plan(&held, "t/t.md", TOP).unwrap(),
            renames(&[("t/t.md", "t.md"), ("t/t/x.md", "t/x.md")]),
        );
    }

    #[test]
    fn files_two_notes_cover_are_not_taken_from_either() {
        let held = files(&["a.md", "a.markdown", "a/x.md", "b.md", "c.md", "c/a.markdown"]);
        refused(plan(&held, "a.md", Under("b.md")));
        refused(plan(&held, "a.markdown", Under("b.md")));
        // With nothing under them, each moves alone.
        let bare = files(&["a.md", "a.markdown", "b.md"]);
        assert_eq!(plan(&bare, "a.md", Under("b.md")).unwrap(), renames(&[("a.md", "b/a.md")]));
        // Nor are files brought to a directory another note covers.
        let held = files(&["a.md", "a/x.md", "c.md", "c/a.markdown"]);
        assert_eq!(
            refused(plan(&held, "a.md", Under("c.md"))),
            "c/a.markdown already has c/a for what is under it.",
        );
    }

    #[test]
    fn the_message_names_the_note_and_then_what_went_with_it() {
        let one = renames(&[("a.md", "b/a.md")]).unwrap();
        assert_eq!(message(&one), "Move a.md to b/a.md");

        let several = renames(&[
            ("a.md", "b/a.md"),
            ("a/x.md", "b/a/x.md"),
            ("a/y.png", "b/a/y.png"),
        ]).unwrap();
        assert_eq!(
            message(&several),
            "Move a.md to b/a.md\n\nWith it:\n\n- a/x.md to b/a/x.md\n- a/y.png to b/a/y.png\n",
        );
    }
}
