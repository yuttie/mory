//! Running git, for the little moried leaves to it: packing the repository and grep.

use std::path::Path;

use tokio::process::Command;

/// The variables by which git takes another repository, or parts of one, than the one it is told of,
/// or would not write to it. `git rev-parse --local-env-vars` names most of them. It leaves out where
/// the refs and the objects are stored, and the quarantine a push is held in while its hooks run.
const ELSEWHERE: [&str; 17] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_CONFIG",
    "GIT_DIR",
    "GIT_GRAFT_FILE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    // Only a git before 2.40 has it.
    "GIT_INTERNAL_SUPER_PREFIX",
    "GIT_OBJECT_DIRECTORY",
    "GIT_OBJECT_STORAGE_FORMAT",
    "GIT_PREFIX",
    "GIT_QUARANTINE_PATH",
    "GIT_REFERENCE_BACKEND",
    "GIT_REF_STORAGE_FORMAT",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
];

/// A git to be run on the repository at `dir`, or the one whose files are checked out there, as
/// libgit2 opens either.
///
/// libgit2, which does the rest, reads none of `ELSEWHERE`, where git goes by them before the
/// directory it is run in. Git sets some for what it runs itself, such as a hook, so a moried or its
/// tests started there would read one repository and pack another. The repository is named as well,
/// since `safe.bareRepository` may forbid git to find a bare one by itself.
pub fn command(dir: impl AsRef<Path>) -> Command {
    let dir = dir.as_ref();
    let mut command = Command::new("git");
    command.arg("-C").arg(dir).arg(if dir.join(".git").exists() { "--git-dir=.git" } else { "--git-dir=." });
    for name in ELSEWHERE {
        command.env_remove(name);
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What git names beside `ELSEWHERE`. They are left, as they say how git works on a repository and
    /// not on which: a server may be given `gc.auto` so.
    const SETTINGS: [&str; 3] = ["GIT_CONFIG_COUNT", "GIT_CONFIG_PARAMETERS", "GIT_NO_REPLACE_OBJECTS"];

    #[tokio::test]
    async fn every_variable_git_names_is_known() {
        let said = Command::new("git").args(["rev-parse", "--local-env-vars"]).output().await.unwrap();
        let said = String::from_utf8(said.stdout).unwrap();
        let unknown: Vec<&str> = said.lines().filter(|name| !ELSEWHERE.contains(name) && !SETTINGS.contains(name)).collect();
        assert!(said.lines().any(|name| name == "GIT_DIR"), "{said:?}");
        assert_eq!(unknown, Vec::<&str>::new());
    }

    /// Asked in a process of its own, as all the tests of one share its environment.
    #[tokio::test]
    async fn git_works_on_the_repository_it_is_given_whatever_the_environment_names() {
        const OWN: &str = "MORIED_TEST_OWN_REPOSITORIES";
        if let Some(own) = std::env::var_os(OWN) {
            let own = Path::new(&own);
            for (dir, git_dir) in [("bare", "bare"), ("whole", "whole/.git"), ("whole/.git", "whole/.git")] {
                for part in ["HEAD", "objects", "index"] {
                    let said = command(own.join(dir)).args(["rev-parse", "--git-path", part]).output().await.unwrap();
                    assert!(said.status.success(), "{dir}: {}", String::from_utf8_lossy(&said.stderr));
                    // From the directory git runs in.
                    let path = String::from_utf8(said.stdout).unwrap();
                    assert_eq!(own.join(dir).join(path.trim_end()), own.join(git_dir).join(part));
                }
            }
            return;
        }
        let [own, other] = [(); 2].map(|()| tempfile::tempdir().unwrap());
        git2::Repository::init_bare(own.path().join("bare")).unwrap();
        git2::Repository::init(own.path().join("whole")).unwrap();
        git2::Repository::init_bare(other.path()).unwrap();
        let asked = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "git::tests::git_works_on_the_repository_it_is_given_whatever_the_environment_names"])
            .envs(ELSEWHERE.map(|name| (name, other.path())))
            .envs([("GIT_CONFIG_COUNT", "1"), ("GIT_CONFIG_KEY_0", "safe.bareRepository"), ("GIT_CONFIG_VALUE_0", "explicit")])
            .env(OWN, own.path())
            .output()
            .await
            .unwrap();
        let said = String::from_utf8_lossy(&asked.stdout);
        assert!(asked.status.success() && said.contains("1 passed"), "{said}");
    }
}
