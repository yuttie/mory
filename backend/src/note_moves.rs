//! Where a note goes in the note tree: the renames that make it a child of another note, put it
//! in a folder, or make it a top-level one, and those that give a file another name where it
//! stands. The web app's Move and Rename and the `move_note` and `rename_note` tools ask this, so
//! a move or a rename is the same whichever asks for it.
//!
//! A note's place in the note tree is its path. A Markdown file covers the directory named as it
//! is without its extension, and the files in that directory are drawn under it
//! (`frontend/src/path-forest.ts`), so a note goes under another by being renamed into the
//! directory that one covers, and the files in its own directory go with it. A directory no note
//! covers is drawn as a folder, and a note goes into one the same way, whether or not anything is
//! in it yet: Git keeps no empty directory, so a new folder is made by the first file put in it.

use std::collections::BTreeSet;

use crate::tasks::TASKS_DIR;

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

/// The folder a move into `folder` puts a note in, without white space or a slash at either end:
/// `""` for the top level. One of the application's own directories is refused, as is a path no
/// folder has, and one holding a backslash (`separator`).
fn folder_of(folder: &str) -> Result<&str, Refused> {
    let folder = folder.trim().trim_matches('/');
    if folder.is_empty() {
        return Ok(folder);
    }
    if folder.split('/').any(|segment| segment.is_empty() || segment == "." || segment == "..") {
        return Err(Refused(format!("{folder} is no folder's path.")));
    }
    separator(folder)?;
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

/// Why a name or a folder a file is given is refused for a backslash, if it is: Git for Windows,
/// and so a checkout there, reads one as a separator, which would put the file elsewhere than
/// where moried and the web app have it. A file already named so is moved or renamed away all the
/// same, since only the name or the folder it is given is asked.
fn separator(given: &str) -> Result<(), Refused> {
    if !given.contains('\\') {
        return Ok(());
    }
    Err(Refused(format!(
        "\"{given}\" holds a backslash, which Git for Windows reads as a separator between \
         folders. Use another character, or a slash to put a file in a folder.",
    )))
}

/// The path the name `name` gives the file at `path` where it stands: in the directory it is in.
/// A name holding a slash is refused, since that would put the file elsewhere, which a move does,
/// as is one holding a backslash (`separator`).
pub fn renamed(path: &str, name: &str) -> Result<String, Refused> {
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." {
        return Err(Refused(format!("{name:?} is no file's name.")));
    }
    if name.contains('/') {
        return Err(Refused(format!(
            "A name holds no slash, as {name:?} does: a rename gives a file another name where it \
             stands. To put it elsewhere, move it.",
        )));
    }
    separator(name)?;
    Ok(match path.rfind('/') {
        Some(slash) => format!("{}/{name}", &path[..slash]),
        None => name.to_owned(),
    })
}

/// The renames that give the file at `path` the name `name` where it stands, among `files`, the
/// paths HEAD holds: its own first, then, for a note of the note tree, one for each file in the
/// directory it covers, which takes the new name with it, so what is under the note stays under
/// it, in the one commit the rename is. Empty for a file already named so, and `None` when there
/// is no file at `path`.
///
/// A task's subtasks are in the directory named by its UUID, which a rename keeps
/// (`task_moves::keeping`), so a task is renamed alone, in the readable name before its UUID; so
/// is a file of the application's other directories, whose files are drawn under none. What is
/// at the paths the files go to is looked at only as `relocate` looks: making the renames refuses
/// a file or a directory already there, as any rename does.
pub fn rename(
    files: &BTreeSet<String>,
    path: &str,
    name: &str,
) -> Result<Option<Vec<(String, String)>>, Refused> {
    if !files.contains(path) {
        return Ok(None);
    }
    let new_path = renamed(path, name)?;
    if new_path == path {
        return Ok(Some(Vec::new()));
    }
    // A name beginning with a dot leaves a file out of the note tree, as `is_hidden` says, with
    // the files under it, which no move reaches there; and a file out of it is renamed alone. So a
    // rename into the tree or out of it would leave what is under a note where nothing draws it,
    // as a move into a folder of the application's, which is refused, would.
    match (is_hidden(path), is_hidden(&new_path)) {
        (false, true) => {
            return Err(Refused(format!(
                "A name beginning with a dot leaves {new_path} out of the note tree, as the \
                 application's own directories are, with what is under it. Give it a name without \
                 one.",
            )));
        },
        (true, false) => {
            return Err(Refused(format!(
                "{path} is out of the note tree, as a name beginning with a dot is, and a rename \
                 does not bring it in, nor what is under it. Do that with Git.",
            )));
        },
        _ => {},
    }
    if path.starts_with(TASKS_DIR) {
        crate::task_moves::keeping(files, path, &new_path)?;
        crate::task_moves::named(&new_path)?;
        return Ok(Some(vec![(path.to_owned(), new_path)]));
    }
    if is_hidden(path) {
        return Ok(Some(vec![(path.to_owned(), new_path)]));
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
    // A file at `new_path` is left to making the renames to refuse, as the file there: it covers
    // the directory the files under this one would go to as well, and would be named below as
    // having that one for what is under it, which says nothing of the file in the way.
    if files.contains(new_path) {
        return Ok(renames);
    }
    let rival_for = |directory: &str| {
        files.iter().find(|file| file.as_str() != path && cover_of(file).as_deref() == Some(directory))
    };
    let holds = |directory: &str| files.iter().any(|file| file.starts_with(&format!("{directory}/")));
    // A rename to another extension can make a note of a file, or a file of a note, as a move,
    // which keeps the name, never does: what is under it changes with that.
    let (old_directory, new_directory) = match (cover_of(path), cover_of(new_path)) {
        (Some(old_directory), Some(new_directory)) => (old_directory, new_directory),
        // The files under the note would be left in a folder, under nothing, unless another file
        // covers it too.
        (Some(old_directory), None) => {
            if holds(&old_directory) && rival_for(&old_directory).is_none() {
                return Err(Refused(format!(
                    "{path} has files under it, in {old_directory}/, and as {new_path} it is no \
                     note, so they would be left in a folder. Move them elsewhere first.",
                )));
            }
            return Ok(renames);
        },
        // The new note would take the files in a folder already there for its own, as below.
        (None, Some(new_directory)) => {
            if holds(&new_directory) {
                return Err(Refused(format!("There is already a directory at {new_directory}.")));
            }
            return Ok(renames);
        },
        (None, None) => return Ok(renames),
    };
    // Another Markdown extension, `.markdown` for `.md`, covers the same directory: what is in it
    // stays there, under the file, and the commit says nothing of it.
    if old_directory == new_directory {
        return Ok(renames);
    }
    let old_prefix = format!("{old_directory}/");
    let new_prefix = format!("{new_directory}/");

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

/// The message of the commit that makes `renames`, a move or a rename as `verb` says: the first,
/// which is the file moved or renamed, and below it the files that went with it, so the log says
/// what the one commit did.
pub fn message(verb: &str, renames: &[(String, String)]) -> String {
    let Some(((from, to), rest)) = renames.split_first() else {
        return String::new();
    };
    let mut message = format!("{verb} {} to {}", from, to);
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
    fn a_rename_takes_what_is_under_the_note_along_where_it_stands() {
        assert_eq!(
            rename(&notes(), "projects/plan.md", "scheme.md").unwrap(),
            renames(&[
                ("projects/plan.md", "projects/scheme.md"),
                ("projects/plan/figure.png", "projects/scheme/figure.png"),
                ("projects/plan/step.md", "projects/scheme/step.md"),
                ("projects/plan/step/detail.md", "projects/scheme/step/detail.md"),
            ]),
        );
        assert_eq!(rename(&notes(), "ideas.md", " thoughts.md ").unwrap(), renames(&[("ideas.md", "thoughts.md")]));
        assert_eq!(rename(&notes(), "ideas.md", "ideas.md").unwrap(), renames(&[]));
        assert_eq!(rename(&notes(), "absent.md", "b.md").unwrap(), None);
        // Nor into a directory already there, which it would take for its own.
        assert_eq!(refused(rename(&notes(), "ideas.md", "stray.md")), "There is already a directory at stray.");
    }

    /// A rename to another extension can make a note of a file, or a file of a note, and what the
    /// note tree draws under it changes with that as surely as with another name.
    #[test]
    fn a_rename_to_another_kind_of_file_takes_nothing_from_a_note_nor_gives_it_a_folder() {
        // Made a file that covers nothing, a note would leave what is under it in a folder.
        assert!(refused(rename(&notes(), "projects/plan.md", "plan.txt")).contains("projects/plan/"));
        refused(rename(&notes(), "projects/plan.md", "scheme.txt"));
        // Made a note where there is a folder, a file would take what is in it for its own.
        let mut held = notes();
        held.insert("loose.txt".to_owned());
        assert_eq!(refused(rename(&held, "loose.txt", "stray.md")), "There is already a directory at stray.");
        // With nothing under either, a file is made a note, or a note a file, as any rename is.
        assert_eq!(rename(&held, "ideas.md", "ideas.txt").unwrap(), renames(&[("ideas.md", "ideas.txt")]));
        assert_eq!(rename(&held, "loose.txt", "loose.md").unwrap(), renames(&[("loose.txt", "loose.md")]));
        // Where another note covers the directory too, nothing is left behind: that is how one of
        // the two is mended.
        let two = files(&["a.md", "a.markdown", "a/x.md"]);
        assert_eq!(rename(&two, "a.markdown", "a.txt").unwrap(), renames(&[("a.markdown", "a.txt")]));
        // Another Markdown extension covers the same directory, so what is under it stays where it
        // is, and is not said to be renamed.
        for name in ["plan.markdown", "plan.MD"] {
            assert_eq!(
                rename(&notes(), "projects/plan.md", name).unwrap(),
                renames(&[("projects/plan.md", &format!("projects/{name}"))]),
            );
        }
    }

    /// A name beginning with a dot leaves a file out of the note tree, as the application's own
    /// directories are, and the notes under it with it, which no move reaches: renamed back, the
    /// file would be a note again and they would be left where they were.
    #[test]
    fn a_rename_keeps_a_file_in_the_note_tree_or_out_of_it() {
        assert!(refused(rename(&notes(), "projects/plan.md", ".plan.md")).contains("dot"));
        // Not even into a directory of the application's where there is none yet.
        refused(rename(&files(&["ideas.md", "ideas/task.md"]), "ideas.md", ".tasks.md"));
        let hidden = files(&["notes/.draft.md", "notes/.draft/x.md", ".mory/tasks.yaml"]);
        refused(rename(&hidden, "notes/.draft.md", "draft.md"));
        // Within the application's directories, a dot is a name as any other.
        assert_eq!(
            rename(&hidden, ".mory/tasks.yaml", ".tasks.yaml").unwrap(),
            renames(&[(".mory/tasks.yaml", ".mory/.tasks.yaml")]),
        );
    }

    #[test]
    fn a_rename_changes_only_the_name() {
        assert!(refused(rename(&notes(), "ideas.md", "archive/ideas.md")).contains("move it"));
        for name in ["", " ", ".", ".."] {
            refused(rename(&notes(), "ideas.md", name));
        }
        assert_eq!(renamed("a/b/c.md", "d.txt"), Ok("a/b/d.txt".to_owned()));
        assert_eq!(renamed("c.md", "d.md"), Ok("d.md".to_owned()));
    }

    #[test]
    fn a_task_and_a_file_of_the_application_are_renamed_alone() {
        let a = "00000001-0000-4000-8000-000000000000";
        let b = "00000002-0000-4000-8000-000000000000";
        let held = files(&[
            &format!(".tasks/{a}.md"),
            &format!(".tasks/{a}/{b}.md"),
            ".tasks/misnamed.md",
            ".events/standup.md",
            ".events/standup/notes.md",
        ]);
        assert_eq!(
            rename(&held, &format!(".tasks/{a}.md"), &format!("plan-{a}.md")).unwrap(),
            Some(vec![(format!(".tasks/{a}.md"), format!(".tasks/plan-{a}.md"))]),
        );
        assert!(refused(rename(&held, &format!(".tasks/{a}.md"), &format!("{b}.md"))).contains(a));
        // Its UUID spelt otherwise names another directory, which would leave its subtasks behind.
        let lettered = "0000000a-0000-4000-8000-00000000000a";
        let with_subtask = files(&[&format!(".tasks/{lettered}.md"), &format!(".tasks/{lettered}/{b}.md")]);
        refused(rename(&with_subtask, &format!(".tasks/{lettered}.md"), &format!("{}.md", lettered.to_uppercase())));
        refused(rename(&with_subtask, &format!(".tasks/{lettered}.md"), &format!("{lettered}.markdown")));
        // A file there named outside the convention is mended so.
        assert_eq!(
            rename(&held, ".tasks/misnamed.md", &format!("misnamed-{b}.md")).unwrap(),
            Some(vec![(".tasks/misnamed.md".to_owned(), format!(".tasks/misnamed-{b}.md"))]),
        );
        assert_eq!(
            rename(&held, ".events/standup.md", "daily.md").unwrap(),
            renames(&[(".events/standup.md", ".events/daily.md")]),
        );
    }

    #[test]
    fn the_message_names_the_note_and_then_what_went_with_it() {
        let one = renames(&[("a.md", "b/a.md")]).unwrap();
        assert_eq!(message("Move", &one), "Move a.md to b/a.md");

        let several = renames(&[
            ("a.md", "b/a.md"),
            ("a/x.md", "b/a/x.md"),
            ("a/y.png", "b/a/y.png"),
        ]).unwrap();
        assert_eq!(
            message("Move", &several),
            "Move a.md to b/a.md\n\nWith it:\n\n- a/x.md to b/a/x.md\n- a/y.png to b/a/y.png\n",
        );
    }
}
