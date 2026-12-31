//! Packing the repository as it grows. A save writes the whole of each file it changes as a loose
//! object, compressed alone, and only a pack holds one version as what differs from another. Git
//! packs them of itself after its own commands, but moried commits through libgit2, which never
//! does, so a repository nothing is pushed into would grow by a whole file with every save.
//!
//! Once a day `git gc --auto` is asked, which packs by its own rules, set in the repository's Git
//! configuration: once there are about 6,700 loose objects, or 50 packs. It counts the objects and
//! never weighs them, so moried also packs once they come to `LOOSE_LIMIT`: a few large images, or
//! a large CSV file changed often, get there long before their number does. `gc.auto` set to 0
//! turns off both, as it turns off every automatic gc of Git's.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use git2::Repository;
use tokio::process::Command;

/// From a start to the first check: late enough that packing does not compete with what a start
/// sets off, such as indexing for search, and soon enough that a server restarted every day packs.
const FIRST_CHECK: Duration = Duration::from_secs(10 * 60);
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// How much the loose objects may take on disk, in bytes, before they are packed whatever their
/// number.
const LOOSE_LIMIT: u64 = 100 * 1024 * 1024;

/// For how long a pack that is not finished is taken for one a git is still writing.
const ABANDONED: Duration = Duration::from_secs(24 * 60 * 60);

/// What every git command here is run with.
///
/// The first three bound the memory: left to itself, git compares objects on as many threads as there
/// are processors, each holding ten of them whole. 40 versions of an 18 MB file took 1,064 MB on 16
/// threads, more than a small server has, and take 77 MB so, packed no worse. An object larger than the
/// last of the three is packed without being compared: git holds two of them however little memory it is
/// given, and two of 150 MB took 743 MB. The rest keep git from going on in the background, where
/// nothing would hear how it ended.
const SETTINGS: [&str; 10] = [
    "-c", "pack.threads=1",
    "-c", "pack.windowMemory=32m",
    "-c", "core.bigFileThreshold=32m",
    "-c", "gc.autoDetach=false",
    "-c", "maintenance.autoDetach=false",
];

/// What the repository's objects come to on disk, as `git count-objects` says.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Objects {
    loose: u64,
    loose_bytes: u64,
    packs: u64,
    packed_bytes: u64,
}

fn mib(bytes: u64) -> f64 {
    bytes as f64 / 1024.0 / 1024.0
}

impl std::fmt::Display for Objects {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} loose objects of {:.1} MiB, {} packs of {:.1} MiB", self.loose, mib(self.loose_bytes), self.packs, mib(self.packed_bytes))
    }
}

pub fn spawn(repo: Arc<Mutex<Repository>>) {
    tokio::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        loop {
            // A failure is no reason to stop looking: a disk that was full may have room tomorrow.
            if let Err(e) = check(&repo, LOOSE_LIMIT).await {
                tracing::error!("Failed to pack the repository: {:#}", e);
            }
            tokio::time::sleep(CHECK_INTERVAL).await;
        }
    });
}

/// Packs the repository if it needs it, and returns whether anything was packed.
///
/// The lock on the repository is not held meanwhile, so that saves go on, and so nothing is deleted
/// that nothing refers to, as the file of a save is not yet for a moment. Git would leave alone what is
/// less than two weeks old, but not a file saved again as it was longer ago in commits dropped since:
/// libgit2 takes a file Git has set aside to delete for one that is there, and writes no other.
async fn check(repo: &Mutex<Repository>, loose_limit: u64) -> Result<bool> {
    let git_dir = repo.lock().unwrap().path().to_owned();
    if !is_automatic(&git_dir).await? {
        return Ok(false);
    }
    let started = Instant::now();
    delete(unfinished(&git_dir)?.into_iter().filter(|(_, age)| *age > ABANDONED));
    let earlier = unfinished(&git_dir)?;
    let before = objects(&git_dir).await?;
    check_room(&git_dir, &before)?;
    // All but the largest pack where the weight asks for it: rewriting that one too, which holds most of
    // the history, would need as much room on the disk again and take longer each year.
    let how = if before.loose_bytes > loose_limit { "--keep-largest-pack" } else { "--auto" };
    let packed = git(&git_dir, &["gc", "--quiet", "--no-prune", how]).await;
    if packed.is_err() {
        // On a disk it has filled, these are what the next save has no room for.
        delete(unfinished(&git_dir)?.into_iter().filter(|(path, _)| !earlier.contains_key(path)));
    }
    let after = objects(&git_dir).await?;
    // What was saved meanwhile is loose, and no sign of git having packed nothing.
    if (after.packs, after.packed_bytes) == (before.packs, before.packed_bytes) {
        packed?;
        tracing::debug!("The repository needs no packing: {}", after);
        return Ok(false);
    }
    // libgit2 keeps the packs it has read open, and a deleted file takes its room on the disk for as
    // long as it is. A gc that failed may have deleted some before it did.
    {
        let mut repo = repo.lock().unwrap();
        let opened = Repository::open(repo.path()).context("failed to open the repository again")?;
        *repo = opened;
    }
    packed?;
    tracing::info!("Packed the repository in {:.1} s: from {} to {}", started.elapsed().as_secs_f64(), before, after);
    Ok(true)
}

/// Refuses to pack where the disk may not have the room. The packs are written before what they are
/// made from is deleted, so all but the largest may be there twice, and saves go on meanwhile.
fn check_room(git_dir: &Path, objects: &Objects) -> Result<()> {
    let largest = std::fs::read_dir(git_dir.join("objects/pack"))?
        .filter_map(|file| {
            let file = file.ok()?;
            file.file_name().as_encoded_bytes().starts_with(b"pack-").then(|| file.metadata().ok())?
        })
        .map(|metadata| metadata.len())
        .max()
        .unwrap_or(0);
    let written = objects.loose_bytes + objects.packed_bytes.saturating_sub(largest);
    let disk = rustix::fs::statvfs(git_dir).context("the disk does not say what room it has")?;
    let free = disk.f_bavail * disk.f_frsize;
    if free / 2 < written {
        bail!("packing may write {:.1} MiB, and the disk has {:.1} MiB free, less than twice that", mib(written), mib(free));
    }
    Ok(())
}

/// The packs that a git has begun to write and not finished, each with how long ago it was last written
/// to. One that fails or is killed leaves them behind.
fn unfinished(git_dir: &Path) -> Result<BTreeMap<PathBuf, Duration>> {
    let mut found = BTreeMap::new();
    for file in std::fs::read_dir(git_dir.join("objects/pack"))? {
        let file = file?;
        let name = file.file_name();
        if !["tmp_", ".tmp-"].iter().any(|prefix| name.as_encoded_bytes().starts_with(prefix.as_bytes())) {
            continue;
        }
        // Finished meanwhile, it is there no more.
        if let Ok(written) = file.metadata().and_then(|metadata| metadata.modified()) {
            found.insert(file.path(), written.elapsed().unwrap_or_default());
        }
    }
    Ok(found)
}

fn delete(files: impl Iterator<Item = (PathBuf, Duration)>) {
    for (path, _) in files {
        match std::fs::remove_file(&path) {
            Ok(()) => tracing::info!("Deleted {}, which a git left unfinished", path.display()),
            Err(e) => tracing::warn!("{} was left unfinished and could not be deleted: {}", path.display(), e),
        }
    }
}

/// Whether Git may pack this repository of itself, which `gc.auto` set to 0 says it may not.
async fn is_automatic(git_dir: &Path) -> Result<bool> {
    let limit = git(git_dir, &["config", "--type=int", "--default=6700", "--get", "gc.auto"]).await?;
    Ok(limit.trim().parse::<i64>().with_context(|| format!("git says gc.auto is {limit:?}"))? > 0)
}

async fn objects(git_dir: &Path) -> Result<Objects> {
    let said = git(git_dir, &["count-objects", "-v"]).await?;
    let number = |key: &str| -> Result<u64> {
        said.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(": "))
            .and_then(|value| value.parse().ok())
            .with_context(|| format!("git count-objects says no {key}: {said:?}"))
    };
    Ok(Objects {
        loose: number("count")?,
        loose_bytes: number("size")? * 1024,
        packs: number("packs")?,
        packed_bytes: number("size-pack")? * 1024,
    })
}

/// What git answers. Failing, it is an error in git's own words, and what it warns of is logged.
async fn git(git_dir: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(git_dir)
        .args(SETTINGS)
        .args(args)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .context("git could not be run")?;
    let warned = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        bail!("git {} failed ({}): {}", args.join(" "), output.status, warned.trim());
    }
    if !warned.trim().is_empty() {
        tracing::warn!("git {} says: {}", args.join(" "), warned.trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicBool, Ordering};

    use git2::Oid;
    use tempfile::TempDir;

    use crate::models::commit_save;

    /// A repository with one commit, held as moried holds its own. Nothing else opens it unless a test
    /// does: libgit2 shares a pack between all that read it, so another handle would keep one open.
    fn fixture(bare: bool) -> (TempDir, Arc<Mutex<Repository>>) {
        let dir = tempfile::tempdir().unwrap();
        let mut options = git2::RepositoryInitOptions::new();
        let repo = Repository::init_opts(dir.path(), options.bare(bare).initial_head("main")).unwrap();
        let mut config = repo.config().unwrap();
        config.set_str("user.name", "Fixture").unwrap();
        config.set_str("user.email", "fixture@example.invalid").unwrap();
        // As Git has it unset, whatever the developer's own configuration says.
        config.set_i32("gc.auto", 6700).unwrap();
        {
            let tree = repo.find_tree(repo.treebuilder(None).unwrap().write().unwrap()).unwrap();
            let signature = repo.signature().unwrap();
            repo.commit(Some("HEAD"), &signature, &signature, "Root", &tree, &[]).unwrap();
        }
        (dir, Arc::new(Mutex::new(repo)))
    }

    /// Commits a file and returns its blob.
    fn save(repo: &Repository, path: &str, content: &str) -> Oid {
        let commit = commit_save(repo, path, content.as_bytes(), "Save").unwrap();
        crate::models::written_in(repo, commit, path).unwrap().0
    }

    /// Text no two of whose lines are alike, which stays large when packed.
    fn long_text() -> String {
        (0..5_000).map(|line: u64| format!("{:x}\n", line.wrapping_mul(0x9E37_79B9_7F4A_7C15))).collect()
    }

    /// The packs in the repository, by file name.
    fn packs(repo: &Mutex<Repository>) -> Vec<String> {
        let folder = repo.lock().unwrap().path().join("objects/pack");
        let mut names: Vec<String> = std::fs::read_dir(folder).unwrap()
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.ends_with(".pack"))
            .collect();
        names.sort();
        names
    }

    /// Two packs, the larger one first made, so that the next gc deletes the smaller. Returns the blob
    /// the smaller holds, and its name.
    async fn two_packs(repo: &Mutex<Repository>) -> (Oid, String) {
        save(&repo.lock().unwrap(), "long.txt", &long_text());
        assert!(check(repo, 0).await.unwrap());
        let larger = packs(repo);
        let blob = save(&repo.lock().unwrap(), "short.txt", "short\n");
        assert!(check(repo, 0).await.unwrap());
        let smaller = packs(repo).into_iter().find(|name| !larger.contains(name)).unwrap();
        assert_eq!(packs(repo).len(), 2);
        (blob, smaller)
    }

    #[tokio::test]
    async fn loose_objects_are_packed_once_they_take_too_much_room() {
        let (_dir, repo) = fixture(true);
        let blob = save(&repo.lock().unwrap(), "long.txt", &long_text());
        let git_dir = repo.lock().unwrap().path().to_owned();
        let loose = objects(&git_dir).await.unwrap();
        assert!(loose.loose >= 5 && loose.loose_bytes > 50_000, "{loose}");

        assert!(!check(&repo, loose.loose_bytes).await.unwrap());
        assert_eq!(objects(&git_dir).await.unwrap(), loose);

        assert!(check(&repo, loose.loose_bytes - 1).await.unwrap());
        let packed = objects(&git_dir).await.unwrap();
        assert_eq!((packed.loose, packed.packs), (0, 1), "{packed}");
        assert_eq!(repo.lock().unwrap().find_blob(blob).unwrap().content(), long_text().as_bytes());
    }

    /// Git finds the number from one of the 256 directories of objects, so there have to be many.
    #[tokio::test]
    async fn how_many_loose_objects_there_may_be_is_left_to_git() {
        let (_dir, repo) = fixture(true);
        {
            let repo = repo.lock().unwrap();
            for number in 0..2_000 {
                repo.blob(format!("{number}").as_bytes()).unwrap();
            }
            save(&repo, "note.txt", "text\n");
        }
        assert!(!check(&repo, u64::MAX).await.unwrap());
        repo.lock().unwrap().config().unwrap().set_i32("gc.auto", 256).unwrap();
        assert!(check(&repo, u64::MAX).await.unwrap());
    }

    #[tokio::test]
    async fn nothing_is_packed_where_git_is_told_not_to() {
        let (_dir, repo) = fixture(true);
        save(&repo.lock().unwrap(), "note.txt", "text\n");
        repo.lock().unwrap().config().unwrap().set_i32("gc.auto", 0).unwrap();
        assert!(!check(&repo, 0).await.unwrap());
        assert_eq!(packs(&repo), Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_gc_that_fails_is_an_error_in_the_words_of_git() {
        let (_dir, repo) = fixture(true);
        save(&repo.lock().unwrap(), "note.txt", "text\n");
        repo.lock().unwrap().config().unwrap().set_str("gc.pruneExpire", "someday or other").unwrap();
        let why = check(&repo, 0).await.unwrap_err().to_string();
        assert!(why.starts_with("git gc ") && why.contains("someday or other"), "{why}");
    }

    #[tokio::test]
    async fn a_gc_that_fails_leaves_no_pack_unfinished() {
        let (_dir, repo) = fixture(true);
        let blob = save(&repo.lock().unwrap(), "long.txt", &long_text()).to_string();
        let git_dir = repo.lock().unwrap().path().to_owned();
        // Cut short, the blob is missed only as it is to be copied into the pack.
        let loose = git_dir.join("objects").join(&blob[..2]).join(&blob[2..]);
        let whole = std::fs::read(&loose).unwrap();
        std::fs::remove_file(&loose).unwrap();
        std::fs::write(&loose, &whole[..whole.len() / 2]).unwrap();
        let written = |name: &str, hours: u64| {
            let path = git_dir.join("objects/pack").join(name);
            let time = std::time::SystemTime::now() - Duration::from_secs(hours * 60 * 60);
            std::fs::File::create(&path).unwrap().set_modified(time).unwrap();
            path
        };
        written("tmp_pack_Ab3dEf", 25);
        written(".tmp-123-pack-0a.pack", 25);
        // As one that a push or a gc by hand is writing.
        let another = written("tmp_pack_Gh1jKl", 1);

        let why = check(&repo, 0).await.unwrap_err().to_string();
        assert!(why.contains(&blob), "{why}");
        assert_eq!(unfinished(&git_dir).unwrap().into_keys().collect::<Vec<_>>(), [another]);
    }

    #[tokio::test]
    async fn nothing_is_packed_that_the_disk_has_no_room_for() {
        let (_dir, repo) = fixture(true);
        let (_, _) = two_packs(&repo).await;
        let git_dir = repo.lock().unwrap().path().to_owned();
        let objects = objects(&git_dir).await.unwrap();
        check_room(&git_dir, &objects).unwrap();
        let why = check_room(&git_dir, &Objects { loose_bytes: 1 << 60, ..objects }).unwrap_err().to_string();
        assert!(why.contains("MiB free"), "{why}");
    }

    /// What nothing refers to is set aside by a gc in a pack of its own, which libgit2 reads as any
    /// other. A save of the same text writes nothing, and a gc that deleted it for its age would take
    /// it from under the save.
    #[tokio::test]
    async fn what_nothing_refers_to_is_kept_however_old() {
        let (_dir, repo) = fixture(true);
        save(&repo.lock().unwrap(), "note.txt", "text\n");
        let git_dir = repo.lock().unwrap().path().to_owned();
        let dropped = repo.lock().unwrap().blob(b"dropped\n").unwrap();
        let name = dropped.to_string();
        let loose = git_dir.join("objects").join(&name[..2]).join(&name[2..]);
        let mut permissions = std::fs::metadata(&loose).unwrap().permissions();
        permissions.set_mode(0o644);
        std::fs::set_permissions(&loose, permissions).unwrap();
        let month_ago = std::time::SystemTime::now() - Duration::from_secs(30 * 24 * 60 * 60);
        std::fs::File::options().write(true).open(&loose).unwrap().set_modified(month_ago).unwrap();

        for _ in 0..2 {
            assert!(check(&repo, 0).await.unwrap());
            assert!(!loose.exists());
            assert_eq!(repo.lock().unwrap().find_blob(dropped).unwrap().content(), b"dropped\n");
            save(&repo.lock().unwrap(), "later.txt", "later\n");
        }
    }

    /// A request may be reading as a gc deletes the pack it reads from.
    #[tokio::test]
    async fn a_repository_opened_before_a_gc_is_read_and_written_after_it() {
        let (_dir, repo) = fixture(true);
        let (blob, deleted) = two_packs(&repo).await;
        let before = Repository::open(repo.lock().unwrap().path()).unwrap();
        assert_eq!(before.find_blob(blob).unwrap().content(), b"short\n");

        let later = save(&repo.lock().unwrap(), "later.txt", "later\n");
        assert!(check(&repo, 0).await.unwrap());
        assert!(!packs(&repo).contains(&deleted));

        assert_eq!(before.find_blob(blob).unwrap().content(), b"short\n");
        assert_eq!(before.find_blob(later).unwrap().content(), b"later\n");
        let last = save(&before, "last.txt", "last\n");
        assert_eq!(repo.lock().unwrap().find_blob(last).unwrap().content(), b"last\n");
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_pack_that_was_deleted_takes_no_room_any_more() {
        let (dir, repo) = fixture(true);
        let (blob, _) = two_packs(&repo).await;
        assert_eq!(repo.lock().unwrap().find_blob(blob).unwrap().content(), b"short\n");
        // What the process holds open or mapped of a deleted file, the kernel marks so.
        let held = || -> Vec<String> {
            let open = std::fs::read_dir("/proc/self/fd").unwrap()
                .filter_map(|file| std::fs::read_link(file.ok()?.path()).ok())
                .map(|path| path.to_string_lossy().into_owned());
            let mapped = std::fs::read_to_string("/proc/self/maps").unwrap();
            open.chain(mapped.lines().map(str::to_owned))
                .filter(|line| line.contains(dir.path().to_str().unwrap()) && line.ends_with(" (deleted)"))
                .collect()
        };
        save(&repo.lock().unwrap(), "later.txt", "later\n");
        assert!(check(&repo, 0).await.unwrap());
        assert_eq!(held(), Vec::<String>::new());
    }

    /// A blob is written before the commit that names it, and one whose save was refused is never
    /// named at all.
    #[tokio::test]
    async fn an_object_just_written_stays_though_nothing_names_it() {
        let (_dir, repo) = fixture(true);
        save(&repo.lock().unwrap(), "note.txt", "text\n");
        let unnamed = repo.lock().unwrap().blob(b"not committed yet\n").unwrap();
        assert!(check(&repo, 0).await.unwrap());
        assert_eq!(repo.lock().unwrap().find_blob(unnamed).unwrap().content(), b"not committed yet\n");
    }

    /// With the working tree's kind of repository, whose reflogs a gc locks the branch to shorten, and
    /// with the bare kind.
    #[tokio::test]
    async fn every_save_made_while_git_packs_is_kept() {
        for bare in [false, true] {
            let (dir, repo) = fixture(bare);
            let done = Arc::new(AtomicBool::new(false));
            let saving = std::thread::spawn({
                let (repo, done) = (repo.clone(), done.clone());
                move || {
                    let mut saved = 0;
                    while !done.load(Ordering::Relaxed) {
                        let repo = repo.lock().unwrap();
                        let content = saved.to_string();
                        if let Err(e) = commit_save(&repo, &format!("{}.txt", saved % 50), content.as_bytes(), &content) {
                            return Err(format!("Save {saved}: {e:#}"));
                        }
                        saved += 1;
                        drop(repo);
                        std::thread::sleep(Duration::from_micros(500));
                    }
                    Ok(saved)
                }
            });
            for _ in 0..15 {
                check(&repo, 0).await.unwrap();
            }
            done.store(true, Ordering::Relaxed);
            let saved: usize = saving.join().unwrap().unwrap();
            assert!(saved > 15, "only {saved} saves were made");

            // Opened afresh, as moried would after a restart.
            let repo = Repository::open(dir.path()).unwrap();
            let mut walk = repo.revwalk().unwrap();
            walk.push_head().unwrap();
            assert_eq!(walk.count(), saved + 1);
            git(repo.path(), &["fsck", "--full", "--strict"]).await.unwrap();
        }
    }
}
