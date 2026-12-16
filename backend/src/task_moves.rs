//! Where a task goes in the task tree: the renames that put it under another task, or at the top.
//! The web app's task tree and the `move_task` tool both ask this, so a move is the same whichever
//! asks for it.
//!
//! A task's place is its path (`frontend/src/task-forest.ts`): its subtasks are in the directory
//! beside its file named by its UUID alone, whatever readable name its file carries, so a task
//! goes under another by being renamed into that one's directory, and its own directory goes with
//! it. The rule is the note tree's with another directory, so the plan is `note_moves::relocate`.

use std::collections::BTreeSet;

use crate::note_moves::{relocate, Refused};
use crate::tasks::{in_task_tree, uuid_of, TASKS_DIR};

/// The directory a task's subtasks are in: the one beside its file named by its UUID. `None` for
/// a path outside the task tree.
fn directory_of(path: &str) -> Option<String> {
    let id = uuid_of(path)?;
    let (directory, _) = path.rsplit_once('/')?;
    Some(format!("{directory}/{id}"))
}

/// The renames that make the task at `path` a subtask of the task at `parent`, or a task at the
/// top of the tree for `None`, among `files`, the paths HEAD holds: its own first, then one for
/// each file in its directory. The task keeps its file name, and its readable name with it.
/// Empty for a task already there, and `None` when there is no file at `path`.
pub fn plan(
    files: &BTreeSet<String>,
    path: &str,
    parent: Option<&str>,
) -> Result<Option<Vec<(String, String)>>, Refused> {
    if !files.contains(path) {
        return Ok(None);
    }
    let Some(old_directory) = directory_of(path) else {
        return Err(Refused(format!(
            "{path} is not in the task tree: a task's file is under .tasks/ and its name ends \
             with a UUIDv4.",
        )));
    };
    let name = path.rsplit('/').next().unwrap_or(path);
    let new_path = match parent {
        None => format!("{TASKS_DIR}{name}"),
        Some(parent) => {
            if !files.contains(parent) {
                return Err(Refused(format!("There is no task at {parent} to move it under.")));
            }
            if !in_task_tree(parent) {
                return Err(Refused(format!("{parent} is not in the task tree.")));
            }
            if parent == path || parent.starts_with(&format!("{old_directory}/")) {
                return Err(Refused(
                    "A task cannot be moved under itself or one of its own subtasks.".to_owned(),
                ));
            }
            let Some(directory) = directory_of(parent) else {
                return Err(Refused(format!("{parent} is not in the task tree.")));
            };
            format!("{directory}/{name}")
        },
    };
    if new_path == path {
        return Ok(Some(Vec::new()));
    }
    relocate(files, path, &new_path, &directory_of).map(Some)
}

/// Whether the task at `path` can be deleted, among `files`, the paths HEAD holds: `false` when
/// there is no file at `path`, and refused while anything is in its directory.
///
/// Its subtasks live there, and deleting its file leaves them behind: they would be drawn at the
/// top of the tree, with nothing to say what they were part of. The web app's task views and the
/// `delete_task` tool both ask here, so neither can leave a task's subtasks without it.
pub fn removal(files: &BTreeSet<String>, path: &str) -> Result<bool, Refused> {
    if !files.contains(path) {
        return Ok(false);
    }
    let Some(directory) = directory_of(path) else {
        return Err(Refused(format!(
            "{path} is not in the task tree: a task's file is under .tasks/ and its name ends \
             with a UUIDv4.",
        )));
    };
    let prefix = format!("{directory}/");
    let mut under = files.range(prefix.clone()..).take_while(|file| file.starts_with(&prefix)).peekable();
    if under.peek().is_none() {
        return Ok(true);
    }
    Err(Refused(if under.any(|file| in_task_tree(file)) {
        "It has subtasks. Delete them, or move them elsewhere, first.".to_owned()
    }
    else {
        format!("It has files under it, in {prefix}. Delete them, or move them elsewhere, first.")
    }))
}

/// Why no task is made at `path`, if none is, among `files`, the paths there are as it is made:
/// one under another task is made only while that task is there, as a move puts a task only under
/// one that is (`plan`). The new tasks the web app and `create_task` make are held to this, in
/// `models::commit_new_files`, under the lock the commit is made under.
///
/// A subtask's directory is named by its parent's UUID, and is the parent's only while a file of
/// that UUID stands beside it. Made under a task deleted or moved since -- from the web app's
/// editor for a new subtask, left open meanwhile -- it would be drawn at the top of the tree with
/// nothing to say what it was part of, which deleting a task with subtasks is refused for.
pub fn making(files: &BTreeSet<String>, path: &str) -> Result<(), Refused> {
    if !in_task_tree(path) {
        return Ok(());
    }
    let Some((directory, _)) = path.rsplit_once('/') else {
        return Ok(());
    };
    // At the top of the tree, `.tasks/<uuid>.md`, the directory names no parent.
    let Some((parent, id)) = directory.rsplit_once('/') else {
        return Ok(());
    };
    let beside = format!("{parent}/");
    let there = files
        .range(beside.clone()..)
        .take_while(|file| file.starts_with(&beside))
        .any(|file| directory_of(file).as_deref() == Some(directory));
    if there {
        return Ok(());
    }
    Err(Refused(format!(
        "{path:?} would be a subtask of the task {id}, which is not there: no task in {beside} \
         ends with that UUID. It may have been deleted or moved since. Nothing was written. Make \
         it at the top of the task tree, or under a task that is there.",
    )))
}

/// Why the file at `from` is not renamed to `to`, if it is not, among `files`, the paths HEAD
/// holds: what a rename may not do to the task tree, which the web app's note view and the
/// `rename_note` tool both ask through `models::commit_rename`.
///
/// It brings nothing in from outside (`entering`), gives no task another UUID (`keeping`), and
/// leaves nothing behind. A task's subtasks, and any file kept with it, are in the directory
/// beside its file named by its UUID, so a rename that takes the task from beside that directory
/// -- out of the tree, or to another directory in it -- leaves them with nothing to say what they
/// were part of, as deleting it would (`removal`). A move takes them along (`plan`); a rename may
/// change only the readable name before the UUID, where the task stands. Where another file
/// covers the directory too, as one of two files sharing a UUID does, nothing is left behind, and
/// that is how one of them is mended: renamed out of the tree, since within it both keep the UUID.
pub fn renaming(files: &BTreeSet<String>, from: &str, to: &str) -> Result<(), Refused> {
    entering(from, to)?;
    keeping(from, to)?;
    let Some(directory) = directory_of(from) else {
        return Ok(());
    };
    if directory_of(to).as_deref() == Some(directory.as_str()) {
        return Ok(());
    }
    let prefix = format!("{directory}/");
    if !files.range(prefix.clone()..).next().is_some_and(|file| file.starts_with(&prefix)) {
        return Ok(());
    }
    // A file that covers the directory is beside it, in the directory `from` is in.
    let beside = format!("{}/", from.rsplit_once('/').map_or("", |(parent, _)| parent));
    let covered = files
        .range(beside.clone()..)
        .take_while(|file| file.starts_with(&beside))
        .any(|file| file != from && directory_of(file).as_deref() == Some(directory.as_str()));
    if covered {
        return Ok(());
    }
    Err(Refused(format!(
        "{from:?} was not renamed: it is a task with files under it, in {prefix}, where its \
         subtasks are, and at {to:?} it would leave them behind with nothing to say what they \
         were part of. To put it elsewhere in the task tree, move it with them: with Change \
         Parent in the web app's task editor, or move_task. To take it out of the tree, move or \
         delete what is under it first. A rename may change only the readable name before its \
         UUID.",
    )))
}

/// Why a rename from `from` to `to` does not bring a file into the task tree, if it does not:
/// nothing is renamed into `.tasks/` from outside it. Apart from `renaming` for `rename_note`,
/// which says this before the naming rules it holds a destination there to.
///
/// A file there is read as a task, and a task is made as one, by `create_task` and the web app's
/// new task, which check every value it holds; `create_note` makes nothing there for that reason.
/// A note renamed in would be a task none of that had read. Within `.tasks/`, a file named
/// outside the convention is renamed into it: that is how one is mended.
pub fn entering(from: &str, to: &str) -> Result<(), Refused> {
    if !to.starts_with(TASKS_DIR) || from.starts_with(TASKS_DIR) {
        return Ok(());
    }
    Err(Refused(format!(
        "{from:?} was not renamed: nothing is moved into {TASKS_DIR} from outside it, as a file \
         there is read as part of the task tree, and a task is made as one, which checks what it \
         holds: with New task in the web app, or create_task. Make the task so, and copy into it \
         what it needs from {from:?}.",
    )))
}

/// Why a rename from `from` to `to` does not give a task another UUID, if it does not: within
/// `.tasks/`, a task's file name goes on ending with the UUID it has. Apart from `renaming` for
/// `rename_note`, which says this before it reads anything.
///
/// The day plans name a task by its UUID, and its subtasks are in the directory named by it, so a
/// task given another would be on none of its days, whether or not anything is under it. Nothing
/// the web app or a tool does needs one changed: a task moves with its UUID (`plan`). Two files
/// sharing a UUID, which only a file copied by hand makes, are told apart with Git, or by renaming
/// one out of the tree. A file under `.tasks/` named outside the convention has no UUID to keep,
/// and out of the tree a task is an ordinary note, which the plans do not reach anyway.
pub fn keeping(from: &str, to: &str) -> Result<(), Refused> {
    let Some(uuid) = uuid_of(from).filter(|_| to.starts_with(TASKS_DIR)) else {
        return Ok(());
    };
    if uuid_of(to).is_some_and(|kept| kept.eq_ignore_ascii_case(uuid)) {
        return Ok(());
    }
    Err(Refused(format!(
        "{from:?} was not renamed: it is a task, and under {TASKS_DIR} its file name must go on \
         ending with its UUID, {uuid}: day plans name it by that UUID, and its subtasks live in \
         the directory it names. Change only the readable name before the UUID; to put the task \
         elsewhere in the tree, use Change Parent in the web app's task editor, or move_task.",
    )))
}

/// Why a save does not make a file at `path`, where there is none, if it does not: nothing is made
/// in `.tasks/` by a save, as nothing is brought into it by a rename (`entering`). Asked by
/// `models::commit_save`, which the web app's note editor and every MCP tool that writes a note
/// save through, by `models::commit_files` for each file of an upload, and by `create_note`
/// before anything is read.
///
/// A save writes whatever it is sent, so a task it made would be one none of the checks a task is
/// made with had read. A file already there is still replaced by one: that is how a task the task
/// tools refuse to edit is mended.
pub fn saving(path: &str) -> Result<(), Refused> {
    if !path.starts_with(TASKS_DIR) {
        return Ok(());
    }
    Err(Refused(format!(
        "{path:?} was not made: a file in {TASKS_DIR} is read as part of the task tree, and a task \
         is made as one, which checks what it holds: with New task in the web app, or create_task. \
         Make the task so, and copy into it what this was to hold.",
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "00000001-0000-4000-8000-000000000000";
    const B: &str = "00000002-0000-4000-8000-000000000000";
    const C: &str = "00000003-0000-4000-8000-000000000000";
    const D: &str = "00000004-0000-4000-8000-000000000000";

    fn files(paths: &[String]) -> BTreeSet<String> {
        paths.iter().cloned().collect()
    }

    fn renames(pairs: &[(String, String)]) -> Option<Vec<(String, String)>> {
        Some(pairs.to_vec())
    }

    /// `a`, with `b` under it under a readable name, `c` under `b`, and `d` beside `a`.
    fn tasks() -> BTreeSet<String> {
        files(&[
            format!(".tasks/{A}.md"),
            format!(".tasks/{A}/report-{B}.md"),
            format!(".tasks/{A}/{B}/{C}.md"),
            format!(".tasks/{D}.md"),
            "notes.md".to_owned(),
        ])
    }

    #[test]
    fn a_task_takes_its_subtasks_along_and_keeps_its_name() {
        assert_eq!(
            plan(&tasks(), &format!(".tasks/{A}/report-{B}.md"), Some(&format!(".tasks/{D}.md"))).unwrap(),
            renames(&[
                (format!(".tasks/{A}/report-{B}.md"), format!(".tasks/{D}/report-{B}.md")),
                (format!(".tasks/{A}/{B}/{C}.md"), format!(".tasks/{D}/{B}/{C}.md")),
            ]),
        );
    }

    #[test]
    fn a_task_moves_to_the_top() {
        assert_eq!(
            plan(&tasks(), &format!(".tasks/{A}/report-{B}.md"), None).unwrap(),
            renames(&[
                (format!(".tasks/{A}/report-{B}.md"), format!(".tasks/report-{B}.md")),
                (format!(".tasks/{A}/{B}/{C}.md"), format!(".tasks/{B}/{C}.md")),
            ]),
        );
    }

    #[test]
    fn a_task_goes_under_one_with_a_readable_name_by_its_uuid() {
        assert_eq!(
            plan(&tasks(), &format!(".tasks/{D}.md"), Some(&format!(".tasks/{A}/report-{B}.md"))).unwrap(),
            renames(&[(format!(".tasks/{D}.md"), format!(".tasks/{A}/{B}/{D}.md"))]),
        );
    }

    #[test]
    fn a_task_already_there_moves_nowhere() {
        assert_eq!(
            plan(&tasks(), &format!(".tasks/{A}/report-{B}.md"), Some(&format!(".tasks/{A}.md"))).unwrap(),
            renames(&[]),
        );
        assert_eq!(plan(&tasks(), &format!(".tasks/{D}.md"), None).unwrap(), renames(&[]));
    }

    #[test]
    fn a_task_does_not_go_under_itself_or_its_subtasks() {
        let a = format!(".tasks/{A}.md");
        assert!(plan(&tasks(), &a, Some(&a)).is_err());
        assert!(plan(&tasks(), &a, Some(&format!(".tasks/{A}/report-{B}.md"))).is_err());
        assert!(plan(&tasks(), &a, Some(&format!(".tasks/{A}/{B}/{C}.md"))).is_err());
    }

    #[test]
    fn only_a_task_moves_and_only_under_a_task() {
        assert_eq!(plan(&tasks(), ".tasks/absent.md", None).unwrap(), None);
        assert!(plan(&tasks(), "notes.md", None).is_err());
        assert!(plan(&tasks(), &format!(".tasks/{D}.md"), Some("notes.md")).is_err());
        assert!(plan(&tasks(), &format!(".tasks/{D}.md"), Some(&format!(".tasks/{C}.md"))).is_err());
    }

    #[test]
    fn subtasks_two_files_of_one_uuid_cover_are_not_taken_from_either() {
        let mut held = tasks();
        held.insert(format!(".tasks/{A}/{B}.md"));
        assert!(plan(&held, &format!(".tasks/{A}/report-{B}.md"), None).is_err());
        assert!(plan(&held, &format!(".tasks/{A}/{B}.md"), None).is_err());
    }

    #[test]
    fn a_task_keeps_its_uuid_through_a_rename() {
        let uuid = "4955857d-3267-4b94-83f2-538a428970d7";
        let other = "2a997a71-0d2b-4938-b8ff-5178c28a5ad9";
        let from = format!(".tasks/report-{uuid}.md");
        assert!(keeping(&from, &format!(".tasks/final-report-{uuid}.md")).is_ok());
        assert!(keeping(&from, &format!(".tasks/{other}/report-{}.md", uuid.to_uppercase())).is_ok());
        let refused = keeping(&from, &format!(".tasks/report-{other}.md")).unwrap_err().0;
        assert!(refused.contains(&format!("ending with its UUID, {uuid}")), "{refused}");
        // Under `.tasks/` with no UUID at all, it would be out of the tree and off its days.
        assert!(keeping(&from, ".tasks/report.md").is_err());
        // Out of the tree is out of the plans' reach anyway, and a file with no UUID has none to keep.
        assert!(keeping(&from, "archive/report.md").is_ok());
        assert!(keeping(".tasks/misnamed.md", &format!(".tasks/misnamed-{other}.md")).is_ok());
        assert!(keeping("ideas.md", &format!(".tasks/ideas-{other}.md")).is_ok());
    }

    #[test]
    fn a_task_is_deleted_only_once_nothing_is_under_it() {
        let parent = ".tasks/00000001-0000-4000-8000-000000000000";
        let child = "00000002-0000-4000-8000-000000000000";
        let lone = ".tasks/report-00000003-0000-4000-8000-000000000000.md";
        let files: BTreeSet<String> = [
            format!("{parent}.md"),
            format!("{parent}/{child}.md"),
            format!("{parent}/{child}/figure.png"),
            lone.to_owned(),
            // Beside the task, not under it: its directory is named by its UUID alone.
            ".tasks/report-00000003-0000-4000-8000-000000000000/stray.md".to_owned(),
            ".tasks/readme.md".to_owned(),
            "note.md".to_owned(),
        ].into();
        assert_eq!(removal(&files, lone), Ok(true));
        assert_eq!(removal(&files, ".tasks/00000009-0000-4000-8000-000000000000.md"), Ok(false));
        let refused = |path: &str| removal(&files, path).unwrap_err().0;
        assert_eq!(refused(&format!("{parent}.md")), "It has subtasks. Delete them, or move them elsewhere, first.");
        // No subtask, but a file that would be left where nothing owns it.
        assert_eq!(
            refused(&format!("{parent}/{child}.md")),
            format!("It has files under it, in {parent}/{child}/. Delete them, or move them elsewhere, first."),
        );
        assert!(refused(".tasks/readme.md").contains("not in the task tree"));
        assert!(refused("note.md").contains("not in the task tree"));
    }
}
