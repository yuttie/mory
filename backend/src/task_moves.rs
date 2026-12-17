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
}
