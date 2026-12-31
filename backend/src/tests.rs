//! Tests for the file-entry cache.
//!
//! The backend is a binary-only crate, so `tests/` would have nothing to import; this is a
//! crate-root submodule instead, which reaches every private item directly.
//!
//! Every fixture commit is made at an **explicitly chosen timestamp**. Attribution is the thing
//! under test, and an assertion against the ambient clock — or against whatever the developer's
//! global gitconfig supplies as a signature — would be flaky and machine-dependent.

use std::path::Path;

use git2::{Index, IndexEntry, IndexTime, Oid, Repository, Signature, Time};
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection, SqlitePool, SqlitePoolOptions};
use sqlx::Connection;
use std::str::FromStr;
use tempfile::TempDir;

/// A throwaway git repository built commit by commit at times the test chooses.
///
/// Trees are built through an in-memory `Index`, the same way the request handlers do, so no
/// working tree or checkout is ever involved.
pub struct RepoFixture {
    _dir: TempDir,
    pub repo: Repository,
}

/// One file's desired content in a commit: `Some` writes it, `None` deletes it.
pub type FileChange<'a> = (&'a str, Option<&'a str>);

impl RepoFixture {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().expect("failed to create a temporary directory");
        let repo = Repository::init(dir.path()).expect("failed to init the fixture repository");
        Self { _dir: dir, repo }
    }

    /// Commit `changes` onto `parents`, updating `ref_name`, stamped at `secs` / `offset_minutes`.
    ///
    /// The tree starts from the first parent's tree (empty for a root commit) and applies
    /// `changes` on top. For a merge, that models "take the first parent's side, then apply what
    /// the merge actually resolved to" — which lets a test express both a clean merge and a
    /// conflict resolution.
    pub fn commit_at(
        &self,
        ref_name: &str,
        parents: &[Oid],
        changes: &[FileChange],
        secs: i64,
        offset_minutes: i32,
        message: &str,
    ) -> Oid {
        let changes: Vec<(&str, Option<&[u8]>)> =
            changes.iter().map(|(path, content)| (*path, content.map(str::as_bytes))).collect();
        self.commit_bytes_at(ref_name, parents, &changes, secs, offset_minutes, message)
    }

    /// `commit_at` with content no `&str` can hold, for a file that is not UTF-8 text.
    pub fn commit_bytes_at(
        &self,
        ref_name: &str,
        parents: &[Oid],
        changes: &[(&str, Option<&[u8]>)],
        secs: i64,
        offset_minutes: i32,
        message: &str,
    ) -> Oid {
        let parent_commits: Vec<_> = parents
            .iter()
            .map(|oid| self.repo.find_commit(*oid).expect("unknown parent commit"))
            .collect();

        let mut index = Index::new().expect("failed to create an in-memory index");
        if let Some(first) = parent_commits.first() {
            let tree = first.tree().expect("failed to read the first parent's tree");
            index.read_tree(&tree).expect("failed to load the parent tree");
        }

        for (path, content) in changes {
            match content {
                Some(content) => {
                    let blob_oid = self
                        .repo
                        .blob(content)
                        .expect("failed to write a blob");
                    let entry = IndexEntry {
                        ctime: IndexTime::new(0, 0),
                        mtime: IndexTime::new(0, 0),
                        dev: 0,
                        ino: 0,
                        mode: 0o100644,
                        uid: 0,
                        gid: 0,
                        file_size: 0,
                        id: blob_oid,
                        flags: 0,
                        flags_extended: 0,
                        path: path.as_bytes().into(),
                    };
                    index.add(&entry).expect("failed to add an index entry");
                }
                None => {
                    index
                        .remove(Path::new(path), 0)
                        .expect("failed to remove an index entry");
                }
            }
        }

        let tree_oid = index
            .write_tree_to(&self.repo)
            .expect("failed to write the tree");
        let tree = self.repo.find_tree(tree_oid).expect("failed to find the tree");

        // An explicit signature, never `repo.signature()`: the ambient gitconfig must not reach
        // these assertions.
        let when = Time::new(secs, offset_minutes);
        let signature = Signature::new("Fixture", "fixture@example.invalid", &when)
            .expect("failed to build a signature");

        let parent_refs: Vec<&git2::Commit> = parent_commits.iter().collect();
        self.repo
            .commit(
                Some(ref_name),
                &signature,
                &signature,
                message,
                &tree,
                &parent_refs,
            )
            .expect("failed to commit")
    }

    /// A second handle on the same repository, shaped the way the cache functions take it.
    pub fn handle(&self) -> std::sync::Arc<std::sync::Mutex<Repository>> {
        let repo = Repository::open(self.repo.path()).expect("failed to reopen the fixture repo");
        std::sync::Arc::new(std::sync::Mutex::new(repo))
    }

    /// Point HEAD at `ref_name`, so code under test that reads `repo.head()` sees it.
    pub fn set_head(&self, ref_name: &str) {
        self.repo.set_head(ref_name).expect("failed to set HEAD");
    }

    /// The blob content at `path` in `commit`, or `None` when the path is absent.
    pub fn blob_at(&self, commit: Oid, path: &str) -> Option<String> {
        let commit = self.repo.find_commit(commit).ok()?;
        let tree = commit.tree().ok()?;
        let entry = tree.get_path(Path::new(path)).ok()?;
        let blob = self.repo.find_blob(entry.id()).ok()?;
        Some(String::from_utf8_lossy(blob.content()).into_owned())
    }
}

/// An in-memory cache database with the schema already applied.
pub async fn test_cache_db() -> SqliteConnection {
    let opts = SqliteConnectOptions::from_str("sqlite::memory:")
        .expect("failed to parse the in-memory database URL");
    let mut conn = SqliteConnection::connect_with(&opts)
        .await
        .expect("failed to open an in-memory database");
    crate::init_cache_database(&mut conn)
        .await
        .expect("failed to initialise the cache schema");
    conn
}

/// The reader/writer pool pair the server builds, over one temporary database file.
///
/// `sqlite::memory:` cannot stand in here: each connection to it gets its own private database, so
/// a reader pool would see nothing a writer pool wrote regardless of permissions, and the very
/// thing under test would be invisible.
async fn test_cache_pools(dir: &TempDir) -> (SqlitePool, SqlitePool) {
    let url = format!("sqlite://{}", dir.path().join("cache.sqlite").display());
    let opts = SqliteConnectOptions::from_str(&url)
        .expect("failed to parse the cache database URL")
        .create_if_missing(true);

    let mut writer_conn = SqliteConnection::connect_with(&opts.clone().read_only(false))
        .await
        .expect("failed to open the writer connection");
    crate::init_cache_database(&mut writer_conn)
        .await
        .expect("failed to initialise the cache schema");

    let writer = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(opts.clone().read_only(false))
        .await
        .expect("failed to open the writer pool");
    let reader = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(opts.read_only(true))
        .await
        .expect("failed to open the reader pool");
    (reader, writer)
}

async fn insert_openai_row(pool: &SqlitePool, hash: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO openai_cache (request_hash, request_data, response_data, created_at)
         VALUES (?, ?, ?, ?)
         ON CONFLICT(request_hash) DO UPDATE SET
             response_data = excluded.response_data,
             created_at = excluded.created_at;",
    )
    .bind(hash)
    .bind("{}")
    .bind("{}")
    .bind(0_i64)
    .execute(pool)
    .await
    .map(|_| ())
}

/// A handler-owned cache is writable through `cache_db_writer` and not through `cache_db`.
///
/// Regression: every handler-owned cache write used to go through the read-only reader pool, fail
/// with "attempt to write a readonly database", and be swallowed by a `debug!`. `openai_cache` was
/// therefore always empty while `entry` -- written by `cache_manager_task`, which holds its own
/// connection -- was full. The asserted failure below is the whole point of the second pool.
#[tokio::test]
async fn handler_owned_caches_are_writable_only_through_the_writer_pool() {
    let dir = TempDir::new().expect("failed to create a temporary directory");
    let (reader, writer) = test_cache_pools(&dir).await;

    let denied = insert_openai_row(&reader, "through-the-reader").await;
    assert!(denied.is_err(), "the reader pool must refuse a write");

    insert_openai_row(&writer, "through-the-writer")
        .await
        .expect("the writer pool must accept a write");

    // Read it back through the reader, which is what a handler actually serves from.
    let cached: i64 = sqlx::query_scalar("SELECT count(*) FROM openai_cache")
        .fetch_one(&reader)
        .await
        .expect("failed to count the cached rows");
    assert_eq!(cached, 1);
}

// ---------------------------------------------------------------------------
// T1 — the fixture harness itself
// ---------------------------------------------------------------------------

#[test]
fn fixture_builds_a_linear_history_with_chosen_times() {
    let fixture = RepoFixture::new();

    let base = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[("a.md", Some("a0")), ("b.md", Some("b0"))],
        1_000,
        540,
        "base",
    );
    let second = fixture.commit_at(
        "refs/heads/main",
        &[base],
        &[("a.md", Some("a1"))],
        2_000,
        540,
        "touch a",
    );
    fixture.set_head("refs/heads/main");

    // The times are exactly what the test asked for, not the wall clock.
    let base_commit = fixture.repo.find_commit(base).unwrap();
    assert_eq!(base_commit.time().seconds(), 1_000);
    assert_eq!(base_commit.time().offset_minutes(), 540);

    // The second commit carries the first as its parent, and the tree accumulated rather than
    // being replaced: `b.md` survives even though only `a.md` was named.
    let second_commit = fixture.repo.find_commit(second).unwrap();
    assert_eq!(second_commit.parent_count(), 1);
    assert_eq!(second_commit.parent_id(0).unwrap(), base);
    assert_eq!(fixture.blob_at(second, "a.md").as_deref(), Some("a1"));
    assert_eq!(fixture.blob_at(second, "b.md").as_deref(), Some("b0"));

    // HEAD resolves, which is all the code under test asks of a repository.
    let head = fixture.repo.head().unwrap().peel_to_commit().unwrap().id();
    assert_eq!(head, second);
}

#[test]
fn fixture_builds_branches_and_merges() {
    let fixture = RepoFixture::new();

    let base = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[("shared.md", Some("v0")), ("only-on-side.md", Some("v0"))],
        1_000,
        0,
        "base",
    );
    let a = fixture.commit_at(
        "refs/heads/main",
        &[base],
        &[("shared.md", Some("v1"))],
        2_000,
        0,
        "main touches shared",
    );
    let b = fixture.commit_at(
        "refs/heads/side",
        &[base],
        &[("only-on-side.md", Some("v1"))],
        3_000,
        0,
        "side touches only-on-side",
    );
    // The merge result: main's `shared.md` plus side's `only-on-side.md`.
    let m = fixture.commit_at(
        "refs/heads/main",
        &[a, b],
        &[("only-on-side.md", Some("v1"))],
        4_000,
        0,
        "merge side",
    );
    fixture.set_head("refs/heads/main");

    let merge = fixture.repo.find_commit(m).unwrap();
    assert_eq!(merge.parent_count(), 2);
    assert_eq!(merge.parent_id(0).unwrap(), a);
    assert_eq!(merge.parent_id(1).unwrap(), b);

    // The merge is TREESAME to `b` at `only-on-side.md` and to `a` at `shared.md` — the exact
    // shape the merge-attribution rules in 1.5 are distinguished by.
    assert_eq!(fixture.blob_at(m, "only-on-side.md"), fixture.blob_at(b, "only-on-side.md"));
    assert_eq!(fixture.blob_at(m, "shared.md"), fixture.blob_at(a, "shared.md"));
    assert_ne!(fixture.blob_at(m, "only-on-side.md"), fixture.blob_at(a, "only-on-side.md"));
}

#[test]
fn fixture_records_deletions() {
    let fixture = RepoFixture::new();

    let base = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[("keep.md", Some("k")), ("drop.md", Some("d"))],
        1_000,
        0,
        "base",
    );
    let after = fixture.commit_at(
        "refs/heads/main",
        &[base],
        &[("drop.md", None)],
        2_000,
        0,
        "drop one",
    );

    assert_eq!(fixture.blob_at(after, "keep.md").as_deref(), Some("k"));
    assert_eq!(fixture.blob_at(after, "drop.md"), None);
}

#[tokio::test]
async fn cache_schema_applies_to_an_in_memory_database() {
    let mut conn = test_cache_db().await;

    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name;",
    )
    .fetch_all(&mut conn)
    .await
    .expect("failed to list tables");

    assert!(tables.contains(&"cache_state".to_string()));
    assert!(tables.contains(&"entry".to_string()));
    assert!(tables.contains(&"openai_cache".to_string()));
    assert!(tables.contains(&"ical_cache".to_string()));
}

/// A fetched feed survives a write and comes back through the reader, like any handler-owned cache.
#[tokio::test]
async fn a_fetched_feed_round_trips_through_the_cache() {
    let dir = TempDir::new().expect("failed to create a temporary directory");
    let (reader, writer) = test_cache_pools(&dir).await;

    sqlx::query(
        "INSERT INTO ical_cache (url, body, etag, last_modified, created_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind("https://example.invalid/basic.ics")
    .bind("BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n")
    .bind(Some("\"abc\""))
    .bind(None::<String>)
    .bind(1_700_000_000_i64)
    .execute(&writer)
    .await
    .expect("the writer pool must accept a feed");

    let (body, etag): (String, Option<String>) =
        sqlx::query_as("SELECT body, etag FROM ical_cache WHERE url = ?")
            .bind("https://example.invalid/basic.ics")
            .fetch_one(&reader)
            .await
            .expect("the reader pool must see it");
    assert!(body.starts_with("BEGIN:VCALENDAR"));
    assert_eq!(etag.as_deref(), Some("\"abc\""));
}

// ---------------------------------------------------------------------------
// T6 — extract_metadata
// ---------------------------------------------------------------------------

#[test]
fn extract_metadata_reads_frontmatter_and_title() {
    let (metadata, title) = crate::extract_metadata(b"---\ntags:\n  - one\n  - two\n---\n\n# The Title\n\nBody text.\n", "text/markdown");

    let metadata = metadata.expect("expected frontmatter to be parsed");
    let tags = metadata
        .get("tags")
        .and_then(|tags| tags.as_sequence())
        .expect("expected a tags sequence");
    let tags: Vec<&str> = tags.iter().filter_map(|tag| tag.as_str()).collect();
    assert_eq!(tags, vec!["one", "two"]);

    assert_eq!(title.as_deref(), Some("The Title"));
}

#[test]
fn extract_metadata_returns_none_without_frontmatter() {
    let (metadata, title) = crate::extract_metadata(b"# Just a heading\n\nNo frontmatter here.\n", "text/markdown");
    assert!(metadata.is_none());
    assert_eq!(title.as_deref(), Some("Just a heading"));
}

#[test]
fn extract_metadata_takes_the_first_top_level_h1_only() {
    let (_, title) = crate::extract_metadata(b"## Sub first\n\n# First H1\n\n# Second H1\n", "text/markdown");
    assert_eq!(title.as_deref(), Some("First H1"));
}

#[test]
fn extract_metadata_reports_malformed_yaml_as_an_error_object() {
    // Malformed frontmatter must not fail the whole entry: it is recorded as `{error: ...}` so
    // the file still appears in the listing.
    let (metadata, _) = crate::extract_metadata(b"---\ntags: [unclosed\n---\n\n# Title\n", "text/markdown");
    let metadata = metadata.expect("expected an error object rather than None");
    assert!(
        metadata.get("error").and_then(|e| e.as_str()).is_some(),
        "expected an `error` key, got {:?}",
        metadata,
    );
}

#[test]
fn extract_metadata_leaves_out_only_the_keys_json_cannot_hold() {
    let keys = [
        "~: x",
        "null: x",
        "? [a, b]\n: x",
        "? {a: 1}\n: x",
        "!tag key: x",
        ".nan: x",
        ".inf: x",
    ];
    for key in keys {
        let blob = format!("---\n{key}\ntags: [kept]\n---\n\n# Title\n");
        let (metadata, title) = crate::extract_metadata(blob.as_bytes(), "text/markdown");
        let metadata = metadata.expect("expected frontmatter to be parsed");
        assert_eq!(serde_json::to_value(&metadata).unwrap(), serde_json::json!({"tags": ["kept"]}), "{key:?}");
        assert_eq!(title.as_deref(), Some("Title"));
    }

    // At any depth, and only the key with its value: the event beside it and the task stay.
    let (metadata, _) = crate::extract_metadata(
        b"---\ntask:\n  status: {kind: done}\nevents:\n  ~:\n    start: 2026-10-20\n  Meeting:\n    start: 2026-10-21\nlinks:\n  - ~: x\n    url: y\n---\n",
        "text/markdown",
    );
    assert_eq!(
        serde_json::to_value(metadata.expect("expected frontmatter to be parsed")).unwrap(),
        serde_json::json!({
            "task": {"status": {"kind": "done"}},
            "events": {"Meeting": {"start": "2026-10-21"}},
            "links": [{"url": "y"}],
        }),
    );
}

#[test]
fn extract_metadata_lists_any_other_key_as_json_writes_it() {
    // serde_json writes a number or a boolean key as a string, and a date or a quoted "null" is
    // one already, so frontmatter the cache could already hold is listed as it was.
    let frontmatter = "1: a\ntrue: b\n1.5: c\n0x1F: d\n2026-10-20: e\n\"null\": f\nx: !tag g\ny: 1.602176634e-19\n1e16: h\n1.0e+300: i\n-2.5e-8: j\n";
    let original: serde_yaml::Value = serde_yaml::from_str(frontmatter).unwrap();
    let (metadata, _) = crate::extract_metadata(format!("---\n{frontmatter}---\n").as_bytes(), "text/markdown");
    assert_eq!(
        serde_json::to_string(&metadata.expect("expected frontmatter to be parsed")).unwrap(),
        serde_json::to_string(&original).unwrap(),
    );

    // Two keys named alike keep the later value where the first stood, as JavaScript does. JSON
    // holding both would be refused when the listing reads it back.
    let (metadata, _) = crate::extract_metadata(b"---\n1: a\nz: b\n\"1\": c\n---\n", "text/markdown");
    assert_eq!(
        serde_json::to_string(&metadata.expect("expected frontmatter to be parsed")).unwrap(),
        r#"{"1":"c","z":"b"}"#,
    );
}

#[test]
fn extract_metadata_reports_frontmatter_the_listing_cannot_read_back_as_an_error_object() {
    // serde_yaml reads 127 levels of nesting, which serde_json refuses to read back.
    let blob = format!("---\na: {}{}\n---\n", "[".repeat(127), "]".repeat(127));
    let (metadata, _) = crate::extract_metadata(blob.as_bytes(), "text/markdown");
    let metadata = metadata.expect("expected an error object rather than None");
    assert!(
        metadata.get("error").and_then(|e| e.as_str()).is_some(),
        "expected an `error` key, got {:?}",
        metadata,
    );
}

#[test]
fn listable_reports_each_key_it_leaves_out_by_where_it_was() {
    let cases = [
        (
            "~: a\nevents:\n  ? [a, b]\n  : b\n  Meeting:\n    instances:\n      - !tag start: c\n\
             links:\n  - .nan: d\n  - 1: e\n    \"1\": f\n? !tag {a: 1}\n: g\n",
            vec![
                "a null key at the top level",
                "a list key in `events`",
                "a key tagged `!tag` in `events.Meeting.instances.0`",
                "`.nan` in `links.0`",
                "two frontmatter keys named `1` in `links.1`",
                "a key tagged `!tag` at the top level",
            ],
        ),
        // A top-level list is no mapping, and its items are not at the top level.
        ("- ~: a\n", vec!["a null key in `0`"]),
    ];
    for (frontmatter, expected) in cases {
        let mut left_out = Vec::new();
        crate::listable(serde_yaml::from_str(frontmatter).unwrap(), None, &mut left_out);
        assert_eq!(left_out.len(), expected.len(), "{left_out:#?}");
        for (warning, expected) in left_out.iter().zip(expected) {
            assert!(warning.contains(expected), "{warning:?} should say {expected:?}");
            assert!(!warning.contains('\n'), "{warning:?} should be one line");
        }
    }
}

#[test]
fn extract_metadata_finds_neither_in_a_note_the_markdown_parser_panics_on() {
    // Unclosed `---` fences ending in a bare `-` or `>`, as a note is while its frontmatter is
    // being written.
    for blob in ["---\ntitle: x\n\n-", "---\n\n-", "---\n\n> ", "---\n\ntext\n\n-"] {
        let (metadata, title) = crate::extract_metadata(blob.as_bytes(), "text/markdown");
        assert!(metadata.is_none(), "{blob:?}: got {metadata:?}");
        assert!(title.is_none(), "{blob:?}: got {title:?}");
    }
}

#[test]
fn extract_metadata_keeps_closed_frontmatter_whose_body_the_markdown_parser_panics_on() {
    // A list item holding an unclosed code fence or HTML block, before one of the other kind of
    // list. A closing fence may end in spaces or tabs.
    for fence in ["---", "--- \t"] {
        for body in ["1. ```\n- c\n", "- <!--x\n1. a\n"] {
            let blob = format!("---\ntags: [work]\ntask:\n  status: todo\n{fence}\n# Release notes\n\n{body}");
            let (metadata, title) = crate::extract_metadata(blob.as_bytes(), "text/markdown");
            assert_eq!(
                serde_json::to_value(metadata).unwrap(),
                serde_json::json!({"tags": ["work"], "task": {"status": "todo"}}),
                "{blob:?}",
            );
            assert!(title.is_none(), "{blob:?}: got {title:?}");
        }
    }
}

#[test]
fn extract_metadata_bails_out_on_non_utf8_content() {
    // A JPEG header: not UTF-8, so neither metadata nor a title can be extracted.
    let (metadata, title) = crate::extract_metadata(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10], "application/octet-stream");
    assert!(metadata.is_none());
    assert!(title.is_none());
}

#[test]
fn extract_metadata_handles_an_empty_blob() {
    let (metadata, title) = crate::extract_metadata(b"", "text/markdown");
    assert!(metadata.is_none());
    assert!(title.is_none());
}

#[test]
fn extract_metadata_skips_image_blobs_even_when_they_are_valid_utf8() {
    // SVG is an image whose bytes are text, so the UTF-8 guard alone does not stop it. Parsing a
    // multi-megabyte SVG as markdown costs seconds and can never yield anything useful.
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><title># Not a heading</title></svg>";

    let (metadata, title) = crate::extract_metadata(svg, "image/svg+xml");
    assert!(metadata.is_none());
    assert!(title.is_none());

    // The gate is the mime type, not the content: the same bytes under a text type are parsed.
    let markdownish = b"---\ntags: [x]\n---\n\n# Heading\n";
    let (metadata, title) = crate::extract_metadata(markdownish, "image/png");
    assert!(metadata.is_none(), "an image must never be parsed as markdown");
    assert!(title.is_none());
    let (metadata, title) = crate::extract_metadata(markdownish, "text/markdown");
    assert!(metadata.is_some());
    assert_eq!(title.as_deref(), Some("Heading"));
}

/// Sync the cache to `head` from whatever it currently holds, the way the server would.
pub async fn sync_to(
    conn: &mut SqliteConnection,
    fixture: &RepoFixture,
    head: Oid,
) -> anyhow::Result<()> {
    let base: Option<String> = sqlx::query_scalar("SELECT value FROM cache_state WHERE key = 'commit_id';")
        .fetch_optional(&mut *conn)
        .await
        .unwrap_or(None);
    let state = match base.and_then(|id| Oid::from_str(&id).ok()) {
        Some(base) if base == head => crate::CacheState::Fresh(head),
        Some(base) if fixture.repo.find_commit(base).is_ok() => {
            crate::CacheState::Behind { base, head }
        }
        _ => crate::CacheState::Cold(head),
    };
    crate::sync_cache_to(conn, fixture.handle(), state).await
}

/// Sync from an empty cache, the full-rebuild path.
async fn cold_sync(conn: &mut SqliteConnection, fixture: &RepoFixture, head: Oid) {
    crate::sync_cache_to(conn, fixture.handle(), crate::CacheState::Cold(head))
        .await
        .expect("cold sync failed");
}

/// The paths the cache holds, sorted.
async fn cached_paths(conn: &mut SqliteConnection) -> Vec<String> {
    let mut paths: Vec<String> = sqlx::query_scalar("SELECT path FROM entry;")
        .fetch_all(&mut *conn)
        .await
        .expect("failed to read cached paths");
    paths.sort();
    paths
}

// ---------------------------------------------------------------------------
// T2 — files introduced by the root commit
// ---------------------------------------------------------------------------

#[tokio::test]
async fn rebuild_includes_a_file_introduced_by_the_root_commit() {
    // The walk attributes a file to the newest commit whose tree differs from a parent's. The
    // root commit has no parents, so a file added there and never touched again was never
    // attributed, and silently never inserted. The listing then held fewer rows than HEAD holds
    // files.
    let fixture = RepoFixture::new();

    let root = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[("root-only.md", Some("# Only ever in the root commit\n"))],
        1_000,
        0,
        "root",
    );
    let head = fixture.commit_at(
        "refs/heads/main",
        &[root],
        &[("later.md", Some("# Added later\n"))],
        2_000,
        0,
        "later",
    );
    fixture.set_head("refs/heads/main");

    let mut conn = test_cache_db().await;
    cold_sync(&mut conn, &fixture, head).await;

    assert_eq!(
        cached_paths(&mut conn).await,
        vec!["later.md".to_string(), "root-only.md".to_string()],
    );
}

#[tokio::test]
async fn rebuild_attributes_the_root_commit_time_to_its_files() {
    let fixture = RepoFixture::new();
    let root = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[("root-only.md", Some("a")), ("touched.md", Some("v0"))],
        1_000,
        540,
        "root",
    );
    let head = fixture.commit_at(
        "refs/heads/main",
        &[root],
        &[("touched.md", Some("v1"))],
        2_000,
        540,
        "touch",
    );
    fixture.set_head("refs/heads/main");

    let mut conn = test_cache_db().await;
    cold_sync(&mut conn, &fixture, head).await;

    let rows: Vec<(String, i64, i64)> =
        sqlx::query_as("SELECT path, time, tz_offset FROM entry ORDER BY path;")
            .fetch_all(&mut conn)
            .await
            .expect("failed to read entries");

    assert_eq!(
        rows,
        vec![
            ("root-only.md".to_string(), 1_000, 540 * 60),
            ("touched.md".to_string(), 2_000, 540 * 60),
        ],
    );
}

// ---------------------------------------------------------------------------
// T3 — merge attribution
// ---------------------------------------------------------------------------

/// Build the merge fixture the three candidate rules are distinguished by.
///
/// ```text
///        A ──────── M      A: main, touches `shared.md`          (t=2000)
///       /          /       B: side, touches `only-on-side.md`    (t=3000)
///  base           /        M: the merge itself touches nothing   (t=4000)
///       \        /            but resolves `conflict.md` to a
///        B ──────             value matching neither parent
/// ```
fn merge_fixture() -> (RepoFixture, Oid) {
    let fixture = RepoFixture::new();

    let base = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[
            ("shared.md", Some("v0")),
            ("only-on-side.md", Some("v0")),
            ("conflict.md", Some("base")),
        ],
        1_000,
        0,
        "base",
    );
    let a = fixture.commit_at(
        "refs/heads/main",
        &[base],
        &[("shared.md", Some("v1")), ("conflict.md", Some("a"))],
        2_000,
        0,
        "main side",
    );
    let b = fixture.commit_at(
        "refs/heads/side",
        &[base],
        &[("only-on-side.md", Some("v1")), ("conflict.md", Some("b"))],
        3_000,
        0,
        "branch side",
    );
    // The merge result: main's `shared.md`, side's `only-on-side.md`, and a `conflict.md`
    // resolution that matches neither parent.
    let m = fixture.commit_at(
        "refs/heads/main",
        &[a, b],
        &[("only-on-side.md", Some("v1")), ("conflict.md", Some("merged"))],
        4_000,
        0,
        "merge side",
    );
    fixture.set_head("refs/heads/main");
    (fixture, m)
}

async fn attributed_times(head: Oid, fixture: &RepoFixture) -> Vec<(String, i64)> {
    let mut conn = test_cache_db().await;
    cold_sync(&mut conn, &fixture, head).await;
    sqlx::query_as("SELECT path, time FROM entry ORDER BY path;")
        .fetch_all(&mut conn)
        .await
        .expect("failed to read entries")
}

/// What each candidate rule attributes, so the choice is made against timestamps rather than
/// prose. Rule (B) is asserted below; the other columns record what the rejected rules give.
///
/// | path              | (A) any parent | (B) all parents | (C) first parent |
/// |-------------------|----------------|-----------------|------------------|
/// | `shared.md`       | 4000 (merge)   | 2000 (commit A) | 2000 (commit A)  |
/// | `only-on-side.md` | 4000 (merge)   | 3000 (commit B) | 4000 (merge)     |
/// | `conflict.md`     | 4000 (merge)   | 4000 (merge)    | 4000 (merge)     |
///
/// (B) is what this cache implements: git's TREESAME rule, and what `git log -- <path>` reports.
/// The merge is skipped for a path it did not actually author, and attribution falls through to
/// the commit that did. `conflict.md` stays at the merge -- that resolution really was authored
/// there, which is what separates (B) from simply ignoring merges.
///
/// (A) was the previous behaviour: diffed against *every* parent, so anything changed on either
/// side differed from at least one of them and was attributed to the merge. Merging a year-old
/// branch stamped today's date on every file it touched -- including files it never touched, as
/// `shared.md` shows.
#[tokio::test]
async fn merge_attribution_follows_the_treesame_rule() {
    let (fixture, head) = merge_fixture();
    let times = attributed_times(head, &fixture).await;

    assert_eq!(
        times,
        vec![
            // The merge resolved this into content matching neither parent, so it did author it.
            ("conflict.md".to_string(), 4_000),
            // Authored on the side branch; the merge is TREESAME to it here.
            ("only-on-side.md".to_string(), 3_000),
            // Authored on main; the merge never touched it.
            ("shared.md".to_string(), 2_000),
        ],
        "rule (B): a merge authors only what differs from every parent",
    );
}

/// A merge that is TREESAME to one parent at a path is where the rules diverge, so pin the
/// fixture's shape rather than trusting the diagram above.
#[test]
fn merge_fixture_has_the_shape_the_rules_are_distinguished_by() {
    let (fixture, m) = merge_fixture();
    let commit = fixture.repo.find_commit(m).unwrap();
    let (a, b) = (commit.parent_id(0).unwrap(), commit.parent_id(1).unwrap());

    // TREESAME to A at `shared.md`, and to B at `only-on-side.md`.
    assert_eq!(fixture.blob_at(m, "shared.md"), fixture.blob_at(a, "shared.md"));
    assert_eq!(fixture.blob_at(m, "only-on-side.md"), fixture.blob_at(b, "only-on-side.md"));
    // But different from the *other* parent in each case, which is why rule (A) claims both.
    assert_ne!(fixture.blob_at(m, "shared.md"), fixture.blob_at(b, "shared.md"));
    assert_ne!(fixture.blob_at(m, "only-on-side.md"), fixture.blob_at(a, "only-on-side.md"));
    // And TREESAME to neither at `conflict.md`: the merge genuinely authored that content.
    assert_ne!(fixture.blob_at(m, "conflict.md"), fixture.blob_at(a, "conflict.md"));
    assert_ne!(fixture.blob_at(m, "conflict.md"), fixture.blob_at(b, "conflict.md"));
}

// ---------------------------------------------------------------------------
// T5 — the single-generation schema
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_entry_table_holds_one_row_per_path() {
    // The previous schema keyed rows by (commit_id, path) and copied every row forward on each
    // commit, so the table grew without bound. `path` is now the primary key, so a second rebuild
    // cannot accumulate anything.
    let fixture = RepoFixture::new();
    let first = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[("a.md", Some("a0")), ("b.md", Some("b0"))],
        1_000,
        0,
        "base",
    );
    fixture.set_head("refs/heads/main");

    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, first).await.expect("first rebuild failed");
    assert_eq!(cached_paths(&mut conn).await, vec!["a.md", "b.md"]);

    // A second commit, then a full rebuild over the same table.
    let second = fixture.commit_at(
        "refs/heads/main",
        &[first],
        &[("a.md", Some("a1")), ("c.md", Some("c0"))],
        2_000,
        0,
        "more",
    );
    sync_to(&mut conn, &fixture, second).await.expect("second rebuild failed");

    assert_eq!(cached_paths(&mut conn).await, vec!["a.md", "b.md", "c.md"]);
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM entry;")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(rows, 3, "a rebuild must replace the generation, not add one");
}

#[tokio::test]
async fn a_rebuild_drops_paths_that_no_longer_exist() {
    let fixture = RepoFixture::new();
    let first = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[("keep.md", Some("k")), ("gone.md", Some("g"))],
        1_000,
        0,
        "base",
    );
    let second = fixture.commit_at("refs/heads/main", &[first], &[("gone.md", None)], 2_000, 0, "rm");
    fixture.set_head("refs/heads/main");

    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, first).await.unwrap();
    assert_eq!(cached_paths(&mut conn).await, vec!["gone.md", "keep.md"]);

    sync_to(&mut conn, &fixture, second).await.unwrap();
    assert_eq!(cached_paths(&mut conn).await, vec!["keep.md"]);
}

#[tokio::test]
async fn cached_rows_carry_the_blob_id_and_never_a_null_metadata() {
    let fixture = RepoFixture::new();
    let head = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[
            ("with-meta.md", Some("---\ntags: [x]\n---\n\n# Titled\n")),
            ("plain.md", Some("no frontmatter, no heading\n")),
        ],
        1_000,
        0,
        "base",
    );
    fixture.set_head("refs/heads/main");

    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, head).await.unwrap();

    let rows: Vec<(String, String, String, Option<String>)> =
        sqlx::query_as("SELECT path, blob_id, metadata, title FROM entry ORDER BY path;")
            .fetch_all(&mut conn)
            .await
            .unwrap();
    assert_eq!(rows.len(), 2);

    for (path, blob_id, metadata, _) in &rows {
        // The blob id must be the one actually in HEAD's tree: it is what lets a cold sync tell
        // an unchanged path from a changed one without any commit to diff against.
        let entry = fixture
            .repo
            .find_commit(head)
            .unwrap()
            .tree()
            .unwrap()
            .get_path(Path::new(path))
            .unwrap();
        assert_eq!(blob_id, &entry.id().to_string(), "{path} has the wrong blob id");

        // `metadata` is declared NOT NULL and absent metadata is stored as the JSON text "null",
        // which is what the row mapper's `serde_json::from_str` expects. A SQL NULL here would
        // panic it.
        assert!(!metadata.is_empty());
        serde_json::from_str::<Option<serde_yaml::Value>>(metadata)
            .expect("metadata must be valid JSON");
    }

    let (_, _, plain_meta, plain_title) = &rows[0];
    assert_eq!(plain_meta, "null");
    assert_eq!(plain_title.as_deref(), None);
}

#[tokio::test]
async fn a_row_schema_2_left_is_refilled_although_its_blob_is_unchanged() {
    // A sync reuses a row whose blob is unchanged, so a row derived before keys were named as
    // JSON names them would otherwise stay as it was.
    let fixture = RepoFixture::new();
    let head = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[("duplicate-key.md", Some("---\n1: a\n\"1\": b\n---\n"))],
        1_000,
        0,
        "base",
    );
    fixture.set_head("refs/heads/main");
    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, head).await.unwrap();
    // As moried left the row at schema 2.
    sqlx::query(r#"UPDATE entry SET metadata = '{"1":"a","1":"b"}';"#)
        .execute(&mut conn)
        .await
        .unwrap();
    sqlx::query("UPDATE cache_state SET value = 2 WHERE key = 'schema_version';")
        .execute(&mut conn)
        .await
        .unwrap();

    crate::init_cache_database(&mut conn).await.unwrap();
    sync_to(&mut conn, &fixture, head).await.unwrap();

    let metadata: String = sqlx::query_scalar("SELECT metadata FROM entry;")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(metadata, r#"{"1":"b"}"#);
}

#[tokio::test]
async fn a_subscription_keeps_its_browser_when_its_zone_column_goes() {
    // As moried left the table while each browser's alarms rang in that browser's zone.
    let opts = SqliteConnectOptions::from_str("sqlite::memory:").unwrap();
    let mut conn = SqliteConnection::connect_with(&opts).await.unwrap();
    sqlx::query("
            CREATE TABLE push_subscription (
                endpoint  TEXT PRIMARY KEY,
                p256dh    TEXT NOT NULL,
                auth      TEXT NOT NULL,
                zone      TEXT NOT NULL
            ) STRICT, WITHOUT ROWID;
        ")
        .execute(&mut conn)
        .await
        .unwrap();
    sqlx::query("INSERT INTO push_subscription VALUES ('https://push.example/abc', 'k', 'a', 'Asia/Tokyo');")
        .execute(&mut conn)
        .await
        .unwrap();

    // Twice, as every start does it.
    crate::init_cache_database(&mut conn).await.unwrap();
    crate::init_cache_database(&mut conn).await.unwrap();

    let rows: Vec<(String, String, String)> = sqlx::query_as("SELECT * FROM push_subscription;")
        .fetch_all(&mut conn)
        .await
        .unwrap();
    assert_eq!(rows, [("https://push.example/abc".to_owned(), "k".to_owned(), "a".to_owned())]);
}

#[tokio::test]
async fn image_descriptions_survive_gaining_their_failure_column() {
    // As moried left the table before it recorded why a description was given up.
    let opts = SqliteConnectOptions::from_str("sqlite::memory:").unwrap();
    let mut conn = SqliteConnection::connect_with(&opts).await.unwrap();
    sqlx::query("
            CREATE TABLE search_image_description (
                blob_id        TEXT NOT NULL,
                model          TEXT NOT NULL,
                prompt_version TEXT NOT NULL,
                preprocess     TEXT NOT NULL,
                detail         TEXT NOT NULL,
                description    TEXT,
                visible_text   TEXT,
                state          TEXT NOT NULL,
                last_attempt   INTEGER,
                next_retry     INTEGER,
                last_used      INTEGER NOT NULL,
                PRIMARY KEY (blob_id, model, prompt_version, preprocess, detail)
            ) STRICT;
            INSERT INTO search_image_description
                VALUES ('photo', 'm', 'p', 'pp', 'd', 'A cat', '', 'ready', 1, NULL, 1);
        ")
        .execute(&mut conn)
        .await
        .unwrap();

    // Twice, as every start does it.
    crate::init_cache_database(&mut conn).await.unwrap();
    crate::init_cache_database(&mut conn).await.unwrap();

    let rows: Vec<(String, Option<String>, Option<String>)> =
        sqlx::query_as("SELECT blob_id, description, failure FROM search_image_description;")
            .fetch_all(&mut conn)
            .await
            .unwrap();
    assert_eq!(rows, [("photo".to_owned(), Some("A cat".to_owned()), None)]);
}

#[tokio::test]
async fn items_given_up_before_a_fix_are_tried_once_more() {
    let opts = SqliteConnectOptions::from_str("sqlite::memory:").unwrap();
    let mut conn = SqliteConnection::connect_with(&opts).await.unwrap();
    crate::init_cache_database(&mut conn).await.unwrap();
    // As a cache written before the failure generation was recorded holds them.
    sqlx::query("DELETE FROM search_state WHERE key = 'failure_generation';")
        .execute(&mut conn)
        .await
        .unwrap();
    sqlx::query("
            INSERT INTO search_embedding VALUES
                ('given-up', 'h', 'm', 1, 't', NULL, NULL, 'failed', 1, NULL, 1),
                ('embedded', 'h', 'm', 1, 't', x'00', 1.0, 'ready', 1, NULL, 1);
            INSERT INTO search_image_description VALUES
                ('cut-off', 'm', 'p', 'pp', 'd', NULL, NULL, 'failed', 1, NULL, 1, 'cut off'),
                ('described', 'm', 'p', 'pp', 'd', 'a', '', 'ready', 1, NULL, 1, NULL),
                ('too-large', 'm', 'p', 'pp', 'd', NULL, NULL, 'too_large', 1, NULL, 1, '46 MP');
        ")
        .execute(&mut conn)
        .await
        .unwrap();
    let states = async |conn: &mut SqliteConnection| -> Vec<(String, String)> {
        sqlx::query_as(
            "SELECT passage_id, state FROM search_embedding
             UNION ALL SELECT blob_id, state FROM search_image_description ORDER BY 1;",
        )
        .fetch_all(conn)
        .await
        .unwrap()
    };

    crate::init_cache_database(&mut conn).await.unwrap();
    let pair = |id: &str, state: &str| (id.to_owned(), state.to_owned());
    assert_eq!(
        states(&mut conn).await,
        [
            pair("cut-off", "pending"),
            pair("described", "ready"),
            pair("embedded", "ready"),
            pair("given-up", "pending"),
            // No fix but a larger bound lets it through, and that is no generation's.
            pair("too-large", "too_large"),
        ],
    );

    // What fails again under the fix stays given up.
    sqlx::query("UPDATE search_image_description SET state = 'failed' WHERE blob_id = 'cut-off';")
        .execute(&mut conn)
        .await
        .unwrap();
    crate::init_cache_database(&mut conn).await.unwrap();
    assert_eq!(states(&mut conn).await[0], pair("cut-off", "failed"));
}

#[tokio::test]
async fn a_note_the_markdown_parser_panics_on_does_not_stop_a_sync() {
    // The first sync runs before moried listens, so a panic in it keeps moried from starting.
    let fixture = RepoFixture::new();
    let head = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[
            ("draft.md", Some("---\ntitle: x\n\n-")),
            ("fine.md", Some("# Fine\n")),
            ("task.md", Some("---\ntags: [work]\n---\n# Release notes\n\n1. ```\n- c\n")),
        ],
        1_000,
        0,
        "base",
    );
    fixture.set_head("refs/heads/main");

    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, head).await.unwrap();

    let rows: Vec<(String, String, Option<String>)> =
        sqlx::query_as("SELECT path, metadata, title FROM entry ORDER BY path;")
            .fetch_all(&mut conn)
            .await
            .unwrap();
    assert_eq!(
        rows,
        vec![
            ("draft.md".to_owned(), "null".to_owned(), None),
            ("fine.md".to_owned(), "null".to_owned(), Some("Fine".to_owned())),
            ("task.md".to_owned(), r#"{"tags":["work"]}"#.to_owned(), None),
        ],
    );
}

#[test]
fn a_fence_the_readers_find_in_different_places_is_unread() {
    let unread = |text: &str| crate::extract_listing(text.as_bytes(), "text/markdown").2;
    let one = |text: &str| {
        let found = unread(text);
        assert_eq!(found.len(), 1, "{text:?}: {found:?}");
        found[0].clone()
    };
    // Each reads the same to every reader.
    for text in [
        "---\ntags: [a]\n---\n# T\n",
        "---\r\ntags: [a]\r\n---\r\n# T\n",
        "# No frontmatter\n",
        "\u{feff}# A mark, but no frontmatter\n",
        "---\nan unclosed fence\n",
        // Nor does the listing find frontmatter where it finds no close.
        "\u{feff}---\nan unclosed fence after a mark\n",
        "--- \nan unclosed fence\n",
        "",
    ] {
        assert_eq!(unread(text), Vec::<String>::new(), "{text:?}");
    }
    // The listing reads the tags of each, and moried's tools find no frontmatter or read on.
    for text in ["\u{feff}---\ntags: [a]\n---\n", "--- \ntags: [a]\n---\n", "---\ntags: [a]\n---\t\n"] {
        let (metadata, _, _) = crate::extract_listing(text.as_bytes(), "text/markdown");
        assert_eq!(metadata.and_then(|metadata| metadata["tags"][0].as_str().map(str::to_owned)).as_deref(), Some("a"), "{text:?}");
    }
    assert!(one("\u{feff}---\ntags: [a]\n---\n").contains("byte order mark"));
    assert!(one("--- \ntags: [a]\n---\n").contains("opening `---`"));
    assert!(one("---\ntags: [a]\n---\t\n").contains("closing `---`"));
    assert!(one("---\ntags: [a]\n--- \n# T\n\n---\n").contains("closing `---`"));
    // Whether the listing then reads nothing or reads on, the tools end the block elsewhere.
    assert!(one("---\ntags: [a]\n...\n# T\n").contains("`...`"));
    assert!(unread("---\ntags: [a]\n...\nmore\n---\n")[0].contains("`...`"));
}

#[test]
fn a_key_the_listing_leaves_out_is_unread() {
    // The event every reader of the listing misses, and the note's own text still holds.
    let (metadata, _, unread) = crate::extract_listing(b"---\nevents:\n    ~:\n        start: 2026-01-01\n---\n", "text/markdown");
    assert_eq!(serde_json::to_string(&metadata).unwrap(), r#"{"events":{}}"#);
    assert_eq!(unread.len(), 1);
    assert!(unread[0].contains("a null key in `events`"), "{unread:?}");
}

/// What the editor's marks say of the same texts, in the same words: `frontmatter-unread.spec.ts`.
#[test]
fn what_is_unread_is_what_the_fixture_says() {
    let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!("../../fixtures/frontmatter/unread.json")).unwrap();
    for case in &cases {
        let (_, _, unread) = crate::extract_listing(case["text"].as_str().unwrap().as_bytes(), "text/markdown");
        assert_eq!(serde_json::to_value(unread).unwrap(), case["unread"], "{}", case["name"]);
    }
}

/// The editor marks these where they are, by `controlCharacters` in `frontmatter-unread.ts`, whose
/// tests read the same list.
#[test]
fn the_letters_no_frontmatter_is_read_with_are_the_fixtures() {
    let refused: Vec<[String; 2]> = serde_json::from_str(include_str!("../../fixtures/frontmatter/refused-letters.json")).unwrap();
    let refused: Vec<_> = refused
        .iter()
        .map(|range| range.each_ref().map(|code| u32::from_str_radix(code, 16).unwrap()))
        .collect();
    for letter in ('\0'..='\u{1ffff}').chain(['\u{10ffff}']) {
        let (metadata, _, _) = crate::extract_listing(format!("---\na: 1 #{letter}\n---\n").as_bytes(), "text/markdown");
        let is_refused = metadata.unwrap().get("error").is_some();
        let code = u32::from(letter);
        assert_eq!(is_refused, refused.iter().any(|&[first, last]| (first..=last).contains(&code)), "U+{code:04X}");
    }
}

#[tokio::test]
async fn the_listing_carries_what_is_unread_only_where_there_is_some() {
    let fixture = RepoFixture::new();
    let head = fixture.commit_bytes_at(
        "refs/heads/main",
        &[],
        &[
            ("dotted.md", Some(&b"---\ntags: [a]\n...\n"[..])),
            ("plain.md", Some(&b"---\ntags: [a]\n---\n"[..])),
        ],
        1_000,
        0,
        "base",
    );
    fixture.set_head("refs/heads/main");
    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, head).await.unwrap();

    let listed = sqlx::query("SELECT * FROM entry ORDER BY path;")
        .map(crate::models::row_to_list_entry)
        .fetch_all(&mut conn)
        .await
        .unwrap();
    assert_eq!(listed[0].unread.len(), 1);
    assert_eq!(serde_json::to_value(&listed[0]).unwrap()["unread"].as_array().map(Vec::len), Some(1));
    assert_eq!(serde_json::to_value(&listed[1]).unwrap().get("unread"), None);
}

/// A view changing what it lists, rather than a note it read, names the version it was drawn
/// from: the one a checked write takes, the blob's ID as the files API's ETag spells it.
#[tokio::test]
async fn each_listed_file_carries_its_version() {
    let fixture = RepoFixture::new();
    let head = fixture.commit_bytes_at(
        "refs/heads/main",
        &[],
        &[("note.md", Some(&b"# Note\n"[..])), ("plot.png", Some(&b"\x89PNG"[..]))],
        1_000,
        0,
        "base",
    );
    fixture.set_head("refs/heads/main");
    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, head).await.unwrap();

    let listed = sqlx::query("SELECT * FROM entry ORDER BY path;")
        .map(crate::models::row_to_list_entry)
        .fetch_all(&mut conn)
        .await
        .unwrap();
    for (entry, content) in listed.iter().zip([&b"# Note\n"[..], &b"\x89PNG"[..]]) {
        let blob = git2::Oid::hash_object(git2::ObjectType::Blob, content).unwrap();
        assert_eq!(entry.version, format!("\"{blob}\""), "{}", entry.path.display());
        assert_eq!(serde_json::to_value(entry).unwrap()["version"], format!("\"{blob}\""));
    }
}

#[tokio::test]
async fn a_file_that_is_not_utf8_text_is_listed_as_binary() {
    // By what it holds, as its name cannot say: a file with no extension may be either, and
    // `mime_guess` takes an Org note for Lotus Organizer.
    let fixture = RepoFixture::new();
    let head = fixture.commit_bytes_at(
        "refs/heads/main",
        &[],
        &[
            ("archive", Some(&b"PK\x03\x04\x14\x00\x00\x00\x08\x00\xb7"[..])),
            ("ideas.org", Some(&b"* Ideas\n"[..])),
            ("latin-1.txt", Some(&b"caf\xe9\n"[..])),
        ],
        1_000,
        0,
        "base",
    );
    fixture.set_head("refs/heads/main");
    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, head).await.unwrap();

    let listed = sqlx::query("SELECT * FROM entry ORDER BY path;")
        .map(crate::models::row_to_list_entry)
        .fetch_all(&mut conn)
        .await
        .unwrap();
    let binary: Vec<(&str, bool)> = listed.iter().map(|entry| (entry.path.to_str().unwrap(), entry.binary)).collect();
    assert_eq!(binary, vec![("archive", true), ("ideas.org", false), ("latin-1.txt", true)]);
    // Said only of what is binary, as most of the listing is not.
    assert_eq!(serde_json::to_value(&listed[0]).unwrap()["binary"], true);
    assert_eq!(serde_json::to_value(&listed[1]).unwrap().get("binary"), None);
}

#[tokio::test]
async fn a_cached_row_the_listing_cannot_read_is_listed_as_an_error() {
    // As a moried that wrote keys named alike as they came left the row.
    let mut conn = test_cache_db().await;
    for (path, metadata) in [("duplicate-key.md", r#"{"1":"a","1":"b"}"#), ("fine.md", r#"{"tags":["x"]}"#)] {
        sqlx::query("INSERT INTO entry VALUES (?, ?, 0, 'text/markdown', ?, NULL, 0, 0, 0, 0, '[]');")
            .bind(path)
            .bind(Oid::ZERO_SHA1.to_string())
            .bind(metadata)
            .execute(&mut conn)
            .await
            .unwrap();
    }

    let listed = sqlx::query("SELECT * FROM entry ORDER BY path;")
        .map(crate::models::row_to_list_entry)
        .fetch_all(&mut conn)
        .await
        .unwrap();
    let metadata = |index: usize| serde_json::to_value(&listed[index].metadata).unwrap();
    assert!(metadata(0).get("error").is_some(), "got {}", metadata(0));
    assert_eq!(metadata(1), serde_json::json!({"tags": ["x"]}));
}

#[tokio::test]
async fn frontmatter_json_cannot_hold_neither_stops_a_sync_nor_a_listing_read() {
    // The first sync runs before moried listens, so one that fails on a note keeps moried from
    // starting; a row the listing cannot read back fails every read of the whole listing.
    let deep = format!("---\na: {}{}\n---\n", "[".repeat(127), "]".repeat(127));
    let fixture = RepoFixture::new();
    let head = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[
            (
                "null-key.md",
                Some("---\ntags: [x]\nevents:\n  ~:\n    start: 2026-10-20\n  Meeting:\n    start: 2026-10-21\n---\n\n# Null key\n"),
            ),
            ("duplicate-key.md", Some("---\n1: a\n\"1\": b\n---\n")),
            ("deep.md", Some(&deep)),
        ],
        1_000,
        0,
        "base",
    );
    fixture.set_head("refs/heads/main");

    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, head).await.unwrap();

    let rows: Vec<(String, String, Option<String>)> =
        sqlx::query_as("SELECT path, metadata, title FROM entry ORDER BY path;")
            .fetch_all(&mut conn)
            .await
            .unwrap();
    let listed: Vec<(String, serde_json::Value, Option<String>)> = rows
        .into_iter()
        .map(|(path, metadata, title)| {
            // As the listing reads a row.
            let metadata: Option<serde_yaml::Value> = serde_json::from_str(&metadata)
                .unwrap_or_else(|e| panic!("{path}: the listing cannot read {metadata}: {e}"));
            (path, serde_json::to_value(metadata).unwrap(), title)
        })
        .collect();
    assert_eq!(listed[0].0, "deep.md");
    assert!(listed[0].1.get("error").is_some(), "got {}", listed[0].1);
    assert_eq!(listed[1], ("duplicate-key.md".to_owned(), serde_json::json!({"1": "b"}), None));
    assert_eq!(
        listed[2],
        (
            "null-key.md".to_owned(),
            serde_json::json!({"tags": ["x"], "events": {"Meeting": {"start": "2026-10-21"}}}),
            Some("Null key".to_owned()),
        ),
    );
}

// ---------------------------------------------------------------------------
// T4 — sync change sets
// ---------------------------------------------------------------------------

async fn cached_commit(conn: &mut SqliteConnection) -> Option<String> {
    sqlx::query_scalar("SELECT value FROM cache_state WHERE key = 'commit_id';")
        .fetch_optional(&mut *conn)
        .await
        .unwrap()
}

async fn time_of(conn: &mut SqliteConnection, path: &str) -> i64 {
    sqlx::query_scalar("SELECT time FROM entry WHERE path = ?;")
        .bind(path)
        .fetch_one(&mut *conn)
        .await
        .unwrap_or_else(|_| panic!("{path} is not in the cache"))
}

#[tokio::test]
async fn a_fast_forward_touches_only_what_changed() {
    let fixture = RepoFixture::new();
    let first = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[("a.md", Some("a0")), ("b.md", Some("b0"))],
        1_000,
        0,
        "base",
    );
    fixture.set_head("refs/heads/main");
    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, first).await.unwrap();

    let second = fixture.commit_at(
        "refs/heads/main",
        &[first],
        &[("a.md", Some("a1")), ("c.md", Some("c0"))],
        2_000,
        0,
        "edit a, add c",
    );
    sync_to(&mut conn, &fixture, second).await.unwrap();

    assert_eq!(cached_paths(&mut conn).await, vec!["a.md", "b.md", "c.md"]);
    assert_eq!(time_of(&mut conn, "a.md").await, 2_000);
    assert_eq!(time_of(&mut conn, "c.md").await, 2_000);
    // Untouched, so it keeps the time it was authored at.
    assert_eq!(time_of(&mut conn, "b.md").await, 1_000);
    assert_eq!(cached_commit(&mut conn).await.as_deref(), Some(second.to_string().as_str()));
}

#[tokio::test]
async fn a_deletion_drops_the_row() {
    let fixture = RepoFixture::new();
    let first = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[("keep.md", Some("k")), ("gone.md", Some("g"))],
        1_000,
        0,
        "base",
    );
    fixture.set_head("refs/heads/main");
    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, first).await.unwrap();

    let second =
        fixture.commit_at("refs/heads/main", &[first], &[("gone.md", None)], 2_000, 0, "rm");
    sync_to(&mut conn, &fixture, second).await.unwrap();

    assert_eq!(cached_paths(&mut conn).await, vec!["keep.md"]);
}

#[tokio::test]
async fn a_rewritten_history_with_the_same_tree_is_free() {
    // This is the property the whole force-push argument rests on. `diff_tree_to_tree` does not
    // care whether two commits share history, so a rewrite that preserves the tree -- a squash, a
    // reworded amend, a rebase that changed nothing -- produces an empty change set and costs one
    // tree comparison, not a rebuild.
    let fixture = RepoFixture::new();
    let base = fixture.commit_at("refs/heads/main", &[], &[("a.md", Some("a0"))], 1_000, 0, "base");
    let a = fixture.commit_at("refs/heads/main", &[base], &[("a.md", Some("a1"))], 2_000, 0, "edit");
    let head = fixture.commit_at("refs/heads/main", &[a], &[("b.md", Some("b0"))], 3_000, 0, "add b");
    fixture.set_head("refs/heads/main");

    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, head).await.unwrap();
    let times_before = (time_of(&mut conn, "a.md").await, time_of(&mut conn, "b.md").await);

    // Squash the same content onto `base`: a different commit, unreachable from the old head,
    // with a byte-identical tree.
    let squashed = fixture.commit_at(
        "refs/heads/rewritten",
        &[base],
        &[("a.md", Some("a1")), ("b.md", Some("b0"))],
        9_000,
        0,
        "squashed",
    );
    assert_eq!(
        fixture.repo.find_commit(squashed).unwrap().tree_id(),
        fixture.repo.find_commit(head).unwrap().tree_id(),
        "the fixture must produce an identical tree for this test to mean anything",
    );

    sync_to(&mut conn, &fixture, squashed).await.unwrap();

    // The label moved; nothing else did. The squash commit carries `a.md` and `b.md`, so on a
    // fast-forward they would be re-attributed -- but a rewritten history authored no content
    // here, and stamping the rewrite's time on every file it happened to carry is exactly the
    // churn the TREESAME rule exists to avoid.
    assert_eq!(cached_commit(&mut conn).await.as_deref(), Some(squashed.to_string().as_str()));
    assert_eq!(cached_paths(&mut conn).await, vec!["a.md", "b.md"]);
    assert_eq!(
        (time_of(&mut conn, "a.md").await, time_of(&mut conn, "b.md").await),
        times_before,
    );
}

#[tokio::test]
async fn a_rewritten_history_with_a_different_tree_syncs_by_tree_diff() {
    let fixture = RepoFixture::new();
    let base = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[("a.md", Some("a0")), ("b.md", Some("b0"))],
        1_000,
        0,
        "base",
    );
    let head = fixture.commit_at(
        "refs/heads/main",
        &[base],
        &[("a.md", Some("a1")), ("c.md", Some("c0"))],
        2_000,
        0,
        "edit",
    );
    fixture.set_head("refs/heads/main");
    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, head).await.unwrap();
    assert_eq!(cached_paths(&mut conn).await, vec!["a.md", "b.md", "c.md"]);

    // A diverged branch: `c.md` never existed there, `a.md` has different content.
    let other = fixture.commit_at(
        "refs/heads/other",
        &[base],
        &[("a.md", Some("a2"))],
        3_000,
        0,
        "diverged",
    );
    sync_to(&mut conn, &fixture, other).await.unwrap();

    assert_eq!(cached_paths(&mut conn).await, vec!["a.md", "b.md"]);
    assert_eq!(time_of(&mut conn, "a.md").await, 3_000);
    assert_eq!(time_of(&mut conn, "b.md").await, 1_000);
}

#[tokio::test]
async fn a_cold_sync_reuses_rows_whose_blob_is_unchanged() {
    // When the cached commit's object is gone -- force-push then gc -- there is no tree to diff
    // against, so the sync reconciles HEAD's tree against the stored blob ids instead. Rows whose
    // content is unchanged must be left completely alone, which is what makes a cold sync cheap
    // rather than a full rebuild.
    let fixture = RepoFixture::new();
    let base = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[("stable.md", Some("s")), ("edited.md", Some("e0"))],
        1_000,
        0,
        "base",
    );
    let head = fixture.commit_at(
        "refs/heads/main",
        &[base],
        &[("edited.md", Some("e1"))],
        2_000,
        0,
        "edit",
    );
    fixture.set_head("refs/heads/main");

    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, head).await.unwrap();

    // Mark the untouched row so it is possible to tell whether the sync rewrote it.
    sqlx::query("UPDATE entry SET time = 424242 WHERE path = 'stable.md';")
        .execute(&mut conn)
        .await
        .unwrap();

    // Forget which commit the rows describe, which is what losing the base object to a gc looks
    // like: the rows survive, but there is no commit left to diff against.
    sqlx::query("DELETE FROM cache_state WHERE key = 'commit_id';")
        .execute(&mut conn)
        .await
        .unwrap();
    crate::sync_cache_to(&mut conn, fixture.handle(), crate::CacheState::Cold(head))
        .await
        .unwrap();

    assert_eq!(
        time_of(&mut conn, "stable.md").await,
        424_242,
        "an unchanged blob must not be re-read, re-parsed or re-attributed",
    );
    assert_eq!(time_of(&mut conn, "edited.md").await, 2_000);
    assert_eq!(cached_commit(&mut conn).await.as_deref(), Some(head.to_string().as_str()));
}

#[tokio::test]
async fn a_cold_sync_drops_rows_that_are_no_longer_in_head() {
    let fixture = RepoFixture::new();
    let head = fixture.commit_at("refs/heads/main", &[], &[("a.md", Some("a"))], 1_000, 0, "base");
    fixture.set_head("refs/heads/main");

    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, head).await.unwrap();

    // A row for a path that HEAD does not contain, as a force-push to an older state would leave.
    sqlx::query(
        "INSERT INTO entry VALUES ('stale.md', 'deadbeef', 1, 'text/markdown', 'null', NULL, 1, 0, 0, 0, '[]');",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    sqlx::query("DELETE FROM cache_state WHERE key = 'commit_id';")
        .execute(&mut conn)
        .await
        .unwrap();

    crate::sync_cache_to(&mut conn, fixture.handle(), crate::CacheState::Cold(head))
        .await
        .unwrap();

    assert_eq!(cached_paths(&mut conn).await, vec!["a.md"]);
}

#[tokio::test]
async fn a_file_reverted_to_earlier_content_still_gets_the_newer_time() {
    // Found by comparing an incremental sync against a full rebuild. The blob was byte-identical at
    // both endpoints, so the tree diff reported nothing, but the file had been edited and reverted
    // in between and its recorded time stayed at the older edit. `git log -1 -- <path>` reports the
    // revert's time, and so must the cache.
    let fixture = RepoFixture::new();
    let base = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[("note.md", Some("original")), ("other.md", Some("x"))],
        1_000,
        0,
        "base",
    );
    fixture.set_head("refs/heads/main");

    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, base).await.unwrap();
    assert_eq!(time_of(&mut conn, "note.md").await, 1_000);

    // Edit it, then put the original content back.
    let edited =
        fixture.commit_at("refs/heads/main", &[base], &[("note.md", Some("edited"))], 2_000, 0, "edit");
    let reverted = fixture.commit_at(
        "refs/heads/main",
        &[edited],
        &[("note.md", Some("original"))],
        3_000,
        0,
        "revert",
    );
    assert_eq!(
        fixture.blob_at(reverted, "note.md"),
        fixture.blob_at(base, "note.md"),
        "the point of this test is that the endpoints are identical",
    );

    sync_to(&mut conn, &fixture, reverted).await.unwrap();

    assert_eq!(
        time_of(&mut conn, "note.md").await,
        3_000,
        "the revert authored this content and must own its time",
    );
    // A file untouched across the window keeps its original time, as before.
    assert_eq!(time_of(&mut conn, "other.md").await, 1_000);
}

#[tokio::test]
async fn a_file_added_then_deleted_within_the_window_is_not_resurrected() {
    // `paths_touched_since` is deliberately liberal, so a path that came and went inside the
    // window is in the touched set but absent from HEAD. It must not be inserted.
    let fixture = RepoFixture::new();
    let base = fixture.commit_at("refs/heads/main", &[], &[("keep.md", Some("k"))], 1_000, 0, "base");
    fixture.set_head("refs/heads/main");
    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, base).await.unwrap();

    let added =
        fixture.commit_at("refs/heads/main", &[base], &[("temp.md", Some("t"))], 2_000, 0, "add");
    let removed =
        fixture.commit_at("refs/heads/main", &[added], &[("temp.md", None)], 3_000, 0, "rm");
    sync_to(&mut conn, &fixture, removed).await.unwrap();

    assert_eq!(cached_paths(&mut conn).await, vec!["keep.md"]);
}

#[tokio::test]
async fn syncing_to_a_commit_the_cache_already_describes_does_nothing() {
    // A mutation nudges the writer, and the read that follows nudges again from the same reading
    // taken before the first sync landed. Both name a commit the cache has since reached, so the
    // second must be a no-op rather than redoing the diff and rewriting rows.
    let fixture = RepoFixture::new();
    let head = fixture.commit_at("refs/heads/main", &[], &[("a.md", Some("a"))], 1_000, 0, "base");
    fixture.set_head("refs/heads/main");

    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, head).await.unwrap();

    // A marker that a redundant sync would overwrite.
    sqlx::query("UPDATE entry SET time = 424242 WHERE path = 'a.md';")
        .execute(&mut conn)
        .await
        .unwrap();

    // Replay a stale request naming a commit already reached.
    crate::sync_cache_to(&mut conn, fixture.handle(), crate::CacheState::Cold(head))
        .await
        .unwrap();

    assert_eq!(time_of(&mut conn, "a.md").await, 424_242);
}

// ---------------------------------------------------------------------------
// T4b — bulk commits author nothing
// ---------------------------------------------------------------------------

/// Two notes edited at 1,000 and 2,000, then rewritten together at 3,000 by `message`.
fn history_with_a_bulk_rewrite(fixture: &RepoFixture, message: &str) -> Oid {
    let first = fixture.commit_at("refs/heads/main", &[], &[("a.md", Some("a0"))], 1_000, 0, "a");
    let second =
        fixture.commit_at("refs/heads/main", &[first], &[("b.md", Some("b0"))], 2_000, 0, "b");
    let bulk = fixture.commit_at(
        "refs/heads/main",
        &[second],
        &[("a.md", Some("a1")), ("b.md", Some("b1"))],
        3_000,
        0,
        message,
    );
    fixture.set_head("refs/heads/main");
    bulk
}

#[tokio::test]
async fn a_migration_leaves_each_file_its_last_own_edit() {
    let fixture = RepoFixture::new();
    let head = history_with_a_bulk_rewrite(
        &fixture,
        "chore: migrate notes\n\nMory-Migration: rename-a-key\n",
    );

    let mut conn = test_cache_db().await;
    cold_sync(&mut conn, &fixture, head).await;

    assert_eq!(time_of(&mut conn, "a.md").await, 1_000);
    assert_eq!(time_of(&mut conn, "b.md").await, 2_000);
}

#[tokio::test]
async fn maintenance_is_skipped_like_a_migration_whatever_the_key_case() {
    let fixture = RepoFixture::new();
    let head = history_with_a_bulk_rewrite(
        &fixture,
        "Optimize PNGs\n\nmory-maintenance: oxipng\n",
    );

    let mut conn = test_cache_db().await;
    cold_sync(&mut conn, &fixture, head).await;

    assert_eq!(time_of(&mut conn, "a.md").await, 1_000);
    assert_eq!(time_of(&mut conn, "b.md").await, 2_000);
}

#[tokio::test]
async fn a_marker_among_other_trailers_still_marks_the_commit() {
    // The trailer block is the message's last paragraph, in any order: the key need not be its
    // last line, nor the only trailer there.
    let fixture = RepoFixture::new();
    let head = history_with_a_bulk_rewrite(
        &fixture,
        "fix: correct the tags\n\nMory-Maintenance: tags-as-strings\nAssisted-by: Claude\n",
    );

    let mut conn = test_cache_db().await;
    cold_sync(&mut conn, &fixture, head).await;

    assert_eq!(time_of(&mut conn, "a.md").await, 1_000);
    assert_eq!(time_of(&mut conn, "b.md").await, 2_000);
}

#[tokio::test]
async fn a_trailer_key_mentioned_outside_the_trailers_marks_nothing() {
    // The key in the body's middle paragraph is prose, not a trailer: the commit is the user's.
    let fixture = RepoFixture::new();
    let head = history_with_a_bulk_rewrite(
        &fixture,
        "Edit both\n\nMory-Migration: is what I will not call this.\n\nJust two edits.\n",
    );

    let mut conn = test_cache_db().await;
    cold_sync(&mut conn, &fixture, head).await;

    assert_eq!(time_of(&mut conn, "a.md").await, 3_000);
    assert_eq!(time_of(&mut conn, "b.md").await, 3_000);
}

#[tokio::test]
async fn an_incremental_sync_over_a_migration_keeps_the_earlier_times() {
    let fixture = RepoFixture::new();
    let first = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[("a.md", Some("a0")), ("b.md", Some("b0"))],
        1_000,
        0,
        "both",
    );
    fixture.set_head("refs/heads/main");
    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, first).await.unwrap();

    let bulk = fixture.commit_at(
        "refs/heads/main",
        &[first],
        &[("a.md", Some("a1")), ("b.md", Some("b1"))],
        2_000,
        0,
        "Migrate\n\nMory-Migration: x\n",
    );
    let edit =
        fixture.commit_at("refs/heads/main", &[bulk], &[("b.md", Some("b2"))], 3_000, 0, "edit b");
    sync_to(&mut conn, &fixture, edit).await.unwrap();

    assert_eq!(time_of(&mut conn, "a.md").await, 1_000, "only the migration touched a.md since");
    assert_eq!(time_of(&mut conn, "b.md").await, 3_000, "an edit after a migration still counts");
}

#[tokio::test]
async fn a_migration_rename_hands_the_file_its_old_name_s_time() {
    let fixture = RepoFixture::new();
    let content = "# A note long enough for similarity\n\nwith a body that stays the same.\n";
    let first =
        fixture.commit_at("refs/heads/main", &[], &[("note", Some(content))], 1_000, 0, "add");
    let renamed = fixture.commit_at(
        "refs/heads/main",
        &[first],
        &[("note", None), ("note.md", Some(content))],
        2_000,
        0,
        "Append .md\n\nMory-Migration: md-suffix\n",
    );
    fixture.set_head("refs/heads/main");

    let mut conn = test_cache_db().await;
    cold_sync(&mut conn, &fixture, renamed).await;

    assert_eq!(time_of(&mut conn, "note.md").await, 1_000);
}

#[tokio::test]
async fn a_file_only_bulk_commits_wrote_takes_the_newest_of_them() {
    // No user edit to fall back to: the newest bulk commit is the truest time there is, and
    // certainly truer than HEAD's.
    let fixture = RepoFixture::new();
    let root = fixture.commit_at("refs/heads/main", &[], &[("x.md", Some("x"))], 1_000, 0, "root");
    let created = fixture.commit_at(
        "refs/heads/main",
        &[root],
        &[("generated.md", Some("g0")), ("x.md", Some("x1"))],
        2_000,
        0,
        "Generate\n\nMory-Migration: generate\n",
    );
    let rewritten = fixture.commit_at(
        "refs/heads/main",
        &[created],
        &[("generated.md", Some("g1")), ("x.md", Some("x2"))],
        3_000,
        0,
        "Rewrite\n\nMory-Maintenance: reformat\n",
    );
    let head =
        fixture.commit_at("refs/heads/main", &[rewritten], &[("y.md", Some("y"))], 4_000, 0, "y");
    fixture.set_head("refs/heads/main");

    let mut conn = test_cache_db().await;
    cold_sync(&mut conn, &fixture, head).await;

    assert_eq!(time_of(&mut conn, "generated.md").await, 3_000);
    assert_eq!(time_of(&mut conn, "x.md").await, 1_000);
    assert_eq!(time_of(&mut conn, "y.md").await, 4_000);
}

#[tokio::test]
async fn a_moved_file_keeps_the_time_of_its_last_edit() {
    // As the web app renames a note, or moves a task under another: one commit deletes the old
    // path and adds the new one with the same blob.
    let fixture = RepoFixture::new();
    let first =
        fixture.commit_at("refs/heads/main", &[], &[("old.md", Some("body"))], 1_000, 0, "add");
    let moved = fixture.commit_at(
        "refs/heads/main",
        &[first],
        &[("old.md", None), ("dir/new.md", Some("body"))],
        2_000,
        0,
        "Rename old.md to dir/new.md",
    );
    fixture.set_head("refs/heads/main");

    let mut conn = test_cache_db().await;
    cold_sync(&mut conn, &fixture, moved).await;
    assert_eq!(time_of(&mut conn, "dir/new.md").await, 1_000);
}

#[tokio::test]
async fn an_incremental_sync_over_a_move_keeps_the_old_time() {
    let fixture = RepoFixture::new();
    let first = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[("a.md", Some("a")), ("b.md", Some("b"))],
        1_000,
        0,
        "add",
    );
    fixture.set_head("refs/heads/main");
    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, first).await.unwrap();

    let edited =
        fixture.commit_at("refs/heads/main", &[first], &[("a.md", Some("a1"))], 2_000, 0, "edit a");
    let moved = fixture.commit_at(
        "refs/heads/main",
        &[edited],
        &[("a.md", None), ("x/a.md", Some("a1")), ("b.md", None), ("x/b.md", Some("b"))],
        3_000,
        0,
        "Move both under x/",
    );
    sync_to(&mut conn, &fixture, moved).await.unwrap();

    assert_eq!(time_of(&mut conn, "x/a.md").await, 2_000);
    assert_eq!(time_of(&mut conn, "x/b.md").await, 1_000);
}

#[tokio::test]
async fn a_rename_that_changes_the_content_is_an_edit() {
    let fixture = RepoFixture::new();
    let first =
        fixture.commit_at("refs/heads/main", &[], &[("old.md", Some("body"))], 1_000, 0, "add");
    let renamed = fixture.commit_at(
        "refs/heads/main",
        &[first],
        &[("old.md", None), ("new.md", Some("body, edited"))],
        2_000,
        0,
        "rename and edit",
    );
    fixture.set_head("refs/heads/main");

    let mut conn = test_cache_db().await;
    cold_sync(&mut conn, &fixture, renamed).await;
    assert_eq!(time_of(&mut conn, "new.md").await, 2_000);
}

#[tokio::test]
async fn a_moved_file_a_migration_wrote_keeps_the_migration_s_time() {
    // The move hands the file back to its old name, whose last writer was a migration: that
    // migration's time is the truest there is, not the move's.
    let fixture = RepoFixture::new();
    let root = fixture.commit_at("refs/heads/main", &[], &[("x.md", Some("x"))], 1_000, 0, "root");
    let generated = fixture.commit_at(
        "refs/heads/main",
        &[root],
        &[("plan.md", Some("p")), ("x.md", Some("x1"))],
        2_000,
        0,
        "Generate\n\nMory-Migration: plans\n",
    );
    let moved = fixture.commit_at(
        "refs/heads/main",
        &[generated],
        &[("plan.md", None), ("plans/plan.md", Some("p"))],
        3_000,
        0,
        "move",
    );
    fixture.set_head("refs/heads/main");

    let mut conn = test_cache_db().await;
    cold_sync(&mut conn, &fixture, moved).await;
    assert_eq!(time_of(&mut conn, "plans/plan.md").await, 2_000);
}

/// One side of a merge moves `a.md` to `b.md` while the other edits `a.md`, and the merge keeps
/// both, so HEAD's `a.md` and the name `b.md` is followed back to are one name with two contents.
async fn a_move_beside_an_edit_of_its_old_name(move_first: bool) -> (i64, i64) {
    let fixture = RepoFixture::new();
    let base = fixture.commit_at("refs/heads/main", &[], &[("a.md", Some("a0"))], 1_000, 0, "add");
    let moved = fixture.commit_at(
        "refs/heads/moved",
        &[base],
        &[("a.md", None), ("b.md", Some("a0"))],
        2_000,
        0,
        "Rename a.md to b.md",
    );
    let edited =
        fixture.commit_at("refs/heads/edited", &[base], &[("a.md", Some("a1"))], 3_000, 0, "edit a");
    let parents = match move_first {
        true => [moved, edited],
        false => [edited, moved],
    };
    let merged = fixture.commit_at(
        "refs/heads/merged",
        &parents,
        &[("a.md", Some("a1")), ("b.md", Some("a0"))],
        4_000,
        0,
        "merge",
    );
    fixture.set_head("refs/heads/merged");

    let mut conn = test_cache_db().await;
    cold_sync(&mut conn, &fixture, merged).await;
    (time_of(&mut conn, "a.md").await, time_of(&mut conn, "b.md").await)
}

#[tokio::test]
async fn a_move_on_one_side_of_a_merge_is_not_dated_by_an_edit_on_the_other() {
    // Whichever side the walk visits first, the edit wrote `a.md` and only the base wrote what
    // `b.md` holds. Keyed by name alone, the moved file waited for `a.md` beside HEAD's own, and
    // took the edit's time whenever the move was visited before the edit.
    for move_first in [true, false] {
        assert_eq!(
            a_move_beside_an_edit_of_its_old_name(move_first).await,
            (3_000, 1_000),
            "with the move as parent {}",
            if move_first { 1 } else { 2 },
        );
    }
}

#[tokio::test]
async fn an_incremental_sync_dates_a_moved_file_by_what_the_cache_recorded() {
    // A move is followed back to the old name, and the cache already dated the old name: walking
    // on from the commit it describes would find that time again, after as much of the history
    // as no one has edited the note in. The mark proves the walk stopped there.
    let fixture = RepoFixture::new();
    let first = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[("old.md", Some("body")), ("other.md", Some("x"))],
        1_000,
        0,
        "add",
    );
    fixture.set_head("refs/heads/main");
    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, first).await.unwrap();
    sqlx::query("UPDATE entry SET time = 424242 WHERE path = 'old.md';")
        .execute(&mut conn)
        .await
        .unwrap();

    let moved = fixture.commit_at(
        "refs/heads/main",
        &[first],
        &[("old.md", None), ("dir/new.md", Some("body"))],
        2_000,
        0,
        "Rename old.md to dir/new.md",
    );
    sync_to(&mut conn, &fixture, moved).await.unwrap();

    assert_eq!(time_of(&mut conn, "dir/new.md").await, 424_242);
}

#[tokio::test]
async fn an_incremental_sync_over_a_second_bulk_rewrite_dates_as_a_cold_one() {
    // The cache recorded the first bulk commit's time for a file only bulk commits wrote. The
    // second one owns it now, which the row says by `bulk_only`.
    let fixture = RepoFixture::new();
    let root = fixture.commit_at("refs/heads/main", &[], &[("x.md", Some("x"))], 1_000, 0, "root");
    let created = fixture.commit_at(
        "refs/heads/main",
        &[root],
        &[("generated.md", Some("g0"))],
        2_000,
        0,
        "Generate\n\nMory-Migration: generate\n",
    );
    fixture.set_head("refs/heads/main");
    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, created).await.unwrap();
    assert_eq!(time_of(&mut conn, "generated.md").await, 2_000);

    let rewritten = fixture.commit_at(
        "refs/heads/main",
        &[created],
        &[("generated.md", Some("g1"))],
        3_000,
        0,
        "Rewrite\n\nMory-Maintenance: reformat\n",
    );
    sync_to(&mut conn, &fixture, rewritten).await.unwrap();

    assert_eq!(time_of(&mut conn, "generated.md").await, 3_000);
}

/// Overwrite the time the cache recorded for `path`, and whether only bulk commits wrote it.
async fn set_recorded_time(conn: &mut SqliteConnection, path: &str, time: i64, bulk_only: bool) {
    sqlx::query("UPDATE entry SET time = ?, bulk_only = ? WHERE path = ?;")
        .bind(time)
        .bind(bulk_only)
        .bind(path)
        .execute(&mut *conn)
        .await
        .expect("failed to overwrite a recorded time");
}

#[tokio::test]
async fn an_incremental_sync_over_a_migration_takes_the_recorded_rows() {
    // A migration rewrites files whose last real edit is far back. The rows the cache holds say
    // when that was, and whether a real edit made it, so the walk stops at the cache's commit
    // rather than going back through the history again for each file. Times no commit in the
    // history carries show that the rows are what answered.
    let fixture = RepoFixture::new();
    let first = fixture.commit_at(
        "refs/heads/main",
        &[],
        &[("edited.md", Some("e0")), ("generated.md", Some("g0"))],
        1_000,
        0,
        "add",
    );
    fixture.set_head("refs/heads/main");
    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, first).await.unwrap();
    set_recorded_time(&mut conn, "edited.md", 111, false).await;
    set_recorded_time(&mut conn, "generated.md", 222, true).await;

    let migrated = fixture.commit_at(
        "refs/heads/main",
        &[first],
        &[("edited.md", Some("e1")), ("generated.md", Some("g1"))],
        3_000,
        0,
        "Migrate\n\nMory-Migration: x\n",
    );
    sync_to(&mut conn, &fixture, migrated).await.unwrap();

    assert_eq!(time_of(&mut conn, "edited.md").await, 111, "a real edit's time stands");
    assert_eq!(time_of(&mut conn, "generated.md").await, 3_000, "the newest bulk commit owns it");
}

#[tokio::test]
async fn a_stale_base_does_not_lend_the_walk_rows_of_a_later_commit() {
    // `old.md` moves to `new.md`, then a copy of it is made under the old name. A request still
    // naming the commit before the move as its base reaches a cache already past the copy, whose
    // row for `old.md` dates the copy: `new.md` must not take that time.
    let fixture = RepoFixture::new();
    let base = fixture.commit_at("refs/heads/main", &[], &[("old.md", Some("body"))], 1_000, 0, "add");
    let moved = fixture.commit_at(
        "refs/heads/main",
        &[base],
        &[("old.md", None), ("new.md", Some("body"))],
        2_000,
        0,
        "Rename old.md to new.md",
    );
    let copied =
        fixture.commit_at("refs/heads/main", &[moved], &[("old.md", Some("body"))], 3_000, 0, "copy");
    fixture.set_head("refs/heads/main");
    let mut conn = test_cache_db().await;
    sync_to(&mut conn, &fixture, base).await.unwrap();
    sync_to(&mut conn, &fixture, copied).await.unwrap();
    assert_eq!(time_of(&mut conn, "old.md").await, 3_000);

    let head =
        fixture.commit_at("refs/heads/main", &[copied], &[("other.md", Some("o"))], 4_000, 0, "o");
    crate::sync_cache_to(&mut conn, fixture.handle(), crate::CacheState::Behind { base, head })
        .await
        .unwrap();

    assert_eq!(time_of(&mut conn, "new.md").await, 1_000);
}

#[test]
fn a_delta_is_served_only_to_a_listing_of_this_schema() {
    use crate::v2::{delta_base, EntriesQuery};
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let query = |since: Option<&str>, schema: Option<i64>| EntriesQuery {
        since: since.map(str::to_owned),
        schema,
    };

    assert_eq!(
        delta_base(&query(Some(commit), Some(crate::ENTRY_SCHEMA_VERSION))),
        Some(Oid::from_str(commit).unwrap()),
    );
    // A listing an older moried served, or one that never said its schema, starts again.
    assert_eq!(delta_base(&query(Some(commit), Some(crate::ENTRY_SCHEMA_VERSION - 1))), None);
    assert_eq!(delta_base(&query(Some(commit), None)), None);
    assert_eq!(delta_base(&query(None, Some(crate::ENTRY_SCHEMA_VERSION))), None);
}

// ---------------------------------------------------------------------------
// T7 — iCalendar parsing and expansion
//
// The fixtures are cut down from two feeds fetched live: Google's public "Rust releases" calendar,
// which happens to exercise TZID, RRULE, EXDATE and RECURRENCE-ID at once, and 日本の祝日, which is
// all-day throughout.
// ---------------------------------------------------------------------------

use chrono::{DateTime, FixedOffset};

fn window(from: &str, to: &str) -> (DateTime<FixedOffset>, DateTime<FixedOffset>) {
    crate::ical::parse_window(from, to).expect("the window should parse")
}

fn calendar_of(events: &str) -> icalendar::Calendar {
    let ics = format!(
        "BEGIN:VCALENDAR\r\nPRODID:-//Test//EN\r\nVERSION:2.0\r\nX-WR-TIMEZONE:Asia/Tokyo\r\n{events}END:VCALENDAR\r\n"
    );
    crate::ical::parse_calendar(&ics).expect("the fixture should parse")
}

fn starts(expansion: &crate::ical::Expansion) -> Vec<String> {
    expansion.events.iter().map(|e| e.start.clone()).collect()
}

const RUST_SERIES: &str = "\
BEGIN:VEVENT\r
DTSTART;TZID=America/Los_Angeles:20150625T100000\r
DTEND;TZID=America/Los_Angeles:20150625T110000\r
RRULE:FREQ=WEEKLY;INTERVAL=6;BYDAY=TH\r
EXDATE;TZID=America/Los_Angeles:20200130T100000\r
UID:poms@google.com\r
SUMMARY:Rust release\r
END:VEVENT\r
";

#[test]
fn a_timed_event_keeps_its_own_offset() {
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;TZID=America/Los_Angeles:20150625T100000\r\n\
         DTEND;TZID=America/Los_Angeles:20150625T110000\r\nUID:one@example\r\n\
         SUMMARY:Once\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2015-06-01", "2015-07-01");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    // 10:00 in Los Angeles in June is -07:00, and the offset travels with the value.
    assert_eq!(starts(&expansion), vec!["2015-06-25 10:00:00-07:00"]);
    assert_eq!(expansion.events[0].end.as_deref(), Some("2015-06-25 11:00:00-07:00"));
    assert_eq!(expansion.events[0].name, "Once");
}

#[test]
fn an_all_day_event_spans_one_day_not_two() {
    // DTEND is exclusive in iCal -- the 12th for a holiday on the 11th -- and mory's is inclusive.
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20210211\r\nDTEND;VALUE=DATE:20210212\r\n\
         UID:holiday@example\r\nSUMMARY:建国記念の日\r\nDESCRIPTION:祝日\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2021-02-01", "2021-02-28");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert_eq!(starts(&expansion), vec!["2021-02-11"]);
    assert_eq!(expansion.events[0].end.as_deref(), Some("2021-02-11"));
    assert_eq!(expansion.events[0].note.as_deref(), Some("祝日"));
}

#[test]
fn a_duration_stands_in_for_a_missing_end() {
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;TZID=Asia/Tokyo:20240501T090000\r\nDURATION:PT1H30M\r\n\
         UID:dur@example\r\nSUMMARY:Meeting\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2024-05-01", "2024-05-02");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert_eq!(expansion.events[0].end.as_deref(), Some("2024-05-01 10:30:00+09:00"));
}

#[test]
fn a_rule_is_expanded_into_the_window_only() {
    let calendar = calendar_of(RUST_SERIES);
    let (from, to) = window("2015-06-01", "2015-10-01");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    // Every six weeks on a Thursday, from 2015-06-25.
    assert_eq!(
        starts(&expansion),
        vec![
            "2015-06-25 10:00:00-07:00",
            "2015-08-06 10:00:00-07:00",
            "2015-09-17 10:00:00-07:00",
        ],
    );
}

#[test]
fn an_exdate_removes_its_occurrence_and_reaches_the_series() {
    let calendar = calendar_of(RUST_SERIES);
    // Wide enough to hold the occurrences either side of the excluded one, so what is missing is
    // visible as a gap rather than as an empty result.
    let (from, to) = window("2019-12-01", "2020-04-01");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert_eq!(
        starts(&expansion),
        vec!["2019-12-19 10:00:00-08:00", "2020-03-12 10:00:00-07:00"],
        "2020-01-30 falls on the rule and the EXDATE takes it out",
    );

    // ...and conversion is told, so a converted series keeps the same gap.
    let series = &expansion.series["poms@google.com"];
    assert_eq!(series.exclusions, vec!["2020-01-30 10:00:00-08:00"]);
}

#[test]
fn a_series_with_nothing_in_the_window_is_not_described_at_all() {
    // `series` exists so the popup can convert what is on screen. A feed of hundreds of one-off
    // events would otherwise describe every one of them on every request.
    let calendar = calendar_of(RUST_SERIES);
    // Narrower than the rule's six-week period, so it cannot contain an occurrence.
    let (from, to) = window("2016-01-01", "2016-01-05");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert!(expansion.events.is_empty());
    assert!(expansion.series.is_empty());
}

#[test]
fn a_recurrence_id_override_replaces_that_occurrence_only() {
    let calendar = calendar_of(&format!(
        "{RUST_SERIES}\
         BEGIN:VEVENT\r\nDTSTART;TZID=America/Los_Angeles:20150806T100000\r\n\
         DTEND;TZID=America/Los_Angeles:20150806T110000\r\n\
         RECURRENCE-ID;TZID=America/Los_Angeles:20150806T100000\r\n\
         UID:poms@google.com\r\nSUMMARY:Rust release: 1.2 stable\r\nEND:VEVENT\r\n",
    ));
    let (from, to) = window("2015-06-01", "2015-10-01");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    let names: Vec<_> = expansion.events.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["Rust release", "Rust release: 1.2 stable", "Rust release"]);

    // ...and conversion is told about it, so a converted series keeps the renamed occurrence.
    let series = &expansion.series["poms@google.com"];
    assert_eq!(series.overrides.len(), 1);
    assert_eq!(series.overrides[0].name.as_deref(), Some("Rust release: 1.2 stable"));
}

/// A converted series carries every override, not only those the window happened to show.
///
/// Regression: these were collected while walking the occurrences inside the window, so converting
/// the Rust series from a June 2015 view wrote one override and silently dropped the renamed 1.2
/// and 1.3 releases -- the very titles that made those occurrences worth keeping.
#[test]
fn a_series_carries_every_override_whatever_the_window_shows() {
    let calendar = calendar_of(&format!(
        "{RUST_SERIES}\
         BEGIN:VEVENT\r\nDTSTART;TZID=America/Los_Angeles:20150806T100000\r\n\
         DTEND;TZID=America/Los_Angeles:20150806T110000\r\n\
         RECURRENCE-ID;TZID=America/Los_Angeles:20150806T100000\r\n\
         UID:poms@google.com\r\nSUMMARY:Rust release: 1.2 stable\r\nEND:VEVENT\r\n\
         BEGIN:VEVENT\r\nDTSTART;TZID=America/Los_Angeles:20150917T100000\r\n\
         DTEND;TZID=America/Los_Angeles:20150917T110000\r\n\
         RECURRENCE-ID;TZID=America/Los_Angeles:20150917T100000\r\n\
         UID:poms@google.com\r\nSUMMARY:Rust release: 1.3 stable\r\nEND:VEVENT\r\n",
    ));

    // A window holding only the first occurrence, as a June 2015 month view would.
    let (from, to) = window("2015-06-01", "2015-06-30");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert_eq!(starts(&expansion).len(), 1, "only June is drawn");

    let overrides = &expansion.series["poms@google.com"].overrides;
    let names: Vec<_> = overrides.iter().filter_map(|o| o.name.as_deref()).collect();
    assert_eq!(names, vec!["Rust release: 1.2 stable", "Rust release: 1.3 stable"]);
    // Named in the series' own zone, so they line up with the occurrences they replace.
    assert_eq!(overrides[0].at, "2015-08-06 10:00:00-07:00");
}

#[test]
fn a_cancelled_override_removes_its_occurrence() {
    // Google deletes a single occurrence this way as readily as with an EXDATE.
    let calendar = calendar_of(&format!(
        "{RUST_SERIES}\
         BEGIN:VEVENT\r\nDTSTART;TZID=America/Los_Angeles:20150806T100000\r\n\
         RECURRENCE-ID;TZID=America/Los_Angeles:20150806T100000\r\n\
         STATUS:CANCELLED\r\nUID:poms@google.com\r\nSUMMARY:Rust release\r\nEND:VEVENT\r\n",
    ));
    let (from, to) = window("2015-06-01", "2015-10-01");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert_eq!(
        starts(&expansion),
        vec!["2015-06-25 10:00:00-07:00", "2015-09-17 10:00:00-07:00"],
    );

    // Both ways of deleting an occurrence reach the series as an exclusion, and a series carries
    // all of them rather than only the ones the current window happens to cover -- converting it
    // has to describe the whole series, not the part being looked at.
    let exclusions = &expansion.series["poms@google.com"].exclusions;
    assert_eq!(exclusions.len(), 2, "the fixture's own EXDATE, plus the cancelled occurrence");
    assert!(exclusions.iter().any(|e| e.starts_with("2015-08-06")), "{exclusions:?}");
    assert!(exclusions.iter().any(|e| e.starts_with("2020-01-30")), "{exclusions:?}");
}

#[test]
fn every_occurrence_carries_a_recurrence_id() {
    // Not only the ones the feed marks: a note converted from one occurrence records this to say
    // which occurrence it claims, and without it a rule-generated occurrence could never be
    // shadowed.
    let calendar = calendar_of(RUST_SERIES);
    let (from, to) = window("2015-06-01", "2015-10-01");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    for event in &expansion.events {
        assert_eq!(event.recurrence_id, event.start);
        assert_eq!(event.uid, "poms@google.com");
        assert_eq!(event.calendar, "cal");
    }
}

#[test]
fn a_rule_becomes_the_dialect_including_its_week_start() {
    // Google emits WKST=SU on nearly every weekly rule with an interval, while rrule defaults to
    // Monday. Dropping it would import a rule that means something else.
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;TZID=America/Los_Angeles:20150625T100000\r\n\
         RRULE:FREQ=WEEKLY;INTERVAL=6;BYDAY=TH;WKST=SU\r\nUID:w@example\r\n\
         SUMMARY:Rust release\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2015-06-01", "2015-07-01");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    let repeat = expansion.series["w@example"].repeat.as_ref().expect("expressible");
    assert_eq!(repeat.freq, "weekly");
    assert_eq!(repeat.interval, Some(6));
    assert_eq!(repeat.byday, vec!["thu"]);
    assert_eq!(repeat.wkst.as_deref(), Some("sun"));
    // The zone, by name: the series crosses a daylight-saving change, which an offset cannot say.
    assert_eq!(repeat.tz.as_deref(), Some("America/Los_Angeles"));
}

#[test]
fn an_ordinal_weekday_survives_the_round_trip() {
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;TZID=Asia/Tokyo:20240501T090000\r\n\
         RRULE:FREQ=MONTHLY;BYDAY=3WE\r\nUID:nth@example\r\nSUMMARY:Third Wednesday\r\n\
         END:VEVENT\r\n",
    );
    let (from, to) = window("2024-05-01", "2024-05-31");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert_eq!(
        expansion.series["nth@example"].repeat.as_ref().unwrap().byday,
        vec!["3wed"],
    );
    assert_eq!(starts(&expansion), vec!["2024-05-15 09:00:00+09:00"]);
}

#[test]
fn a_rule_the_dialect_cannot_say_is_reported_as_no_rule() {
    // BYSETPOS is mostly an Outlook and Apple shape; Google writes "last Monday" as BYDAY=-1MO,
    // which the ordinal prefix does cover. Returning no rule is what makes conversion fall back to
    // listing the occurrences instead of writing a rule that means something else.
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;TZID=Asia/Tokyo:20240501T090000\r\n\
         RRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1\r\nUID:pos@example\r\n\
         SUMMARY:Last weekday\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2024-05-01", "2024-05-31");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert!(expansion.series["pos@example"].repeat.is_none());
    // The occurrences are still drawn, because rrule expands what the dialect cannot describe.
    assert_eq!(starts(&expansion), vec!["2024-05-31 09:00:00+09:00"]);
}

#[test]
fn properties_mory_has_no_key_for_are_kept_for_the_note_body() {
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;TZID=Asia/Tokyo:20240501T090000\r\nUID:un@example\r\n\
         SUMMARY:Meeting\r\nLOCATION:Room 401\r\nORGANIZER:mailto:someone@example.com\r\n\
         TRANSP:OPAQUE\r\nDTSTAMP:20240401T000000Z\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2024-05-01", "2024-05-02");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    let series = &expansion.series["un@example"];
    assert_eq!(series.location.as_deref(), Some("Room 401"));
    assert!(series.unmapped.contains_key("organizer"));
    assert!(series.unmapped.contains_key("transp"));
    // Noise git already records, or that a mapped key covers, is not spilled into the body.
    assert!(!series.unmapped.contains_key("dtstamp"));
    assert!(!series.unmapped.contains_key("location"));
}

#[test]
fn a_feed_using_a_non_iana_timezone_is_reported_rather_than_dropped_silently() {
    // Outlook writes Windows zone names and defines them in a VTIMEZONE block, which the IANA
    // lookup cannot use.
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;TZID=W. Europe Standard Time:20240501T090000\r\n\
         RRULE:FREQ=DAILY\r\nUID:win@example\r\nSUMMARY:Outlook\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2024-05-01", "2024-05-03");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert!(expansion.events.is_empty());
    assert_eq!(expansion.warnings.len(), 1);
    assert!(expansion.warnings[0].contains("win@example"));
}

/// The shape Google leaves behind when a series is given an end date and its start is then moved
/// past it: a rule that can generate nothing, and one occurrence that was edited into an all-day
/// event before the move. Google draws that occurrence.
const MOVED_PAST_ITS_END: &str = "\
BEGIN:VEVENT\r
DTSTART;TZID=Asia/Tokyo:20241108T090000\r
DTEND;TZID=Asia/Tokyo:20241108T160000\r
RRULE:FREQ=DAILY;UNTIL=20241018T145959Z\r
UID:moved@example\r
SUMMARY:開店準備\r
END:VEVENT\r
BEGIN:VEVENT\r
DTSTART;VALUE=DATE:20241108\r
DTEND;VALUE=DATE:20241109\r
RECURRENCE-ID;TZID=Asia/Tokyo:20241108T090000\r
UID:moved@example\r
SUMMARY:開店準備(午前)\r
END:VEVENT\r
";

#[test]
fn a_rule_that_ends_before_it_starts_keeps_its_overrides_and_says_nothing() {
    let calendar = calendar_of(MOVED_PAST_ITS_END);
    let (from, to) = window("2024-11-01", "2024-11-30");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    // An empty rule is not an unreadable one. Nothing is missing, so there is nothing to report --
    // and the occurrence someone edited is still drawn, as it is in Google's own view of the feed.
    assert!(expansion.warnings.is_empty(), "{:?}", expansion.warnings);
    assert_eq!(starts(&expansion), vec!["2024-11-08"]);
    assert_eq!(expansion.events[0].name, "開店準備(午前)");
}

#[test]
fn an_unreadable_rule_keeps_its_overrides_and_is_still_reported() {
    // The Windows zone name of the test above, now with an occurrence the feed spelled out. The
    // rule is genuinely lost, so the reader is still told -- but what the feed wrote out survives.
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;TZID=W. Europe Standard Time:20240501T090000\r\n\
         RRULE:FREQ=DAILY\r\nUID:win@example\r\nSUMMARY:Outlook\r\nEND:VEVENT\r\n\
         BEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20240503\r\nDTEND;VALUE=DATE:20240504\r\n\
         RECURRENCE-ID;TZID=W. Europe Standard Time:20240503T090000\r\n\
         UID:win@example\r\nSUMMARY:Offsite\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2024-05-01", "2024-05-07");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert_eq!(starts(&expansion), vec!["2024-05-03"]);
    assert_eq!(expansion.warnings.len(), 1);
    assert!(expansion.warnings[0].contains("win@example"));
}

#[test]
fn an_all_day_series_bounded_by_a_date_keeps_every_occurrence() {
    // RFC 5545 §3.3.10 gives a DATE `DTSTART` a DATE `UNTIL`, which is what Google writes. The
    // start is then anchored to the feed's own zone on the way into `rrule`, so the cut-off has to
    // be anchored with it -- left floating, the rule is refused and the whole series disappears.
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20230417\r\nDTEND;VALUE=DATE:20230418\r\n\
         RRULE:FREQ=MONTHLY;UNTIL=20250421;INTERVAL=12;BYDAY=3MO\r\n\
         UID:bounded@example\r\nSUMMARY:Third Monday each April\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2023-01-01", "2026-01-01");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert!(expansion.warnings.is_empty(), "{:?}", expansion.warnings);
    // The `UNTIL` date itself still occurs, as it does in Google's own view of this series.
    assert_eq!(starts(&expansion), vec!["2023-04-17", "2024-04-15", "2025-04-21"]);

    // ...and conversion writes the date back exactly as the feed wrote it.
    let repeat = expansion.series["bounded@example"].repeat.as_ref().expect("a rule");
    assert_eq!(repeat.until.as_deref(), Some("2025-04-21"));
}

#[test]
fn a_floating_until_is_read_in_the_zone_its_start_names() {
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;TZID=Asia/Tokyo:20240401T090000\r\nDURATION:PT1H\r\n\
         RRULE:FREQ=DAILY;UNTIL=20240403T090000\r\n\
         UID:floating-until@example\r\nSUMMARY:Standup\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2024-04-01", "2024-04-30");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert!(expansion.warnings.is_empty(), "{:?}", expansion.warnings);
    // 09:00 on the 3rd is 09:00 in Tokyo, not in UTC, so the third standup is inside the rule.
    assert_eq!(
        starts(&expansion),
        vec![
            "2024-04-01 09:00:00+09:00",
            "2024-04-02 09:00:00+09:00",
            "2024-04-03 09:00:00+09:00",
        ],
    );
}

#[test]
fn a_floating_series_is_left_floating() {
    // Neither a TZID nor a DATE start, so nothing anchors this rule and `rrule` takes the pair as
    // it finds them. Naming the feed's zone here would move every occurrence of a series that
    // deliberately named none.
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART:20240401T090000\r\nRRULE:FREQ=DAILY;UNTIL=20240403T090000\r\n\
         UID:floating@example\r\nSUMMARY:Wherever you are\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2024-04-01", "2024-04-30");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert!(expansion.warnings.is_empty(), "{:?}", expansion.warnings);
    assert_eq!(expansion.events.len(), 3);
}

#[test]
fn a_window_is_read_as_whole_days_and_must_not_run_backwards() {
    let (from, to) = window("2024-05-01", "2024-05-01");
    // A day either side of the requested range: the range names dates, occurrences are instants,
    // and each feed anchors its own in its own zone. Erring wide costs a few rows; erring narrow
    // clipped the first day of every month view of a Japanese calendar.
    assert_eq!(from.to_rfc3339(), "2024-04-30T00:00:00+00:00");
    assert_eq!(to.to_rfc3339(), "2024-05-03T00:00:00+00:00");

    assert!(crate::ical::parse_window("2024-05-02", "2024-05-01").is_err());
    assert!(crate::ical::parse_window("nonsense", "2024-05-01").is_err());
}

// ---------------------------------------------------------------------------
// T8 — which URLs a calendar feed may be fetched from
// ---------------------------------------------------------------------------

fn fetchable(url: &str) -> bool {
    crate::v2::is_fetchable_feed_url(&reqwest::Url::parse(url).expect("a parseable URL"))
}

#[test]
fn a_public_https_calendar_is_fetchable() {
    assert!(fetchable("https://calendar.google.com/calendar/ical/x/public/basic.ics"));
    assert!(fetchable("https://www.google.com/calendar/ical/x/public/basic.ics"));
    assert!(fetchable("https://outlook.office365.com/owa/calendar/x/calendar.ics"));
    // A trailing dot is the same host, written absolutely.
    assert!(fetchable("https://calendar.google.com./x.ics"));
}

#[test]
fn only_https_is_fetchable() {
    assert!(!fetchable("http://calendar.google.com/x.ics"));
    assert!(!fetchable("file:///etc/passwd"));
    assert!(!fetchable("ftp://example.com/x.ics"));
}

/// The addresses a redirect could otherwise be used to reach.
///
/// This is the check a redirect hop goes through, which is why redirects can be followed at all --
/// Google hands out `www.google.com/calendar/ical/...` links that 302 to `calendar.google.com`.
#[test]
fn loopback_private_and_link_local_addresses_are_not_fetchable() {
    for url in [
        "https://127.0.0.1/x.ics",
        "https://localhost/x.ics",
        "https://LOCALHOST/x.ics",
        "https://box.localhost/x.ics",
        "https://printer.local/x.ics",
        "https://metadata.internal/x.ics",
        "https://169.254.169.254/latest/meta-data/",
        "https://10.0.0.1/x.ics",
        "https://192.168.1.1/x.ics",
        "https://172.16.0.1/x.ics",
        "https://0.0.0.0/x.ics",
        "https://[::1]/x.ics",
        "https://[fe80::1]/x.ics",
        "https://[fc00::1]/x.ics",
        // An IPv4-mapped address is the same host in a v6 spelling; `is_loopback` is false for it.
        "https://[::ffff:127.0.0.1]/x.ics",
        "https://[::ffff:10.0.0.1]/x.ics",
        // Carrier-grade NAT.
        "https://100.64.0.1/x.ics",
    ] {
        assert!(!fetchable(url), "{url} must not be fetchable");
    }
}

#[test]
fn a_public_address_literal_is_still_fetchable() {
    // Only the private ranges are excluded, not addresses written as literals.
    assert!(fetchable("https://93.184.216.34/x.ics"));
    assert!(fetchable("https://[2606:2800:220:1:248:1893:25c8:1946]/x.ics"));
}

/// A redirect is checked as the first URL was: the shared client follows any, so a URL that passed
/// the check could hand the fetch on into this host's network. An OAuth `client_id` is such a
/// URL, chosen by whoever opens the authorization page, and its document is fetched here past the
/// check of the first URL, which no URL a test can serve would pass.
#[tokio::test]
async fn a_client_id_document_is_fetched_following_no_redirect_to_a_private_address() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn answer(listener: TcpListener, response: String, reached: Arc<AtomicUsize>) {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { return };
            reached.fetch_add(1, Ordering::SeqCst);
            let mut request = [0; 4096];
            let _ = stream.read(&mut request).await;
            let _ = stream.write_all(response.as_bytes()).await;
        }
    }

    // https, so that only the address can be what refuses it. A connection is counted when it is
    // accepted, before the handshake that no certificate here would survive.
    let private = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let private_address = private.local_addr().unwrap();
    let reached = Arc::new(AtomicUsize::new(0));
    tokio::spawn(answer(private, String::new(), reached.clone()));
    let redirector = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/client.json", redirector.local_addr().unwrap());
    tokio::spawn(answer(
        redirector,
        format!("HTTP/1.1 302 Found\r\nlocation: https://{private_address}/secret\r\ncontent-length: 0\r\n\r\n"),
        Arc::new(AtomicUsize::new(0)),
    ));

    let refused = crate::oauth::fetch_client_id_document(reqwest::Url::parse(&url).unwrap())
        .await
        .expect_err("the redirect must be refused");
    assert!(
        refused.downcast_ref::<reqwest::Error>().is_some_and(reqwest::Error::is_redirect),
        "refused for the redirect, not for {refused:?}",
    );
    assert_eq!(reached.load(Ordering::SeqCst), 0, "the redirect must not have been followed");

    // reqwest's default policy, the shared client's, follows it.
    let unguarded = reqwest::Client::builder().no_proxy().build().unwrap();
    let _ = unguarded.get(&url).send().await;
    assert_eq!(reached.load(Ordering::SeqCst), 1);
}

/// Every occurrence of a series lasts as long as the event does, not until the first one's end.
///
/// Regression: the length was measured from the occurrence being emitted rather than from DTSTART,
/// so `occurrence + (DTEND - occurrence)` collapsed back to DTEND for every occurrence -- and every
/// occurrence after the first ended *before* it started.
#[test]
fn every_occurrence_of_a_series_keeps_the_events_own_length() {
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;TZID=Asia/Tokyo:20240501T090000\r\n\
         DTEND;TZID=Asia/Tokyo:20240501T100000\r\nRRULE:FREQ=DAILY\r\nUID:t@example\r\n\
         SUMMARY:Daily\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2024-05-01", "2024-05-03");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    for day in ["2024-05-01", "2024-05-02", "2024-05-03"] {
        let event = expansion
            .events
            .iter()
            .find(|e| e.start.starts_with(day))
            .unwrap_or_else(|| panic!("{day} should be drawn"));
        assert_eq!(event.end.as_deref(), Some(format!("{day} 10:00:00+09:00").as_str()));
    }
    for event in &expansion.events {
        assert!(event.end.as_deref().unwrap() > event.start.as_str(), "{event:?}");
    }
}

#[test]
fn a_multi_day_all_day_series_keeps_its_span_on_every_occurrence() {
    // DTEND is exclusive, so 20240101..20240103 is the 1st and 2nd inclusive.
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20240101\r\nDTEND;VALUE=DATE:20240103\r\n\
         RRULE:FREQ=WEEKLY;BYDAY=MO\r\nUID:a@example\r\nSUMMARY:Two-day\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2024-01-01", "2024-01-20");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    let spans: Vec<_> = expansion
        .events
        .iter()
        .map(|e| (e.start.as_str(), e.end.as_deref().unwrap()))
        .collect();
    assert!(spans.contains(&("2024-01-08", "2024-01-09")), "{spans:?}");
    assert!(spans.contains(&("2024-01-15", "2024-01-16")), "{spans:?}");
}

/// An override that moves an occurrence is drawn where it moved to.
///
/// Regression: only the *shape* of the replacement's DTSTART was read, never its time, so a meeting
/// moved from 10:00 to 16:00 was drawn at 10:00 and given the new end -- a one-hour meeting shown
/// as a seven-hour block, disagreeing with the note that converting it would write.
#[test]
fn an_override_that_moves_an_occurrence_is_drawn_at_its_new_time() {
    let calendar = calendar_of(&format!(
        "{RUST_SERIES}\
         BEGIN:VEVENT\r\nDTSTART;TZID=America/Los_Angeles:20150806T160000\r\n\
         DTEND;TZID=America/Los_Angeles:20150806T170000\r\n\
         RECURRENCE-ID;TZID=America/Los_Angeles:20150806T100000\r\n\
         UID:poms@google.com\r\nSUMMARY:Moved to the afternoon\r\nEND:VEVENT\r\n",
    ));
    let (from, to) = window("2015-08-01", "2015-08-31");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    let moved = expansion.events.iter().find(|e| e.name == "Moved to the afternoon").unwrap();
    assert_eq!(moved.start, "2015-08-06 16:00:00-07:00");
    assert_eq!(moved.end.as_deref(), Some("2015-08-06 17:00:00-07:00"));
    // The occurrence it replaces is still what identifies it.
    assert_eq!(moved.recurrence_id, "2015-08-06 10:00:00-07:00");

    // ...and the note conversion would write agrees with what is drawn.
    let override_ = &expansion.series["poms@google.com"].overrides[0];
    assert_eq!(override_.at, "2015-08-06 10:00:00-07:00");
    assert_eq!(override_.start.as_deref(), Some("2015-08-06 16:00:00-07:00"));
}

/// A monthly series whose June occurrence is moved from the 11th to the 25th.
const MOVED_INVENTORY: &str = "BEGIN:VEVENT\r\nDTSTART;TZID=Asia/Tokyo:20230314T080000\r\n\
    DTEND;TZID=Asia/Tokyo:20230314T100000\r\nRRULE:FREQ=MONTHLY;BYDAY=2TU\r\n\
    UID:inventory@example\r\nSUMMARY:Inventory\r\nEND:VEVENT\r\n\
    BEGIN:VEVENT\r\nDTSTART;TZID=Asia/Tokyo:20240625T080000\r\n\
    DTEND;TZID=Asia/Tokyo:20240625T090000\r\n\
    RECURRENCE-ID;TZID=Asia/Tokyo:20240611T080000\r\n\
    UID:inventory@example\r\nSUMMARY:Inventory\r\nEND:VEVENT\r\n";

/// An override that moves an occurrence into the window from outside it is drawn there.
///
/// Regression: the rule was expanded over the window by where each occurrence was generated, so
/// one moved in from the 11th was never met. Home, asking for three days, lost it; the calendar,
/// asking for three months, drew it.
#[test]
fn an_occurrence_moved_into_the_window_is_drawn_there() {
    let calendar = calendar_of(MOVED_INVENTORY);
    let (from, to) = window("2024-06-25", "2024-06-27");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert_eq!(starts(&expansion), vec!["2024-06-25 08:00:00+09:00"]);
    let moved = &expansion.events[0];
    assert_eq!(moved.end.as_deref(), Some("2024-06-25 09:00:00+09:00"));
    assert_eq!(moved.recurrence_id, "2024-06-11 08:00:00+09:00");
    // The popup converts from `series`, which is only sent for a series drawn in the window.
    assert!(expansion.series.contains_key("inventory@example"));
}

/// Moving into the window does not bring back an occurrence the series excludes.
#[test]
fn an_occurrence_moved_into_the_window_from_an_excluded_slot_stays_excluded() {
    let calendar = calendar_of(&MOVED_INVENTORY.replacen(
        "RRULE:",
        "EXDATE;TZID=Asia/Tokyo:20240611T080000\r\nRRULE:",
        1,
    ));
    let (from, to) = window("2024-06-25", "2024-06-27");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert_eq!(starts(&expansion), Vec::<String>::new());
}

/// An override naming a slot the rule never generates stays undrawn when it moves into the window,
/// as it does when that slot is inside it.
#[test]
fn an_override_moved_into_the_window_from_no_occurrence_is_not_drawn() {
    // The 12th is a Wednesday, never a second Tuesday.
    let calendar = calendar_of(&MOVED_INVENTORY.replacen(
        "RECURRENCE-ID;TZID=Asia/Tokyo:20240611T080000",
        "RECURRENCE-ID;TZID=Asia/Tokyo:20240612T080000",
        1,
    ));
    let (from, to) = window("2024-06-25", "2024-06-27");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert_eq!(starts(&expansion), Vec::<String>::new());
}

/// A bare date is found in the window the way the series anchors it: midnight in its own zone.
#[test]
fn an_all_day_occurrence_moved_into_the_window_is_drawn_there() {
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20240506\r\nDTEND;VALUE=DATE:20240507\r\n\
         RRULE:FREQ=WEEKLY;BYDAY=MO\r\nUID:ad@example\r\nSUMMARY:Holiday\r\nEND:VEVENT\r\n\
         BEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20240516\r\nDTEND;VALUE=DATE:20240517\r\n\
         RECURRENCE-ID;VALUE=DATE:20240506\r\nUID:ad@example\r\nSUMMARY:Holiday\r\n\
         END:VEVENT\r\n",
    );
    let (from, to) = window("2024-05-16", "2024-05-16");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert_eq!(starts(&expansion), vec!["2024-05-16"]);
    assert_eq!(expansion.events[0].end.as_deref(), Some("2024-05-16"));
    assert_eq!(expansion.events[0].recurrence_id, "2024-05-06");
}

/// A timed RECURRENCE-ID on an all-day series names its slot's instant but not its key, so it
/// replaces nothing -- and must not bring the slot it names into the window unmoved either.
#[test]
fn a_moved_occurrence_keyed_unlike_its_series_draws_nothing() {
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20240506\r\nDTEND;VALUE=DATE:20240507\r\n\
         RRULE:FREQ=WEEKLY;BYDAY=MO\r\nUID:ad@example\r\nSUMMARY:Holiday\r\nEND:VEVENT\r\n\
         BEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20240516\r\nDTEND;VALUE=DATE:20240517\r\n\
         RECURRENCE-ID;TZID=Asia/Tokyo:20240506T000000\r\nUID:ad@example\r\nSUMMARY:Holiday\r\n\
         END:VEVENT\r\n",
    );
    let (from, to) = window("2024-05-16", "2024-05-16");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert_eq!(starts(&expansion), Vec::<String>::new());
}

/// An all-day series is not given a timezone, because a date is not an instant.
///
/// Regression: `X-WR-TIMEZONE` anchoring made `to_repeat` write `tz: Asia/Tokyo` onto a series
/// whose `start` is a bare date. The reader then converted midnight-in-Tokyo into its own zone and
/// every date in an imported holiday feed moved a day for anyone west of it.
#[test]
fn an_all_day_series_carries_no_timezone() {
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20240506\r\nDTEND;VALUE=DATE:20240507\r\n\
         RRULE:FREQ=WEEKLY;BYDAY=MO\r\nUID:ad@example\r\nSUMMARY:Holiday\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2024-05-01", "2024-05-31");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    let repeat = expansion.series["ad@example"].repeat.as_ref().expect("expressible");
    assert_eq!(repeat.tz, None);

    // ...while a timed series in the same feed still names its zone.
    let timed = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;TZID=America/Los_Angeles:20240506T100000\r\n\
         RRULE:FREQ=WEEKLY\r\nUID:t@example\r\nSUMMARY:Timed\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2024-05-01", "2024-05-31");
    let timed = crate::ical::expand(&timed, "cal", from, to);
    assert_eq!(
        timed.series["t@example"].repeat.as_ref().unwrap().tz.as_deref(),
        Some("America/Los_Angeles"),
    );
}

/// `BYMONTHDAY=-1` survives, rather than reading back as no restriction at all.
///
/// Regression: rrule splits BYMONTHDAY into positive and negative lists when it validates and
/// exposes a getter only for the positive one, so "the last day of the month" silently became
/// "every month" -- and the note claimed the whole series, hiding the occurrences it had lost.
#[test]
fn a_negative_month_day_survives_the_round_trip() {
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;TZID=Asia/Tokyo:20240131T090000\r\n\
         RRULE:FREQ=MONTHLY;BYMONTHDAY=-1;COUNT=5\r\nUID:neg@example\r\n\
         SUMMARY:Month end\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2024-01-01", "2024-05-31");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert_eq!(
        expansion.series["neg@example"].repeat.as_ref().unwrap().bymonthday,
        vec![-1],
    );
    // Five month-ends, including the leap-year February.
    let days: Vec<_> = expansion.events.iter().map(|e| e.start[..10].to_string()).collect();
    assert_eq!(
        days,
        vec!["2024-01-31", "2024-02-29", "2024-03-31", "2024-04-30", "2024-05-31"],
    );
}

/// `UNTIL` is written in the series' own zone, since the reader takes rule values as wall clock.
///
/// Regression: rrule keeps UNTIL in UTC and it was formatted as such, so the cut-off was compared
/// against occurrences in a different frame and the series gained or lost its final occurrence.
#[test]
fn until_is_written_in_the_series_own_zone() {
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;TZID=Asia/Tokyo:20260101T160000\r\n\
         RRULE:FREQ=DAILY;UNTIL=20260105T070000Z\r\nUID:u@example\r\n\
         SUMMARY:Bounded\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2026-01-01", "2026-01-10");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    // 07:00Z is 16:00 JST, the last occurrence.
    assert_eq!(
        expansion.series["u@example"].repeat.as_ref().unwrap().until.as_deref(),
        Some("2026-01-05 16:00:00+09:00"),
    );
}

/// A cancelled override is spelled like the occurrence it removes, so the exclusion matches.
///
/// Regression: a timed RECURRENCE-ID was reduced to a bare date, which matched no occurrence once
/// converted -- so the deleted occurrence came back, and was reported as a bad adjustment too.
#[test]
fn a_cancelled_override_is_excluded_at_its_own_time() {
    let calendar = calendar_of(&format!(
        "{RUST_SERIES}\
         BEGIN:VEVENT\r\nDTSTART;TZID=America/Los_Angeles:20150806T100000\r\n\
         RECURRENCE-ID;TZID=America/Los_Angeles:20150806T100000\r\n\
         STATUS:CANCELLED\r\nUID:poms@google.com\r\nSUMMARY:Rust release\r\nEND:VEVENT\r\n",
    ));
    let (from, to) = window("2015-06-01", "2015-10-01");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    let exclusions = &expansion.series["poms@google.com"].exclusions;
    assert!(
        exclusions.contains(&"2015-08-06 10:00:00-07:00".to_string()),
        "a timed cancellation keeps its time: {exclusions:?}",
    );
}

/// An override with no base series keeps its own time and end.
///
/// Regression: both arms of the formatting reduced it to a bare date, so a 90-minute meeting drew
/// in the all-day row with no end at all -- and the null end then threw in the client.
#[test]
fn an_orphan_override_keeps_its_time() {
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;TZID=Asia/Tokyo:20240513T150000\r\n\
         DTEND;TZID=Asia/Tokyo:20240513T163000\r\n\
         RECURRENCE-ID;TZID=Asia/Tokyo:20240513T100000\r\n\
         UID:orphan@example\r\nSUMMARY:Moved standup\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2024-05-01", "2024-05-31");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    assert_eq!(expansion.events.len(), 1);
    let event = &expansion.events[0];
    assert!(event.start.contains("15:00"), "{}", event.start);
    assert!(event.end.as_deref().unwrap().contains("16:30"), "{:?}", event.end);
}

/// An override whose length is a DURATION reaches the note as a time, not as `PT90M`.
#[test]
fn an_override_duration_is_resolved_before_it_reaches_the_note() {
    let calendar = calendar_of(&format!(
        "{RUST_SERIES}\
         BEGIN:VEVENT\r\nDTSTART;TZID=America/Los_Angeles:20150806T100000\r\n\
         DURATION:PT90M\r\n\
         RECURRENCE-ID;TZID=America/Los_Angeles:20150806T100000\r\n\
         UID:poms@google.com\r\nSUMMARY:Longer one\r\nEND:VEVENT\r\n",
    ));
    let (from, to) = window("2015-08-01", "2015-08-31");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    let end = expansion.series["poms@google.com"].overrides[0].end.as_deref().unwrap();
    assert_eq!(end, "2015-08-06 11:30:00-07:00", "not the raw iCal spelling");
}

/// A hostile DURATION cannot take the request down.
#[test]
fn an_absurd_duration_is_refused_rather_than_panicking() {
    let calendar = calendar_of(
        "BEGIN:VEVENT\r\nDTSTART;TZID=Asia/Tokyo:20240501T090000\r\n\
         DURATION:P999999999999D\r\nUID:boom@example\r\nSUMMARY:Overflow\r\nEND:VEVENT\r\n",
    );
    let (from, to) = window("2024-05-01", "2024-05-02");
    let expansion = crate::ical::expand(&calendar, "cal", from, to);

    // The event still appears; only its end is unusable.
    assert_eq!(expansion.events.len(), 1);
    assert_eq!(expansion.events[0].end, None);
}

// ---------------------------------------------------------------------------
// T9 — the shared calendar fixtures
//
// Expands every feed in `fixtures/calendar/` and pins the result. The golden file is the backend's
// half of the differential test: `frontend/src/differential.spec.ts` reads the same file, converts
// each series to a note the way the app does, re-expands it, and asserts the occurrences match.
//
// Regenerate with `UPDATE_CALENDAR_GOLDEN=1 cargo test calendar_fixtures`.
// ---------------------------------------------------------------------------

/// The span the fixtures are expanded over. Wide enough to hold every series in them.
const FIXTURE_WINDOW: (&str, &str) = ("2015-01-01", "2027-01-01");

fn fixtures_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crate has a parent directory")
        .join("fixtures/calendar")
}

/// Every fixture in `dir` of the fixtures directory ending in `extension`, as a path from the
/// fixtures directory, in order.
fn fixture_files(dir: &str, extension: &str) -> Vec<String> {
    let dir_path = fixtures_dir().join(dir);
    let mut names: Vec<String> = std::fs::read_dir(&dir_path)
        .expect("the fixtures directory should exist")
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().to_string_lossy().into_owned();
            let path = if dir.is_empty() { name } else { format!("{dir}/{name}") };
            path.ends_with(extension).then_some(path)
        })
        .collect();
    names.sort();
    assert!(!names.is_empty(), "no fixtures found in {}", dir_path.display());
    names
}

/// Every feed in the fixtures directory, by file name, in order.
fn fixture_names() -> Vec<String> {
    fixture_files("", ".ics")
}

fn fixture_calendar(name: &str) -> icalendar::Calendar {
    let ics = std::fs::read_to_string(fixtures_dir().join(name)).expect("a readable fixture");
    crate::ical::parse_calendar(&ics).expect("a parseable fixture")
}

#[test]
fn calendar_fixtures_expand_as_recorded() {
    let dir = fixtures_dir();
    let (from, to) = window(FIXTURE_WINDOW.0, FIXTURE_WINDOW.1);

    let mut recorded = serde_json::Map::new();
    for name in fixture_names() {
        let calendar = fixture_calendar(&name);
        let expansion = crate::ical::expand(&calendar, "fixture", from, to);

        assert!(
            expansion.warnings.is_empty(),
            "{name} should expand cleanly: {:?}",
            expansion.warnings,
        );
        recorded.insert(
            name,
            serde_json::json!({
                "events": expansion.events,
                "series": expansion.series,
            }),
        );
    }

    let golden_path = dir.join("expansion.json");
    let golden = serde_json::to_string_pretty(&serde_json::json!({
        "window": { "from": FIXTURE_WINDOW.0, "to": FIXTURE_WINDOW.1 },
        "feeds": recorded,
    }))
    .expect("serialisable");

    if std::env::var("UPDATE_CALENDAR_GOLDEN").is_ok() {
        std::fs::write(&golden_path, golden + "\n").expect("the golden should be writable");
        return;
    }

    let expected = std::fs::read_to_string(&golden_path).unwrap_or_else(|_| {
        panic!("{} is missing; regenerate with UPDATE_CALENDAR_GOLDEN=1", golden_path.display())
    });
    assert_eq!(
        golden.trim(),
        expected.trim(),
        "the expansion changed; if that is intended, regenerate with UPDATE_CALENDAR_GOLDEN=1",
    );
}

/// How much a view asks for must not change what it is given for a day.
///
/// Home asks for three days and the calendar for three months. Asking for years, as the golden
/// does, hides every way of losing an occurrence at the edge of a window, and this expander lost
/// one moved into a window from outside it. `differential.spec.ts` asks the same of a note.
#[test]
fn calendar_fixtures_find_each_occurrence_in_its_own_day() {
    let (from, to) = window(FIXTURE_WINDOW.0, FIXTURE_WINDOW.1);
    for name in fixture_names() {
        let calendar = fixture_calendar(&name);
        for occurrence in crate::ical::expand(&calendar, "fixture", from, to).events {
            // The date as the feed's own zone writes it; the window is widened past any other.
            let day = &occurrence.start[..10];
            let (day_from, day_to) = window(day, day);
            let found = crate::ical::expand(&calendar, "fixture", day_from, day_to).events;
            assert!(
                found.contains(&occurrence),
                "{name}: {} is lost from its own day",
                occurrence.start,
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Note fixtures: the Rust note expander held to the frontend's.
//
// `fixtures/calendar/notes/` holds notes written by hand, and `fixtures/calendar/converted/` the
// note the app writes for each feed above. `notes.json` records what `note_events` draws of each
// for a reader in `NOTE_READER_ZONE`, and which alarms each occurrence is to ring at, along with
// the metadata this backend parses out of it, and `frontend/src/note-fixtures.spec.ts` requires
// `eventsFromEntries` to draw and resolve the same from that metadata. The converted notes are held to their feeds as well, which closes the circle with the
// comparison above: the feed, the frontend's note and this one all draw the same occurrences.
//
// Regenerate with `UPDATE_CALENDAR_GOLDEN=1 cargo test note_fixtures`, after the frontend has
// rewritten `converted/` (see `fixtures/calendar/README.md`).
// ---------------------------------------------------------------------------

/// A zone with daylight saving, and not the one any developer here works in, so that reading a
/// wall clock in the machine's own zone by mistake shows.
const NOTE_READER_ZONE: chrono_tz::Tz = chrono_tz::America::Los_Angeles;

use crate::alarms;
use crate::note_events::{self, Start};

fn note_reader() -> note_events::Reader {
    note_events::Reader {
        zone: NOTE_READER_ZONE,
        // Only a rule's `tz` reads it, in an hour that happens twice, and the fixtures hold none.
        now: "2024-01-15T00:00:00Z".parse().expect("a valid instant"),
    }
}

/// Every note fixture, as `notes/…` and `converted/…`, in order.
fn note_fixture_names() -> Vec<String> {
    let mut names = fixture_files("notes", ".md");
    names.extend(fixture_files("converted", ".md"));
    names.sort();
    names
}

/// A fixture note as the listing holds it, with the metadata this backend parses out of it.
fn note_fixture_entry(name: &str) -> crate::models::ListEntry {
    fixture_entry(name, name)
}

/// The fixture `name`, listed at `path`.
fn fixture_entry(name: &str, path: &str) -> crate::models::ListEntry {
    listed_note(path, &std::fs::read(fixtures_dir().join(name)).expect("a readable fixture"))
}

/// A markdown file as the listing holds it, with the metadata this backend parses out of it.
fn listed_note(path: impl Into<std::path::PathBuf>, blob: &[u8]) -> crate::models::ListEntry {
    let (metadata, title) = crate::extract_metadata(blob, "text/markdown");
    crate::models::ListEntry {
        path: path.into(),
        size: blob.len(),
        mime_type: "text/markdown".to_owned(),
        metadata,
        title,
        time: "2024-05-01T00:00:00+00:00".parse().expect("a valid time"),
        binary: false,
        unread: Vec::new(),
        version: String::new(),
    }
}

fn note_fixture_window() -> (chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>) {
    let date = |text: &str| chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").expect("a date");
    note_events::day_window(date(FIXTURE_WINDOW.0), date(FIXTURE_WINDOW.1), &note_reader())
}

/// `start  name` for everything that starts inside the window, in order -- what
/// `note-fixtures.spec.ts` computes on its side.
fn drawn_in_window<'a>(drawn: impl IntoIterator<Item = (Start, &'a str)>) -> Vec<String> {
    let (from, to) = note_fixture_window();
    let mut drawn: Vec<String> = drawn
        .into_iter()
        .filter(|(start, _)| (from..=to).contains(&start.begins(&note_reader())))
        .map(|(start, name)| format!("{start}  {name}"))
        .collect();
    drawn.sort();
    drawn
}

fn draw_note_fixture(entry: &crate::models::ListEntry) -> Vec<String> {
    let (from, to) = note_fixture_window();
    let occurrences = note_events::occurrences(std::slice::from_ref(entry), from, to, &note_reader());
    drawn_in_window(occurrences.iter().map(|occurrence| (occurrence.start, occurrence.name.as_str())))
}

/// `start  name  end` for everything that starts inside the window, in order, `end` as the
/// calendar draws it or `none` -- what `note-fixtures.spec.ts` computes of `eventsFromEntries`.
fn ends_in_window<'a>(drawn: impl IntoIterator<Item = (Start, &'a str, Option<Start>)>) -> Vec<String> {
    let (from, to) = note_fixture_window();
    let mut lines: Vec<String> = drawn
        .into_iter()
        .filter(|(start, _, _)| (from..=to).contains(&start.begins(&note_reader())))
        .map(|(start, name, end)| {
            format!("{start}  {name}  {}", end.map_or_else(|| "none".to_owned(), |end| end.to_string()))
        })
        .collect();
    lines.sort();
    lines
}

fn ends_of_note_fixture(entry: &crate::models::ListEntry) -> Vec<String> {
    let (from, to) = note_fixture_window();
    let occurrences = note_events::occurrences(std::slice::from_ref(entry), from, to, &note_reader());
    ends_in_window(occurrences.iter().map(|occurrence| (occurrence.start, occurrence.name.as_str(), occurrence.end)))
}

/// The calendar configuration the fixtures are read under: what `.mory/calendars.yaml` holds, as
/// the backend parses it.
fn note_fixture_config() -> (serde_yaml::Value, crate::v2::CalendarConfig) {
    let text = std::fs::read_to_string(fixtures_dir().join("calendars.yaml")).expect("a readable fixture");
    let config = crate::v2::parse_calendar_config(&text).expect("a parseable fixture");
    (serde_yaml::from_str(&text).expect("valid YAML"), config)
}

/// What the fixtures are read under, twice: with the configuration's categories alone, so that what
/// they leave unsaid is left to the built-in default, and with its `alarms:` as well, which is the
/// layer between the two. Both sides read both.
fn note_fixture_defaults(config: &crate::v2::CalendarConfig) -> [alarms::Defaults; 2] {
    [
        alarms::Defaults::read(alarms::Blocks { categories: config.categories(), ..Default::default() }),
        config.alarm_defaults(),
    ]
}

/// The alarms of an occurrence or of a task's date, each spelled as `Spec` spells it.
fn spec_line(specs: &[alarms::Spec]) -> String {
    if specs.is_empty() {
        return "none".to_owned();
    }
    specs.iter().map(alarms::Spec::to_string).collect::<Vec<_>>().join("|")
}

/// `start  name  spec|spec` for everything that starts inside the window, in order: the alarms each
/// occurrence is to ring at, each spelled as `Spec` spells it. The frontend resolves the same from
/// the same metadata and configuration.
fn alarms_of_note_fixture(entry: &crate::models::ListEntry, defaults: &alarms::Defaults) -> Vec<String> {
    let reader = note_reader();
    let (from, to) = note_fixture_window();
    let mut lines: Vec<String> = note_events::occurrences(std::slice::from_ref(entry), from, to, &reader)
        .iter()
        .filter(|occurrence| (from..=to).contains(&occurrence.start.begins(&reader)))
        .map(|occurrence| {
            format!("{}  {}  {}", occurrence.start, occurrence.name, spec_line(&defaults.specs_of(occurrence)))
        })
        .collect();
    lines.sort();
    lines
}

/// Every task fixture as `tasks/…`, in order.
fn task_fixture_names() -> Vec<String> {
    fixture_files("tasks", ".md")
}

/// A task fixture as the listing holds it: in the task tree, under `.tasks/`, unless its name keeps
/// it out of it.
fn task_fixture_entry(name: &str) -> crate::models::ListEntry {
    fixture_entry(name, &format!(".tasks/{}", name.trim_start_matches("tasks/")))
}

/// `start  due_by|deadline  spec|spec` for every date of a task that rings and falls inside the
/// window, in order. A task that is done or canceled has none, and nor does a note outside the task
/// tree or a date that is not one; the frontend resolves the same.
fn alarms_of_task_fixture(entry: &crate::models::ListEntry, defaults: &alarms::Defaults) -> Vec<String> {
    let reader = note_reader();
    let (from, to) = note_fixture_window();
    let mut lines: Vec<String> = alarms::task_dates(std::slice::from_ref(entry), &reader)
        .iter()
        .filter(|date| (from..=to).contains(&date.start.begins(&reader)))
        .map(|date| {
            format!("{}  {}  {}", date.start, date.field.key(), spec_line(&defaults.task_specs_of(date)))
        })
        .collect();
    lines.sort();
    lines
}

/// `field  date  status` for every date of a task that `list_events` returns inside the window, in
/// order: the date exactly as the note writes it, since the tool does not convert an offset, and
/// the `status.kind` it reports, `none` where the task has none. The frontend's
/// `taskDatesFromEntries` is required to find the same dates, and the same of them finished.
fn window_dates_of_task_fixture(entry: &crate::models::ListEntry) -> Vec<String> {
    let day = |text: &str| chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").expect("a date");
    let dates = crate::mcp::tools::task_dates_in_window(
        std::slice::from_ref(entry),
        day(FIXTURE_WINDOW.0),
        day(FIXTURE_WINDOW.1),
    );
    let mut lines: Vec<String> = dates
        .iter()
        .map(|date| format!("{}  {}  {}", date.field, date.date, date.status.as_deref().unwrap_or("none")))
        .collect();
    lines.sort();
    lines
}

#[test]
fn note_fixtures_draw_as_recorded() {
    let (config_value, config) = note_fixture_config();
    let [categories_only, with_alarms] = note_fixture_defaults(&config);
    let mut recorded = serde_json::Map::new();
    for name in note_fixture_names() {
        let entry = note_fixture_entry(&name);
        recorded.insert(
            name,
            serde_json::json!({
                "metadata": entry.metadata,
                "drawn": draw_note_fixture(&entry),
                "ends": ends_of_note_fixture(&entry),
                "alarms": alarms_of_note_fixture(&entry, &categories_only),
                "alarmsWithDefaults": alarms_of_note_fixture(&entry, &with_alarms),
            }),
        );
    }
    let mut tasks = serde_json::Map::new();
    for name in task_fixture_names() {
        let entry = task_fixture_entry(&name);
        tasks.insert(
            name,
            serde_json::json!({
                "metadata": entry.metadata,
                "alarms": alarms_of_task_fixture(&entry, &categories_only),
                "alarmsWithDefaults": alarms_of_task_fixture(&entry, &with_alarms),
                "windowDates": window_dates_of_task_fixture(&entry),
            }),
        );
    }

    let golden_path = fixtures_dir().join("notes.json");
    let golden = serde_json::to_string_pretty(&serde_json::json!({
        "zone": NOTE_READER_ZONE.name(),
        "window": { "from": FIXTURE_WINDOW.0, "to": FIXTURE_WINDOW.1 },
        "calendars": config_value,
        "notes": recorded,
        "tasks": tasks,
    }))
    .expect("serialisable");

    if std::env::var("UPDATE_CALENDAR_GOLDEN").is_ok() {
        std::fs::write(&golden_path, golden + "\n").expect("the golden should be writable");
        return;
    }
    let expected = std::fs::read_to_string(&golden_path).unwrap_or_else(|_| {
        panic!("{} is missing; regenerate with UPDATE_CALENDAR_GOLDEN=1", golden_path.display())
    });
    assert_eq!(
        golden.trim(),
        expected.trim(),
        "what the notes draw changed; if that is intended, regenerate with UPDATE_CALENDAR_GOLDEN=1",
    );
}

/// The event tools refuse to write a rule `note_events::rule_fault` faults, saying the calendar
/// draws nothing of it, so no fixture's rule it faults may draw in `notes.json`, and one it takes
/// draws unless something else of the event's drops every occurrence. `note-fixtures.spec.ts` holds
/// `eventsFromEntries` to the same lines, which is what makes this the calendar's word and not only
/// `note_events`'s.
#[test]
fn note_fixtures_draw_from_exactly_the_rules_the_event_tools_take() {
    let golden: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(fixtures_dir().join("notes.json")).expect("the golden should be readable"),
    )
    .expect("the golden should be JSON");
    let reader = note_reader();
    let (mut taken, mut faulted) = (0, 0);
    for name in note_fixture_names() {
        let entry = note_fixture_entry(&name);
        let Some(events) = entry.metadata.as_ref().and_then(|metadata| metadata.get("events")?.as_mapping()) else {
            continue;
        };
        let drawn: Vec<&str> = golden["notes"][&name]["drawn"]
            .as_array()
            .expect("each note has its drawn lines")
            .iter()
            .filter_map(serde_json::Value::as_str)
            .collect();
        for (event_name, event) in events {
            let (Some(event_name), Some(event)) = (event_name.as_str(), event.as_mapping()) else {
                continue;
            };
            let (Some(repeat), Some(start)) =
                (note_events::present(event.get("repeat")), note_events::present(event.get("start")))
            else {
                continue;
            };
            // Listed occurrences are drawn under the event's name whatever its rule is.
            let lists = ["instances", "times"]
                .iter()
                .any(|key| event.get(*key).and_then(serde_yaml::Value::as_sequence).is_some_and(|list| !list.is_empty()));
            if lists {
                continue;
            }
            let draws = drawn.iter().any(|line| line.split_once("  ").is_some_and(|(_, drawn_name)| drawn_name == event_name));
            // An empty `end` is what drops every occurrence of a rule taken here.
            let fault = note_events::rule_fault(repeat, start, &reader);
            assert!(fault.is_ok() || !draws, "{name}: {event_name:?} is drawn, but faulted: {fault:?}");
            if fault.is_ok() {
                assert!(draws || event.get("end").is_some_and(serde_yaml::Value::is_null), "{name}: {event_name:?} draws nothing");
                taken += 1;
            }
            else {
                faulted += 1;
            }
        }
    }
    assert!(taken > 40 && faulted > 20, "only {taken} rules taken and {faulted} faulted");
}

/// The note the app writes for a feed draws what the feed did, here as in the frontend, and ends
/// each occurrence where the feed ends it.
#[test]
fn note_fixtures_converted_from_a_feed_draw_what_it_did() {
    let (from, to) = window(FIXTURE_WINDOW.0, FIXTURE_WINDOW.1);
    let reader = note_reader();
    for name in fixture_names() {
        let feed = crate::ical::expand(&fixture_calendar(&name), "fixture", from, to);
        let imported: Vec<_> = feed.events.iter().map(|event| {
            let start = note_events::to_wall_clock(&event.start, reader.zone)
                .expect("the backend writes starts the frontend reads");
            let end = event.end.as_deref().map(|end| {
                note_events::to_wall_clock(end, reader.zone).expect("the backend writes ends the frontend reads")
            });
            (start, event.name.as_str(), end)
        }).collect();

        let converted = format!("converted/{}", name.trim_end_matches(".ics"));
        let entry = note_fixture_entry(&format!("{converted}.md"));
        assert_eq!(
            draw_note_fixture(&entry),
            drawn_in_window(imported.iter().map(|(start, name, _)| (*start, *name))),
            "{converted}.md should draw what {name} does",
        );
        assert_eq!(
            ends_of_note_fixture(&entry),
            ends_in_window(imported.iter().copied()),
            "{converted}.md should end each occurrence where {name} does",
        );
    }
}

/// How much the scheduler asks for must not change what it is given for a day. It asks for a day
/// or two at a time, and asking for years, as the golden does, hides every way of losing an
/// occurrence at a window's edge.
#[test]
fn note_fixtures_find_each_occurrence_in_its_own_day() {
    let reader = note_reader();
    let (from, to) = note_fixture_window();
    for name in note_fixture_names() {
        let entry = note_fixture_entry(&name);
        let entries = std::slice::from_ref(&entry);
        for occurrence in note_events::occurrences(entries, from, to, &reader) {
            if !(from..=to).contains(&occurrence.start.begins(&reader)) {
                continue;
            }
            let day = match occurrence.start {
                Start::Date(date) => date,
                Start::Time(wall) => wall.date(),
            };
            let (day_from, day_to) = note_events::day_window(day, day, &reader);
            let found = note_events::occurrences(entries, day_from, day_to, &reader);
            assert!(
                found.contains(&occurrence),
                "{name}: {} {} is lost from its own day",
                occurrence.start,
                occurrence.name,
            );
        }
    }
}

/// A header with no second whitespace-separated token used to panic the whole request.
///
/// These cases return before `MORIED_SECRET` is read, so the test needs no environment.
#[test]
fn a_token_less_authorization_header_is_rejected_rather_than_panicking() {
    for header in ["", "Bearer", "   ", "Basic"] {
        assert!(
            !crate::token_is_valid(header),
            "{header:?} should not authorize",
        );
    }
}

/// A fixture repository with one commit, HEAD on `refs/heads/main`, and a local identity.
///
/// The identity is set locally rather than left to `repo.signature()`'s global fallback, for the
/// same reason every fixture commit names its own time: nothing under test may depend on the
/// developer's gitconfig.
fn write_fixture() -> RepoFixture {
    let fixture = RepoFixture::new();
    {
        let mut config = fixture.repo.config().expect("failed to open the repo config");
        config.set_str("user.name", "Fixture").expect("failed to set user.name");
        config
            .set_str("user.email", "fixture@example.invalid")
            .expect("failed to set user.email");
    }
    fixture.commit_at(
        "refs/heads/main",
        &[],
        &[("note.md", Some("first\n")), ("dir/other.md", Some("other\n"))],
        1_700_000_000,
        0,
        "Root",
    );
    fixture.set_head("refs/heads/main");
    fixture
}

fn head_of(fixture: &RepoFixture) -> Oid {
    fixture
        .repo
        .head()
        .expect("HEAD should resolve")
        .peel_to_commit()
        .expect("HEAD should peel to a commit")
        .id()
}

/// Commit `content` at `path`, where there is no file, as a task is made: a save makes nothing in
/// the task tree (`task_moves::saving`), so a fixture puts a task there as the task tools do.
fn add_new(fixture: &RepoFixture, path: &str, content: &[u8]) -> Oid {
    crate::models::commit_new_files(&fixture.repo, &[(path.to_owned(), content.to_vec())], "Add")
        .unwrap_or_else(|e| panic!("{path} should be made: {e:#}"))
}

fn message_of(fixture: &RepoFixture, commit: Oid) -> String {
    fixture
        .repo
        .find_commit(commit)
        .expect("the commit should exist")
        .message()
        .expect("the message should be UTF-8")
        .to_owned()
}

/// A request that arrives while an image is being cached reads the same path, and must find the
/// image that was there or the new one, never part of the new one.
#[test]
fn a_cached_image_is_never_read_half_written() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    let directory = tempfile::tempdir().expect("failed to make a directory");
    let path = directory.path().join("0123abcd");
    let old = vec![1u8; 1024];
    // Large enough that writing it takes many reads' time.
    let new = vec![2u8; 64 * 1024 * 1024];
    std::fs::write(&path, &old).unwrap();

    let reading = Arc::new(AtomicBool::new(false));
    let written = Arc::new(AtomicBool::new(false));
    let reader = {
        let (path, reading, written) = (path.clone(), reading.clone(), written.clone());
        let sizes = [old.len(), new.len()];
        std::thread::spawn(move || {
            let mut torn = 0;
            while !written.load(Ordering::SeqCst) {
                if let Ok(bytes) = std::fs::read(&path) {
                    if !sizes.contains(&bytes.len()) {
                        torn += 1;
                    }
                }
                reading.store(true, Ordering::SeqCst);
            }
            torn
        })
    };
    while !reading.load(Ordering::SeqCst) {
        std::hint::spin_loop();
    }
    crate::write_atomically(&path, &new).expect("the write should succeed");
    written.store(true, Ordering::SeqCst);

    assert_eq!(reader.join().unwrap(), 0, "a read found the image part written");
    assert_eq!(std::fs::read(&path).unwrap(), new);
}

/// What it replaces: the mode `fs::write` gave a cached image, and nothing left beside it.
#[test]
fn a_cached_image_is_written_as_fs_write_wrote_one() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().expect("failed to make a directory");
    let path = directory.path().join("0123abcd");
    crate::write_atomically(&path, b"the converted image").expect("the write should succeed");
    assert_eq!(std::fs::read(&path).unwrap(), b"the converted image");

    let plain = directory.path().join("plain");
    std::fs::write(&plain, b"").unwrap();
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        std::fs::metadata(&plain).unwrap().permissions().mode() & 0o777,
    );
    std::fs::remove_file(&plain).unwrap();
    // The partial file it was written through is gone.
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
}

#[test]
fn commit_save_replaces_the_blob_and_leaves_the_rest_alone() {
    let fixture = write_fixture();
    let before = head_of(&fixture);

    let commit = crate::models::commit_save(&fixture.repo, "note.md", b"second\n", "Save note.md")
        .expect("the save should succeed");

    assert_eq!(fixture.blob_at(commit, "note.md").as_deref(), Some("second\n"));
    assert_eq!(fixture.blob_at(commit, "dir/other.md").as_deref(), Some("other\n"));
    assert_eq!(message_of(&fixture, commit), "Save note.md");
    assert_eq!(head_of(&fixture), commit, "HEAD should move to the new commit");
    assert_eq!(
        fixture.repo.find_commit(commit).unwrap().parent_id(0).unwrap(),
        before,
        "the new commit should be parented on the old HEAD",
    );
}

#[test]
fn commit_save_creates_a_path_that_did_not_exist() {
    let fixture = write_fixture();

    let commit = crate::models::commit_save(&fixture.repo, "deep/new.txt", b"new\n", "Add")
        .expect("the save should succeed");

    assert_eq!(fixture.blob_at(commit, "deep/new.txt").as_deref(), Some("new\n"));
}

/// Every save goes through `creation::held`, so a note is given its time as it is made, keeps it
/// through a save that leaves it out, and is not saved with another.
#[test]
fn commit_save_gives_a_note_its_creation_time_and_keeps_it() {
    use crate::models::{commit_save, commit_save_checked, written_in};
    let fixture = write_fixture();
    let time_of = |text: &str| crate::mcp::frontmatter::value(text).unwrap()["created_at"].clone();

    let made = commit_save_checked(&fixture.repo, "deep/new.md", b"# New\n", "Add", "absent").unwrap().unwrap();
    let (version, written) = written_in(&fixture.repo, made, "deep/new.md").unwrap();
    let written = String::from_utf8(written).unwrap();
    assert!(written.starts_with("---\ncreated_at: ") && written.ends_with("---\n\n# New\n"), "{written:?}");
    assert_eq!(crate::entry_blob(&fixture.repo, "deep/new.md").unwrap().0, version);
    let time = time_of(&written);
    assert!(time.is_string());

    // Replaced whole by text that never had the line, as a model or an editor sends one.
    let edited = commit_save(&fixture.repo, "deep/new.md", b"---\ntags: [a]\n---\n\n# New, edited\n", "Edit").unwrap();
    let kept = fixture.blob_at(edited, "deep/new.md").unwrap();
    assert_eq!(time_of(&kept), time);
    assert!(kept.ends_with("\ntags: [a]\n---\n\n# New, edited\n"), "{kept:?}");

    let before = head_of(&fixture);
    for sent in ["---\ncreated_at: 2020-01-01 00:00:00+09:00\n---\n# Backdated\n", "---\ncreated_at:\n---\n# Emptied\n"] {
        let refused = commit_save(&fixture.repo, "deep/new.md", sent.as_bytes(), "Edit").unwrap_err();
        assert!(refused.downcast_ref::<crate::creation::Refused>().is_some(), "{refused:#}");
    }
    let refused = commit_save_checked(&fixture.repo, "other.md", kept.as_bytes(), "Copy", "absent").unwrap_err();
    assert!(refused.downcast_ref::<crate::creation::Refused>().is_some(), "{refused:#}");
    assert_eq!(head_of(&fixture), before, "HEAD must not move");

    // The fixture's own note was committed without one, and is given none by a later save.
    let old = commit_save(&fixture.repo, "note.md", b"second\n", "Edit").unwrap();
    assert_eq!(fixture.blob_at(old, "note.md").as_deref(), Some("second\n"));
}

#[test]
fn commit_rename_in_place_moves_the_content_and_drops_the_old_path() {
    let fixture = write_fixture();

    let renamed = crate::models::commit_rename_in_place(&fixture.repo, "note.md", "moved.md", None, false)
        .expect("the rename should succeed")
        .expect("the source exists, so it should not report not-found");
    let commit = renamed.commit.expect("a commit is made");

    assert_eq!(fixture.blob_at(commit, "moved.md").as_deref(), Some("first\n"));
    assert_eq!(fixture.blob_at(commit, "note.md"), None);
}

#[test]
fn commit_rename_in_place_reports_a_missing_source_without_committing() {
    let fixture = write_fixture();
    let before = head_of(&fixture);

    let renamed = crate::models::commit_rename_in_place(&fixture.repo, "absent.md", "moved.md", None, false)
        .expect("a missing source is not an error");

    assert!(renamed.is_none());
    assert_eq!(head_of(&fixture), before, "HEAD must not move");
}

#[test]
fn commit_delete_removes_only_the_named_path() {
    let fixture = write_fixture();

    let commit = crate::models::commit_delete(&fixture.repo, "note.md", "Delete note.md", None)
        .expect("the delete should succeed")
        .expect("the path exists, so it should not report not-found");

    assert_eq!(fixture.blob_at(commit, "note.md"), None);
    assert_eq!(fixture.blob_at(commit, "dir/other.md").as_deref(), Some("other\n"));
}

/// A deletion that names a version is of that version alone: a file saved since is left, with
/// what the save put in it, and nothing is committed. Weak or strong, the tag names one blob.
#[test]
fn a_deletion_leaves_a_file_that_is_not_the_version_named() {
    use crate::models::{commit_delete, commit_save, commit_task_delete, Stale};
    let fixture = write_fixture();
    let task = ".tasks/00000001-0000-4000-8000-000000000000.md";
    add_new(&fixture, task, b"# Task\n");
    let version = |path: &str| format!("\"{}\"", crate::entry_blob(&fixture.repo, path).unwrap().0);
    let (read_note, read_task) = (version("note.md"), version(task));

    commit_save(&fixture.repo, "note.md", b"second\n", "Edit").unwrap();
    commit_save(&fixture.repo, task, b"# Task, edited\n", "Edit").unwrap();
    let before = head_of(&fixture);
    let stale = commit_delete(&fixture.repo, "note.md", "Delete", Some(&read_note)).unwrap_err();
    assert!(stale.downcast_ref::<Stale>().is_some(), "{stale:#}");
    let stale = commit_task_delete(&fixture.repo, task, "Delete", Some(&read_task)).unwrap_err();
    assert!(stale.downcast_ref::<Stale>().is_some(), "{stale:#}");
    assert_eq!(head_of(&fixture), before, "HEAD must not move");

    // A path that holds nothing is still that, whatever version is named.
    assert_eq!(commit_delete(&fixture.repo, "absent.md", "Delete", Some(&read_note)).unwrap(), None);

    let weak = format!("W/{}", version("note.md"));
    let commit = commit_delete(&fixture.repo, "note.md", "Delete", Some(&weak)).unwrap().unwrap();
    assert_eq!(fixture.blob_at(commit, "note.md"), None);
    let commit = commit_task_delete(&fixture.repo, task, "Delete", Some(&version(task))).unwrap().unwrap();
    assert_eq!(fixture.blob_at(commit, task), None);
}

#[test]
fn commit_delete_reports_a_missing_path_without_committing() {
    let fixture = write_fixture();
    let before = head_of(&fixture);

    let deleted = crate::models::commit_delete(&fixture.repo, "absent.md", "Delete", None)
        .expect("a missing path is not an error");

    assert!(deleted.is_none());
    assert_eq!(head_of(&fixture), before, "HEAD must not move");
}

#[test]
fn commit_files_writes_every_part_in_one_commit() {
    let fixture = write_fixture();
    let before = head_of(&fixture);

    let files = vec![
        (b"a.png".to_vec(), b"one".to_vec()),
        (b"sub/b.png".to_vec(), b"two".to_vec()),
    ];
    let (commit, _) = crate::models::commit_files(&fixture.repo, &files, None)
        .expect("the upload should succeed");
    let commit = commit.expect("both files are new, so there is a commit");

    assert_eq!(fixture.blob_at(commit, "a.png").as_deref(), Some("one"));
    assert_eq!(fixture.blob_at(commit, "sub/b.png").as_deref(), Some("two"));
    assert_eq!(
        fixture.repo.find_commit(commit).unwrap().parent_id(0).unwrap(),
        before,
        "both files should land in a single commit",
    );
}

/// A path git accepted but that is not UTF-8 must not take down a write about some other path.
///
/// `find_index_entry` used to decode every path it walked with `.unwrap()`, so one such name
/// anywhere in HEAD panicked every save, rename and delete in the repository.
#[test]
fn a_non_utf8_path_in_head_does_not_break_a_lookup() {
    let fixture = write_fixture();
    let latin1 = vec![(b"caf\xe9.md".to_vec(), b"latin1\n".to_vec())];
    let (_, outcomes) = crate::models::commit_files(&fixture.repo, &latin1, None)
        .expect("git should accept a non-UTF-8 path");
    assert_eq!(outcomes, [crate::models::Uploaded::Written], "the name must be in HEAD to test anything");

    let commit = crate::models::commit_delete(&fixture.repo, "note.md", "Delete note.md", None)
        .expect("the non-UTF-8 sibling must not make this fail")
        .expect("note.md exists");
    assert_eq!(fixture.blob_at(commit, "note.md"), None);
    assert_eq!(fixture.blob_at(commit, "dir/other.md").as_deref(), Some("other\n"));
}

fn assert_conflict(result: anyhow::Result<impl std::fmt::Debug>) {
    let error = result.expect_err("the write should have been refused");
    assert!(
        error.downcast_ref::<crate::models::PathConflict>().is_some(),
        "the refusal should be a PathConflict, not {error:#}",
    );
}

/// `put_notes_path` answers a save with the hash of the content it was sent, rather than reading
/// the blob back, for the web app's next save to be checked against: the two must be one.
#[test]
fn a_saved_blob_is_the_hash_of_the_content_sent() {
    let fixture = write_fixture();
    let content = "---\ntags: [a]\n---\r\n\r\n# CRLF and no final newline";

    let commit = crate::models::commit_save(&fixture.repo, "note.md", content.as_bytes(), "Save")
        .expect("the save should succeed");

    let tree = fixture.repo.find_commit(commit).unwrap().tree().unwrap();
    assert_eq!(
        tree.get_path(Path::new("note.md")).unwrap().id(),
        Oid::hash_object(git2::ObjectType::Blob, content.as_bytes()).unwrap(),
    );
}

/// libgit2's index makes room for what it is given: staging `note.md/draft.md` removes the file
/// at `note.md`, and staging `dir` removes everything under `dir/`. A save must refuse rather
/// than delete a note to make the path it was asked for.
#[test]
fn commit_save_refuses_a_path_under_a_file_or_on_a_directory() {
    let fixture = write_fixture();
    let before = head_of(&fixture);

    assert_conflict(crate::models::commit_save(&fixture.repo, "note.md/draft.md", b"draft\n", "Add"));
    assert_conflict(crate::models::commit_save(&fixture.repo, "dir", b"file\n", "Add"));

    assert_eq!(head_of(&fixture), before, "HEAD must not move");
    assert_eq!(fixture.blob_at(head_of(&fixture), "note.md").as_deref(), Some("first\n"));
}

/// nginx gzips a note on its way to the browser and passes its ETag on weak, so the web app reads
/// `W/"<oid>"` and sends that back to check its save against.
#[test]
fn commit_save_checked_takes_the_weak_etag_a_compressing_proxy_passes_on() {
    use crate::models::commit_save_checked;
    let fixture = write_fixture();
    let path = ".tasks/00000000-0000-4000-8000-000000000001.md";
    add_new(&fixture, path, b"# Task\n");
    let (version, _) = crate::entry_blob(&fixture.repo, path).unwrap();
    let weak = format!("W/\"{version}\"");

    assert!(commit_save_checked(&fixture.repo, path, b"# Task, edited\n", "Edit task", &weak).unwrap().is_some());
    assert!(crate::entry_blob(&fixture.repo, path).unwrap().1 == b"# Task, edited\n");

    // Still a version: the one read before the edit is stale, weak or not, and `absent` is no
    // entity tag a proxy could have weakened.
    let before = head_of(&fixture);
    assert!(commit_save_checked(&fixture.repo, path, b"# Task\n", "Stale edit", &weak).unwrap().is_none());
    assert!(commit_save_checked(&fixture.repo, path, b"# Task\n", "Create over it", "W/absent").unwrap().is_none());
    assert!(commit_save_checked(&fixture.repo, "new.md", b"# New\n", "Create", "W/absent").unwrap().is_none());
    assert_eq!(head_of(&fixture), before);
}

/// A browser revalidates a file with the tag it was given, which behind a proxy that gzipped the
/// file is the weak one the proxy passed on: `If-None-Match` compares weakly, and reads each tag
/// it lists as every door reads a version.
#[test]
fn holds_version_compares_if_none_match_weakly() {
    use axum::http::{header, HeaderMap, HeaderValue};
    let held = |value: &str| {
        let mut headers = HeaderMap::new();
        headers.insert(header::IF_NONE_MATCH, HeaderValue::from_str(value).unwrap());
        crate::v2::holds_version(&headers, "\"0abc\"")
    };
    assert!(held("\"0abc\""));
    assert!(held("W/\"0abc\""));
    assert!(held("\"4567\", W/\"0abc\""));
    assert!(held("0ABC"));
    assert!(!held("W/\"4567\""));
    assert!(!held("\"\", *"));
    assert!(!crate::v2::holds_version(&HeaderMap::new(), "\"0abc\""));
}

/// The spellings of one version a door is given: as moried's ETags spell it, weakened by a proxy,
/// bare as a model copies the ID, in capitals, and with white space around it.
fn spellings_of(id: &str) -> Vec<String> {
    let upper = id.to_ascii_uppercase();
    vec![
        format!("\"{id}\""),
        format!("W/\"{id}\""),
        id.to_owned(),
        format!("W/{id}"),
        format!("\"{upper}\""),
        upper.clone(),
        format!("W/\"{upper}\""),
        format!(" \"{id}\"\n"),
    ]
}

/// What a version names is a blob, by the hash of its content, so every door reads one alike: a
/// save, a deletion of a note or of a task, and what a change names the note it was made of by.
/// moried's ETags quote the ID and a proxy weakens them, and a model copies the ID bare or in
/// capitals; spelt any of these ways, a version names its blob, where a save or a deletion refused
/// some as stale and a change took them. A blank one names none: a save or a deletion is refused,
/// rather than made unchecked as one naming no version is.
#[test]
fn every_door_reads_a_version_however_it_is_spelt() {
    use crate::models::{commit_delete, commit_save_checked, commit_task_delete, content_named, same_version, version_named, Stale};
    let fixture = write_fixture();
    let id = |path: &str| crate::entry_blob(&fixture.repo, path).unwrap().0.to_string();
    let quoted = |path: &str| format!("\"{}\"", id(path));

    for given in spellings_of("ce013625030ba8dba906f756967f9e9ca394464a") {
        assert_eq!(version_named(&given).as_deref(), Some("\"ce013625030ba8dba906f756967f9e9ca394464a\""), "{given:?}");
    }
    for blank in ["", " \n", "\"\"", "W/\"\""] {
        assert_eq!(version_named(blank), None, "{blank:?}");
        assert!(!same_version(blank, blank), "{blank:?}");
    }

    // The `k`th spelling of each version, as each save leaves another.
    for k in 0..spellings_of("").len() {
        let given = &spellings_of(&id("note.md"))[k];
        let saved = format!("saved {k}\n");
        assert!(commit_save_checked(&fixture.repo, "note.md", saved.as_bytes(), "Save", given).unwrap().is_some(), "{given:?}");
        assert_eq!(content_named(&fixture.repo, &quoted("note.md")), Some(saved.into_bytes()));

        let note = format!("delete-{k}.md");
        add_new(&fixture, &note, format!("note {k}\n").as_bytes());
        let given = &spellings_of(&id(&note))[k];
        assert_eq!(content_named(&fixture.repo, given), Some(format!("note {k}\n").into_bytes()), "{given:?}");
        assert!(commit_delete(&fixture.repo, &note, "Delete", Some(given)).unwrap().is_some(), "{given:?}");

        let task = format!(".tasks/0000000{k}-0000-4000-8000-000000000000.md");
        add_new(&fixture, &task, format!("# Task {k}\n").as_bytes());
        let given = &spellings_of(&id(&task))[k];
        assert!(commit_task_delete(&fixture.repo, &task, "Delete", Some(given)).unwrap().is_some(), "{given:?}");
    }

    // A blank version, `absent` and another blob's version name no version the file is at.
    add_new(&fixture, ".tasks/00000009-0000-4000-8000-000000000000.md", b"# Task\n");
    let before = head_of(&fixture);
    for given in ["", "  ", "absent", &quoted("dir/other.md")] {
        assert!(commit_save_checked(&fixture.repo, "note.md", b"stale\n", "Save", given).unwrap().is_none(), "{given:?}");
        let refused = commit_delete(&fixture.repo, "note.md", "Delete", Some(given)).unwrap_err();
        assert!(refused.downcast_ref::<Stale>().is_some(), "{given:?}: {refused:#}");
        let refused = commit_task_delete(&fixture.repo, ".tasks/00000009-0000-4000-8000-000000000000.md", "Delete", Some(given)).unwrap_err();
        assert!(refused.downcast_ref::<Stale>().is_some(), "{given:?}: {refused:#}");
    }
    assert_eq!(head_of(&fixture), before, "HEAD must not move");
    assert_eq!(content_named(&fixture.repo, ""), None);
    assert_eq!(content_named(&fixture.repo, "absent"), None);
}

/// `absent` used to pass here: HEAD has nothing at `note.md/draft.md`, only a file above it.
#[test]
fn commit_save_checked_refuses_a_new_file_under_a_file() {
    let fixture = write_fixture();
    let before = head_of(&fixture);

    assert_conflict(crate::models::commit_save_checked(
        &fixture.repo, "note.md/draft.md", b"draft\n", "Add", "absent",
    ));
    // A directory is not a file that changed since it was read, which would be a 412 sending the
    // caller to read it again: it is a path no file can take.
    assert_conflict(crate::models::commit_save_checked(&fixture.repo, "dir", b"file\n", "Add", "absent"));
    assert_eq!(head_of(&fixture), before, "HEAD must not move");
}

/// A submodule is no file, but it is something `absent` says is not there.
#[test]
fn commit_save_checked_refuses_to_create_over_a_submodule() {
    let fixture = write_fixture();
    let head = fixture.repo.find_commit(head_of(&fixture)).unwrap();
    let mut builder = fixture.repo.treebuilder(Some(&head.tree().unwrap())).unwrap();
    builder.insert("sub", head.id(), 0o160000).unwrap();
    let tree = fixture.repo.find_tree(builder.write().unwrap()).unwrap();
    let signature = fixture.repo.signature().unwrap();
    fixture.repo
        .commit(Some("HEAD"), &signature, &signature, "Add a submodule", &tree, &[&head])
        .unwrap();
    let before = head_of(&fixture);

    let written = crate::models::commit_save_checked(&fixture.repo, "sub", b"file\n", "Add", "absent")
        .expect("a stale version is not an error");

    assert_eq!(written, None);
    assert_eq!(head_of(&fixture), before, "HEAD must not move");
}

/// A save writes whatever it is sent, so a task it made would be one none of the checks a task is
/// made with had read: from the web app's note editor at a typed address, a task with no `task:`
/// block or one the task editor refuses to open. A file already there is still replaced by one,
/// which is how a task the task tools refuse to edit is mended.
#[test]
fn commit_save_makes_no_file_in_the_task_tree() {
    use crate::models::{commit_new_files, commit_save, commit_save_checked};
    let fixture = write_fixture();
    let task = ".tasks/00000001-0000-4000-8000-000000000000.md";
    commit_new_files(&fixture.repo, &[(task.to_owned(), b"# Task\n".to_vec())], "Add").unwrap();
    let before = head_of(&fixture);

    for path in [
        ".tasks/00000002-0000-4000-8000-000000000000.md",
        ".tasks/00000001-0000-4000-8000-000000000000/00000002-0000-4000-8000-000000000000.md",
        ".tasks/notes.md",
        ".tasks/00000001-0000-4000-8000-000000000000/plot.png",
    ] {
        for refused in [
            commit_save(&fixture.repo, path, b"# Made\n", "Add").expect_err("a save makes nothing in the task tree"),
            commit_save_checked(&fixture.repo, path, b"# Made\n", "Add", "absent").expect_err("nor a checked one"),
        ] {
            let why = refused.downcast_ref::<crate::note_moves::Refused>().unwrap_or_else(|| panic!("{refused:#}"));
            assert!(why.0.contains("create_task") && why.0.contains("New task"), "{why}");
        }
    }
    assert_eq!(head_of(&fixture), before, "HEAD must not move");

    let mended = commit_save(&fixture.repo, task, b"# Task\n\nMended.\n", "Mend").unwrap();
    assert_eq!(fixture.blob_at(mended, task).as_deref(), Some("# Task\n\nMended.\n"));
    // Beside the task tree, a save makes a file as ever.
    let beside = commit_save(&fixture.repo, ".tasksx.md", b"# Beside\n", "Add").unwrap();
    assert!(fixture.blob_at(beside, ".tasksx.md").is_some());
}

#[test]
fn commit_rename_in_place_refuses_to_replace_or_remove_what_is_there() {
    use crate::models::commit_rename_in_place;
    let fixture = write_fixture();
    crate::models::commit_save(&fixture.repo, "dir/plot.txt", b"plot\n", "Add").unwrap();
    let before = head_of(&fixture);

    // Onto a file, and onto a directory.
    assert_conflict(commit_rename_in_place(&fixture.repo, "dir/plot.txt", "other.md", None, false));
    assert_conflict(commit_rename_in_place(&fixture.repo, "note.md", "dir", None, false));

    assert_eq!(head_of(&fixture), before, "HEAD must not move");
    assert_eq!(fixture.blob_at(head_of(&fixture), "note.md").as_deref(), Some("first\n"));
    assert_eq!(fixture.blob_at(head_of(&fixture), "dir/other.md").as_deref(), Some("other\n"));
}

/// A file under `.tasks/` named by a UUID that is no `.md` note is a task by its name alone: the
/// tree draws it as one, but the day plans and the task tools read a task only from a `.md` file.
/// With nothing under it, it may leave the tree by a rename, as the health page advises; with
/// something, it keeps the UUID that is drawn under it; and it is never given another UUID.
#[test]
fn a_file_the_plans_do_not_read_may_leave_the_task_tree_by_a_rename() {
    use crate::models::commit_rename_in_place;
    let fixture = write_fixture();
    let lone = ".tasks/figure-5a1f0c3e-6b7d-4e2a-9f10-2c3d4e5f6a7b.png";
    let held = ".tasks/b2c3d4e5-f6a7-4b8c-9d0e-1f2a3b4c5d6e.txt";
    let task = ".tasks/d4e5f6a7-b8c9-4d0e-8f1a-3b4c5d6e7f8a.md";
    add_new(&fixture, lone, b"not a png");
    add_new(&fixture, held, b"text");
    add_new(&fixture, ".tasks/b2c3d4e5-f6a7-4b8c-9d0e-1f2a3b4c5d6e/c3d4e5f6-a7b8-4c9d-8e0f-2a3b4c5d6e7f.md", b"# Under\n");
    add_new(&fixture, task, b"# Task\n");
    let renamed = |path: &str, name: &str| commit_rename_in_place(&fixture.repo, path, name, None, true).map(|moved| moved.unwrap().renames);
    let refused = |path: &str, name: &str| {
        let error = renamed(path, name).expect_err(&format!("{path} is not renamed {name}"));
        assert!(error.downcast_ref::<crate::note_moves::Refused>().is_some(), "{error:#}");
    };

    assert_eq!(renamed(lone, "figure.png").unwrap(), [(lone.to_owned(), ".tasks/figure.png".to_owned())]);
    assert_eq!(renamed(lone, "figure-5a1f0c3e-6b7d-4e2a-9f10-2c3d4e5f6a7b.md").unwrap().len(), 1);
    refused(lone, "figure-00000001-0000-4000-8000-000000000000.png");
    refused(lone, "figure-5A1F0C3E-6B7D-4E2A-9F10-2C3D4E5F6A7B.png");
    // What is under a file is drawn under it by its UUID, whatever the file is.
    refused(held, "notes.txt");
    assert_eq!(renamed(held, "b2c3d4e5-f6a7-4b8c-9d0e-1f2a3b4c5d6e.md").unwrap().len(), 1);
    // A task the plans read keeps its UUID whatever is under it.
    refused(task, "task.md");
    refused(task, "task.txt");
}

/// The web app's Rename and Move and the `rename_note` and `move_note` tools decide alike, in the
/// functions all four make their renames with: a name or a folder holding a backslash, which Git
/// for Windows reads as a separator, a note under `.tasks/` named outside the task tree, and
/// calendar settings some reader leaves out are refused whichever asks, and white space around a
/// folder is no part of it.
#[test]
fn a_rename_or_a_move_is_refused_alike_whoever_asks() {
    use crate::models::{commit_note_move, commit_rename_in_place, commit_save};
    use crate::note_moves::Destination::Into;
    let fixture = write_fixture();
    let refused = |result: anyhow::Result<Option<crate::models::NoteMoved>>| {
        let error = result.expect_err("the rename is refused");
        assert!(error.downcast_ref::<crate::note_moves::Refused>().is_some(), "{error:#}");
        error.to_string()
    };
    let renames = |result: anyhow::Result<Option<crate::models::NoteMoved>>| result.unwrap().unwrap().renames;

    assert!(refused(commit_rename_in_place(&fixture.repo, "note.md", "a\\b.md", None, true)).contains("backslash"));
    assert!(refused(commit_note_move(&fixture.repo, "note.md", Into("a\\b"), None, true)).contains("backslash"));
    // A file already named so is renamed away all the same.
    commit_save(&fixture.repo, "a\\b.md", b"# Backslash\n", "Add").unwrap();
    assert_eq!(renames(commit_rename_in_place(&fixture.repo, "a\\b.md", "ab.md", None, true)), [("a\\b.md".to_owned(), "ab.md".to_owned())]);

    assert_eq!(
        renames(commit_note_move(&fixture.repo, "note.md", Into(" dir "), None, true)),
        [("note.md".to_owned(), "dir/note.md".to_owned())],
    );

    let task = "00000001-0000-4000-8000-000000000000";
    add_new(&fixture, ".tasks/misnamed.md", b"# Misnamed\n");
    add_new(&fixture, &format!(".tasks/{task}.md"), b"# Task\n");
    add_new(&fixture, &format!(".tasks/{task}/figure.png"), b"not a png");
    refused(commit_rename_in_place(&fixture.repo, ".tasks/misnamed.md", "other.md", None, true));
    assert_eq!(renames(commit_rename_in_place(&fixture.repo, ".tasks/misnamed.md", &format!("misnamed-{task}.md"), None, true)).len(), 1);
    // An attachment is no note, and the tree takes it for none.
    assert_eq!(renames(commit_rename_in_place(&fixture.repo, &format!(".tasks/{task}/figure.png"), "diagram.png", None, true)).len(), 1);

    let unread = "calendars:\n  - id: work\n    url: https://example.invalid/work.ics\n    enabled: off\n";
    commit_save(&fixture.repo, ".mory/calendars-old.yaml", unread.as_bytes(), "Add").unwrap();
    let why = refused(commit_rename_in_place(&fixture.repo, ".mory/calendars-old.yaml", "calendars.yaml", None, true));
    assert!(why.contains("calendars[0]"), "{why}");
    commit_save(&fixture.repo, ".mory/calendars-new.yaml", unread.replace("off", "false").as_bytes(), "Add").unwrap();
    assert_eq!(renames(commit_rename_in_place(&fixture.repo, ".mory/calendars-new.yaml", "calendars.yaml", None, true)).len(), 1);
}

/// A note with children renamed, or moved, onto a note already there is refused for the note
/// there, as one without children is, though that note covers the directory its children would
/// go to as well: the file is what is in the way, and on a rename that loses a race to it, the
/// one asking is told it is there now.
#[test]
fn a_rename_or_a_move_onto_a_file_names_the_file() {
    use crate::models::{commit_note_move, commit_rename_in_place, commit_save};
    use crate::note_moves::Destination;
    let fixture = write_fixture();
    for path in ["rv/site.md", "rv/site/a.md", "rv/site2.md", "rv/site2/c.md", "archive.md", "archive/site.md"] {
        commit_save(&fixture.repo, path, b"# x\n", "Add").unwrap();
    }
    let before = head_of(&fixture);
    for dry_run in [true, false] {
        for refused in [
            commit_rename_in_place(&fixture.repo, "rv/site.md", "site2.md", None, dry_run).map(|_| ()),
            commit_note_move(&fixture.repo, "rv/site.md", Destination::Under("archive.md"), None, dry_run).map(|_| ()),
            commit_note_move(&fixture.repo, "rv/site.md", Destination::Into("archive"), None, dry_run).map(|_| ()),
        ] {
            let error = refused.expect_err("the file there is not replaced");
            assert!(error.downcast_ref::<crate::models::PathConflict>().is_some(), "{error:#}");
            assert!(error.to_string().ends_with("site2.md already exists") || error.to_string() == "archive/site.md already exists", "{error:#}");
        }
    }
    assert_eq!(head_of(&fixture), before, "HEAD must not move");
}

/// A rename writes nothing, so it gives no note its `created_at`, and a file that was no note,
/// such as a text file, holds whatever time it was saved with. Given a note's name, it would be a
/// note carrying a time moried never gave it.
#[test]
fn commit_rename_in_place_makes_no_note_of_a_file_carrying_a_time() {
    use crate::models::{commit_rename_in_place, commit_save};
    let fixture = write_fixture();
    let carried = "---\ncreated_at: 2001-01-01 00:00:00+09:00\n---\n\n# Backdated\n";
    commit_save(&fixture.repo, "draft.txt", carried.as_bytes(), "Add").unwrap();
    let before = head_of(&fixture);

    for name in ["draft.md", "draft.markdown"] {
        let refused = commit_rename_in_place(&fixture.repo, "draft.txt", name, None, false).expect_err("no note is made with that time");
        let why = refused.downcast_ref::<crate::creation::Refused>().unwrap_or_else(|| panic!("{refused:#}"));
        assert!(why.0.contains("2001-01-01 00:00:00+09:00") && why.0.contains("Remove the key"), "{why}");
    }
    assert_eq!(head_of(&fixture), before, "HEAD must not move");

    // Without the key it becomes a note without a time, as a note moried did not make is.
    commit_save(&fixture.repo, "plain.txt", b"---\ntags: [a]\n---\n# Plain\n", "Add").unwrap();
    let moved = commit_rename_in_place(&fixture.repo, "plain.txt", "plain.md", None, false).unwrap().unwrap().commit.unwrap();
    assert_eq!(fixture.blob_at(moved, "plain.md").as_deref(), Some("---\ntags: [a]\n---\n# Plain\n"));
    // A note moves as it is, its time with it, and so does a file that stays no note.
    let made = commit_save(&fixture.repo, "made.md", b"# Made\n", "Add").unwrap();
    let text = fixture.blob_at(made, "made.md");
    let moved = commit_rename_in_place(&fixture.repo, "made.md", "kept.md", None, false).unwrap().unwrap().commit.unwrap();
    assert_eq!(fixture.blob_at(moved, "kept.md"), text);
    let moved = commit_rename_in_place(&fixture.repo, "draft.txt", "draft.yaml", None, false).unwrap().unwrap().commit.unwrap();
    assert_eq!(fixture.blob_at(moved, "draft.yaml").as_deref(), Some(carried));
}

/// A note moved with the notes under it is one commit, on top of the HEAD it started from.
#[test]
fn commit_renames_moves_every_file_in_one_commit() {
    let fixture = write_fixture();
    let before = head_of(&fixture);

    let renames = [
        ("note.md".to_owned(), "dir/note.md".to_owned()),
        ("dir/other.md".to_owned(), "dir/note/other.md".to_owned()),
    ];
    let commit = crate::models::commit_renames(&fixture.repo, &renames, "Rename")
        .expect("the renames should succeed")
        .expect("the sources exist");

    assert_eq!(fixture.blob_at(commit, "dir/note.md").as_deref(), Some("first\n"));
    assert_eq!(fixture.blob_at(commit, "dir/note/other.md").as_deref(), Some("other\n"));
    assert_eq!(fixture.blob_at(commit, "note.md"), None);
    assert_eq!(fixture.blob_at(commit, "dir/other.md"), None);
    let parents: Vec<_> = fixture.repo.find_commit(commit).unwrap().parent_ids().collect();
    assert_eq!(parents, [before], "one commit for the whole move");
}

/// Each rename is checked against what the ones before it leave: a file may go where an earlier
/// one was, and may not go where an earlier one went.
#[test]
fn commit_renames_makes_each_rename_after_the_ones_before_it() {
    let fixture = write_fixture();

    let swap = [
        ("note.md".to_owned(), "spare.md".to_owned()),
        ("dir/other.md".to_owned(), "note.md".to_owned()),
    ];
    let commit = crate::models::commit_renames(&fixture.repo, &swap, "Rename")
        .expect("the renames should succeed")
        .expect("the sources exist");
    assert_eq!(fixture.blob_at(commit, "note.md").as_deref(), Some("other\n"));
    assert_eq!(fixture.blob_at(commit, "spare.md").as_deref(), Some("first\n"));

    let before = head_of(&fixture);
    let onto_each_other = [
        ("note.md".to_owned(), "one.md".to_owned()),
        ("spare.md".to_owned(), "one.md".to_owned()),
    ];
    assert_conflict(crate::models::commit_renames(&fixture.repo, &onto_each_other, "Rename"));
    assert_eq!(head_of(&fixture), before, "HEAD must not move");
}

/// A rename that cannot be made leaves the ones before it unmade too.
#[test]
fn commit_renames_makes_all_of_them_or_none() {
    let fixture = write_fixture();
    let before = head_of(&fixture);

    let refused = [
        ("note.md".to_owned(), "moved.md".to_owned()),
        ("dir/other.md".to_owned(), "moved.md/other.md".to_owned()),
    ];
    assert_conflict(crate::models::commit_renames(&fixture.repo, &refused, "Rename"));

    let missing = [
        ("note.md".to_owned(), "moved.md".to_owned()),
        ("absent.md".to_owned(), "elsewhere.md".to_owned()),
    ];
    let renamed = crate::models::commit_renames(&fixture.repo, &missing, "Rename")
        .expect("a missing source is not an error");
    assert!(renamed.is_none());

    let bad = [
        ("note.md".to_owned(), "moved.md".to_owned()),
        ("dir/other.md".to_owned(), "/moved/other.md".to_owned()),
    ];
    assert_bad_path(crate::models::commit_renames(&fixture.repo, &bad, "Rename"));

    let none = crate::models::commit_renames(&fixture.repo, &[], "Rename")
        .expect("no renames is not an error");
    assert!(none.is_none());

    assert_eq!(head_of(&fixture), before, "HEAD must not move");
    assert_eq!(fixture.blob_at(before, "note.md").as_deref(), Some("first\n"));
}

/// One commit for the note and what is under it, on top of the HEAD it started from.
#[test]
fn commit_note_move_moves_a_note_and_its_directory_in_one_commit() {
    let fixture = write_fixture();
    crate::models::commit_save(&fixture.repo, "dir.md", b"dir\n", "Add").unwrap();
    crate::models::commit_save(&fixture.repo, "home.md", b"home\n", "Add").unwrap();
    let before = head_of(&fixture);
    let dir = fixture.blob_at(before, "dir.md");

    let moved = crate::models::commit_note_move(&fixture.repo, "dir.md", crate::note_moves::Destination::Under("home.md"), None, false)
        .expect("the move should succeed")
        .expect("the note exists");

    let commit = moved.commit.expect("a commit is made");
    assert_eq!(moved.renames, [
        ("dir.md".to_owned(), "home/dir.md".to_owned()),
        ("dir/other.md".to_owned(), "home/dir/other.md".to_owned()),
    ]);
    assert_eq!(fixture.blob_at(commit, "home/dir.md"), dir);
    assert_eq!(fixture.blob_at(commit, "home/dir/other.md").as_deref(), Some("other\n"));
    assert_eq!(fixture.blob_at(commit, "dir.md"), None);
    assert_eq!(fixture.blob_at(commit, "dir/other.md"), None);
    let made = fixture.repo.find_commit(commit).unwrap();
    assert_eq!(made.parent_ids().collect::<Vec<_>>(), [before], "one commit for the whole move");
    assert_eq!(
        made.message().ok(),
        Some("Move dir.md to home/dir.md\n\nWith it:\n\n- dir/other.md to home/dir/other.md\n"),
    );
}

/// A rename gives the file another name where it stands, and a note's children the new name with
/// it, in one commit, so they stay under it: renamed one by one, the note would stand for a while
/// apart from what is under it, and for good where a later rename were refused.
#[test]
fn commit_rename_in_place_renames_a_note_and_its_directory_in_one_commit() {
    use crate::models::{commit_rename_in_place, commit_save};
    // The fixture holds `dir/other.md`, which goes with the note covering it.
    let fixture = write_fixture();
    commit_save(&fixture.repo, "dir.md", b"dir\n", "Add").unwrap();
    let before = head_of(&fixture);
    let dir = fixture.blob_at(before, "dir.md");

    let tried = commit_rename_in_place(&fixture.repo, "dir.md", "folder.md", None, true).unwrap().unwrap();
    assert_eq!(tried.commit, None);
    assert_eq!(head_of(&fixture), before, "a dry run commits nothing");
    let renamed = commit_rename_in_place(&fixture.repo, "dir.md", "folder.md", None, false).unwrap().unwrap();
    assert_eq!(renamed.renames, tried.renames);
    let commit = renamed.commit.expect("a commit is made");
    let made = fixture.repo.find_commit(commit).unwrap();
    assert_eq!(made.parent_ids().collect::<Vec<_>>(), [before], "one commit for the whole rename");
    assert_eq!(made.message().ok(), Some("Rename dir.md to folder.md\n\nWith it:\n\n- dir/other.md to folder/other.md\n"));
    assert_eq!(fixture.blob_at(commit, "folder.md"), dir);
    assert_eq!(fixture.blob_at(commit, "folder/other.md").as_deref(), Some("other\n"));
    assert_eq!(fixture.blob_at(commit, "dir/other.md"), None);

    // Onto a file there, nothing is renamed, whether or not the file renamed covers anything: the
    // file there is what is in the way.
    commit_save(&fixture.repo, "plain.txt", b"plain\n", "Add").unwrap();
    assert_conflict(commit_rename_in_place(&fixture.repo, "plain.txt", "note.md", None, false));
    assert_conflict(commit_rename_in_place(&fixture.repo, "folder.md", "note.md", None, false));
    // Nor is a note made of a file carrying a time, nor a task given another UUID.
    commit_save(&fixture.repo, "draft.txt", b"---\ncreated_at: 2001-01-01 00:00:00+09:00\n---\n", "Add").unwrap();
    let refused = commit_rename_in_place(&fixture.repo, "draft.txt", "draft.md", None, false).expect_err("no note is made with that time");
    assert!(refused.downcast_ref::<crate::creation::Refused>().is_some(), "{refused:#}");
    let task = ".tasks/00000001-0000-4000-8000-000000000000.md";
    add_new(&fixture, task, b"a\n");
    let refused = commit_rename_in_place(&fixture.repo, task, "00000002-0000-4000-8000-000000000000.md", None, false)
        .expect_err("a task keeps its UUID");
    assert!(refused.downcast_ref::<crate::note_moves::Refused>().is_some(), "{refused:#}");
    let absent = commit_rename_in_place(&fixture.repo, "absent.md", "b.md", None, false).unwrap();
    assert!(absent.is_none());
}

/// A folder is made by the first file put in it, as Git keeps no empty directory, and a move into
/// one no note covers takes the files under the note along as a move under a note does. A task
/// goes into no folder.
#[test]
fn commit_note_move_puts_a_note_in_a_folder_made_for_it() {
    use crate::note_moves::Destination::Into;
    // The fixture holds `dir/other.md`, which goes with the note covering it.
    let fixture = write_fixture();
    add_new(&fixture, "dir.md", b"dir\n");
    let before = head_of(&fixture);

    let moved = crate::models::commit_note_move(&fixture.repo, "dir.md", Into("archive/2026"), None, false)
        .expect("the move should succeed")
        .expect("the note exists");
    let commit = moved.commit.expect("a commit is made");
    assert_eq!(fixture.repo.find_commit(commit).unwrap().parent_ids().collect::<Vec<_>>(), [before]);
    assert_eq!(fixture.blob_at(commit, "archive/2026/dir/other.md").as_deref(), Some("other\n"));
    assert_eq!(fixture.blob_at(commit, "dir.md"), None);

    // Where a file is, there is no folder to make.
    assert_conflict(crate::models::commit_note_move(&fixture.repo, "note.md", Into("archive/2026/dir.md"), None, true));
    let task = ".tasks/00000001-0000-4000-8000-000000000000.md";
    add_new(&fixture, task, b"a\n");
    let refused = crate::models::commit_move(&fixture.repo, crate::models::Tree::Tasks, task, Into("archive"), None, true)
        .expect_err("a task goes into no folder");
    assert!(refused.downcast_ref::<crate::note_moves::Refused>().is_some(), "{refused:#}");
    let top = crate::models::commit_move(&fixture.repo, crate::models::Tree::Tasks, task, Into(""), None, true)
        .unwrap()
        .unwrap();
    assert!(top.renames.is_empty(), "the top of the task tree is where it is");
}

/// A task's move is made as a note's is: its subtasks with it, in one commit.
#[test]
fn commit_move_moves_a_task_and_its_subtasks_in_one_commit() {
    let fixture = write_fixture();
    let a = ".tasks/00000001-0000-4000-8000-000000000000";
    let b = "00000002-0000-4000-8000-000000000000";
    let c = "00000003-0000-4000-8000-000000000000";
    add_new(&fixture, &format!("{a}.md"), b"a\n");
    add_new(&fixture, &format!(".tasks/{b}.md"), b"b\n");
    add_new(&fixture, &format!(".tasks/{b}/{c}.md"), b"c\n");
    let before = head_of(&fixture);
    // As they were saved, each with the creation time a save gives a note.
    let (task, subtask) = (fixture.blob_at(before, &format!(".tasks/{b}.md")), fixture.blob_at(before, &format!(".tasks/{b}/{c}.md")));

    let moved = crate::models::commit_move(
        &fixture.repo,
        crate::models::Tree::Tasks,
        &format!(".tasks/{b}.md"),
        crate::note_moves::Destination::Under(&format!("{a}.md")),
        None,
        false,
    )
        .expect("the move should succeed")
        .expect("the task exists");

    let commit = moved.commit.expect("a commit is made");
    assert_eq!(fixture.blob_at(commit, &format!("{a}/{b}.md")), task);
    assert_eq!(fixture.blob_at(commit, &format!("{a}/{b}/{c}.md")), subtask);
    assert_eq!(fixture.blob_at(commit, &format!(".tasks/{b}.md")), None);
    let made = fixture.repo.find_commit(commit).unwrap();
    assert_eq!(made.parent_ids().collect::<Vec<_>>(), [before], "one commit for the whole move");
}

#[test]
fn commit_note_move_only_tries_a_dry_run() {
    let fixture = write_fixture();
    crate::models::commit_save(&fixture.repo, "dir.md", b"dir\n", "Add").unwrap();
    let before = head_of(&fixture);

    let tried = crate::models::commit_note_move(&fixture.repo, "note.md", crate::note_moves::Destination::Under("dir.md"), None, true)
        .expect("the move could be made")
        .expect("the note exists");
    assert_eq!(tried.renames, [("note.md".to_owned(), "dir/note.md".to_owned())]);
    assert_eq!(tried.commit, None);

    // A file already at the path the note would take, which only making the renames finds.
    crate::models::commit_save(&fixture.repo, "dir/note.md", b"taken\n", "Add").unwrap();
    let before_refusal = head_of(&fixture);
    assert_conflict(crate::models::commit_note_move(&fixture.repo, "note.md", crate::note_moves::Destination::Under("dir.md"), None, true));
    assert_conflict(crate::models::commit_note_move(&fixture.repo, "note.md", crate::note_moves::Destination::Under("dir.md"), None, false));
    assert_eq!(head_of(&fixture), before_refusal, "HEAD must not move");
    assert_ne!(before, before_refusal);
}

/// A move across a month's end changes two files, and is one commit: neither the source nor the
/// destination is ever written without the other.
#[test]
fn commit_plan_changes_writes_every_month_a_change_reaches_in_one_commit() {
    use crate::plans::Change;
    let fixture = write_fixture();
    let task = "00000001-0000-4000-8000-000000000000";
    let other = "00000002-0000-4000-8000-000000000000";
    let open = |_: &str| Some("todo".to_owned());
    let plan = |date: &str, task: &str| Change::Plan { date: date.into(), task: task.into(), result: None, position: None };
    // By hand, with a comment a rewrite would lose.
    let october = format!("# Kept\n2026-10-31:\n    - task: {task}\n");
    crate::models::commit_save(&fixture.repo, ".mory/plans/2026-10.yaml", october.as_bytes(), "Add").unwrap();
    let before = head_of(&fixture);

    let moved = Change::Move { from: "2026-10-31".into(), to: "2026-11-01".into(), task: task.into(), position: None };
    let changed = crate::models::commit_plan_changes(&fixture.repo, &[plan("2026-11-01", other), moved], &open).unwrap();

    let commit = changed.commit.expect("a commit is made");
    assert_eq!(changed.months.keys().collect::<Vec<_>>(), ["2026-10", "2026-11"]);
    assert_eq!(fixture.blob_at(commit, ".mory/plans/2026-10.yaml").as_deref(), Some("2026-10-31: []\n"));
    assert_eq!(
        fixture.blob_at(commit, ".mory/plans/2026-11.yaml"),
        Some(format!("2026-11-01:\n    - task: {other}\n    - task: {task}\n")),
    );
    let made = fixture.repo.find_commit(commit).unwrap();
    assert_eq!(made.parent_ids().collect::<Vec<_>>(), [before], "one commit for both months");
    assert_eq!(made.message().ok(), Some("Update plans for 2026-10-31 and 2026-11-01"));
}

/// A month the changes leave saying what it said keeps the bytes it was written with.
#[test]
fn commit_plan_changes_makes_no_commit_where_the_plans_already_say_it() {
    use crate::plans::Change;
    let fixture = write_fixture();
    let task = "00000001-0000-4000-8000-000000000000";
    let open = |_: &str| Some("todo".to_owned());
    let october = format!("# Kept\n2026-10-05: [{{task: {task}}}]\n");
    crate::models::commit_save(&fixture.repo, ".mory/plans/2026-10.yaml", october.as_bytes(), "Add").unwrap();
    let before = head_of(&fixture);

    let again = Change::Plan { date: "2026-10-05".into(), task: task.into(), result: None, position: Some(0) };
    let changed = crate::models::commit_plan_changes(&fixture.repo, &[again], &open).unwrap();
    assert_eq!(changed.commit, None);
    assert!(changed.months.is_empty());
    // A month with no file is not given one to say it plans nothing.
    let nothing = Change::Collect { today: "2026-12-01".into() };
    let changed = crate::models::commit_plan_changes(&fixture.repo, &[nothing], &|_| Some("done".to_owned())).unwrap();
    assert_eq!(changed.commit, None);
    assert_eq!(head_of(&fixture), before, "HEAD must not move");
}

/// One refusal refuses every change asked for with it, and a month that does not read is never
/// written from what could be read of it.
#[test]
fn commit_plan_changes_refuses_all_of_them_or_none() {
    use crate::plans::Change;
    let fixture = write_fixture();
    let task = "00000001-0000-4000-8000-000000000000";
    let open = |_: &str| Some("todo".to_owned());
    let plan = |date: &str| Change::Plan { date: date.into(), task: task.into(), result: None, position: None };
    crate::models::commit_save(&fixture.repo, ".mory/plans/2026-09.yaml", b"2026-09-01: nothing\n", "Add").unwrap();
    let before = head_of(&fixture);
    let refused = |changes: &[Change]| {
        let error = crate::models::commit_plan_changes(&fixture.repo, changes, &open).expect_err("refused");
        error.downcast::<crate::models::PlanRefused>().expect("a refusal, not a failure").0
    };

    let unplan = Change::Unplan { date: "2026-10-06".into(), task: task.into() };
    assert_eq!(refused(&[plan("2026-10-05"), unplan]), "This task is not planned on that date.");
    assert!(refused(&[plan("2026-09-02")]).starts_with(".mory/plans/2026-09.yaml is invalid; fix it before writing:"));
    assert_eq!(refused(&[plan("2026-9-2")]), "Use a valid date in YYYY-MM-DD format.");
    assert_eq!(head_of(&fixture), before, "HEAD must not move");
}

/// Collecting reads every month there is, passes over a past one that does not read, and says
/// which.
#[test]
fn commit_plan_changes_collects_from_every_month_that_reads() {
    use crate::plans::Change;
    let fixture = write_fixture();
    let task = "00000001-0000-4000-8000-000000000000";
    let done = "00000002-0000-4000-8000-000000000000";
    let status = |uuid: &str| Some(if uuid == done { "done" } else { "backlog" }.to_owned());
    let plan = |date: &str, task: &str| Change::Plan { date: date.into(), task: task.into(), result: None, position: None };
    let planned = [plan("2026-09-30", task), plan("2026-09-30", done), plan("2026-10-02", task)];
    crate::models::commit_plan_changes(&fixture.repo, &planned, &status).unwrap();
    crate::models::commit_save(&fixture.repo, ".mory/plans/2026-08.yaml", b"2026-08-01: nothing\n", "Add").unwrap();
    // Not a month's file, so not read as one.
    crate::models::commit_save(&fixture.repo, ".mory/plans/2026-13.yaml", b"nothing\n", "Add").unwrap();
    let before = head_of(&fixture);

    let collect = [Change::Collect { today: "2026-10-03".into() }];
    let changed = crate::models::commit_plan_changes(&fixture.repo, &collect, &status).unwrap();

    let commit = changed.commit.expect("a commit is made");
    assert_eq!(changed.left_out, ["2026-08"]);
    assert_eq!(
        fixture.blob_at(commit, ".mory/plans/2026-09.yaml"),
        Some(format!("2026-09-30:\n    - task: {task}\n      result: missed\n    - task: {done}\n")),
    );
    assert_eq!(
        fixture.blob_at(commit, ".mory/plans/2026-10.yaml"),
        Some(format!("2026-10-02:\n    - task: {task}\n      result: missed\n2026-10-03:\n    - task: {task}\n")),
    );
    assert_eq!(fixture.blob_at(commit, ".mory/plans/2026-08.yaml").as_deref(), Some("2026-08-01: nothing\n"));
    let made = fixture.repo.find_commit(commit).unwrap();
    assert_eq!(made.parent_ids().collect::<Vec<_>>(), [before], "one commit for every month");
    assert_eq!(made.message().ok(), Some("Collect undone tasks on 2026-10-03"));
    // Nothing is left to collect, so nothing is committed, and the month left out is still named.
    let again = crate::models::commit_plan_changes(&fixture.repo, &collect, &status).unwrap();
    assert_eq!((again.commit, again.left_out), (None, vec!["2026-08".to_owned()]));
}

/// Collecting onto a day that already holds the task leaves that day's month unwritten when the
/// entry missed is in another month, and what the day holds is still said: `collect_undone`
/// answers with it.
#[test]
fn commit_plan_changes_says_what_a_day_holds_in_a_month_it_did_not_write() {
    use crate::plans::{Change, Entry};
    let fixture = write_fixture();
    let task = "00000001-0000-4000-8000-000000000000";
    let open = |_: &str| Some("todo".to_owned());
    let plan = |date: &str| Change::Plan { date: date.into(), task: task.into(), result: None, position: None };
    crate::models::commit_plan_changes(&fixture.repo, &[plan("2026-10-31"), plan("2026-11-01")], &open).unwrap();

    let collect = [Change::Collect { today: "2026-11-01".into() }];
    let changed = crate::models::commit_plan_changes(&fixture.repo, &collect, &open).unwrap();

    assert!(changed.commit.is_some());
    assert_eq!(changed.months.keys().collect::<Vec<_>>(), ["2026-10"]);
    assert_eq!(changed.days.get("2026-11-01"), Some(&vec![Entry { task: task.into(), result: None }]));
}

/// New files made together are one commit, and none is written if one of them cannot be.
#[test]
fn commit_new_files_writes_all_or_none() {
    let fixture = write_fixture();
    let before = head_of(&fixture);
    let file = |path: &str, content: &str| (path.to_owned(), content.as_bytes().to_vec());

    for (taken, why) in [
        (file("note.md", "x"), "note.md already exists"),
        (file("dir", "x"), "dir is a directory"),
        (file("note.md/x.md", "x"), "note.md is a file, so note.md/x.md cannot be created under it"),
        // The same path twice: the second would replace the first.
        (file("a.md", "x"), "a.md already exists"),
    ] {
        let refused = crate::models::commit_new_files(&fixture.repo, &[file("a.md", "a"), taken], "Add")
            .expect_err("a taken path refuses the whole write");
        assert_eq!(refused.downcast_ref::<crate::models::PathConflict>().map(ToString::to_string).as_deref(), Some(why));
        assert_eq!(head_of(&fixture), before, "HEAD must not move");
    }
    assert_bad_path(crate::models::commit_new_files(&fixture.repo, &[file("a.md", "a"), file("../b.md", "b")], "Add"));

    let commit = crate::models::commit_new_files(&fixture.repo, &[file("a.md", "a"), file("b/c.md", "c")], "Add two")
        .expect("both are new");
    assert_eq!(fixture.blob_at(commit, "a.md").as_deref(), Some("a"));
    assert_eq!(fixture.blob_at(commit, "b/c.md").as_deref(), Some("c"));
    assert_eq!(fixture.blob_at(commit, "note.md").as_deref(), Some("first\n"));
    assert_eq!(fixture.repo.find_commit(commit).unwrap().parent_ids().collect::<Vec<_>>(), [before]);
    assert_eq!(message_of(&fixture, commit), "Add two");
}

/// A subtask is made only under a task that is there, in HEAD or before it among the files made
/// with it, as quick add makes a task and then what is under it. One made under a task deleted
/// since, from an editor left open, would be drawn at the top of the tree with nothing to say what
/// it was part of: what deleting a task with subtasks is refused for.
#[test]
fn commit_new_files_makes_a_subtask_only_under_a_task_that_is_there() {
    use crate::models::{commit_delete, commit_new_files};
    let fixture = write_fixture();
    let a = "00000001-0000-4000-8000-000000000000";
    let b = "00000002-0000-4000-8000-000000000000";
    let c = "00000003-0000-4000-8000-000000000000";
    let d = "00000004-0000-4000-8000-000000000000";
    let task = |path: String| (path, b"# Task\n".to_vec());
    let before = head_of(&fixture);

    for files in [
        vec![task(format!(".tasks/{a}/{b}.md"))],
        // After the task it would be under, which would be made too late to hold it.
        vec![task(format!(".tasks/{a}/{b}.md")), task(format!(".tasks/{a}.md"))],
        // A file of that UUID elsewhere has another directory.
        vec![task(format!(".tasks/{d}.md")), task(format!(".tasks/{d}/{a}.md")), task(format!(".tasks/{a}/{b}.md"))],
    ] {
        let refused = commit_new_files(&fixture.repo, &files, "Add").expect_err("there is no task to be under");
        let why = refused.downcast_ref::<crate::note_moves::Refused>().unwrap_or_else(|| panic!("{refused:#}"));
        assert!(why.0.contains(&format!(".tasks/{a}/")), "{why}");
    }
    assert_eq!(head_of(&fixture), before, "HEAD must not move");

    // Made first among them, under a readable name, and then from HEAD.
    let made = commit_new_files(
        &fixture.repo,
        &[task(format!(".tasks/plan-{a}.md")), task(format!(".tasks/{a}/{b}.md")), task(format!(".tasks/{a}/{b}/{c}.md"))],
        "Add",
    ).unwrap();
    assert!(fixture.blob_at(made, &format!(".tasks/{a}/{b}/{c}.md")).is_some());
    commit_new_files(&fixture.repo, &[task(format!(".tasks/{a}/{d}.md"))], "Add").unwrap();

    // Deleted since: what the web app's editor for a new subtask meets once its parent has gone.
    commit_delete(&fixture.repo, &format!(".tasks/{a}/{d}.md"), "Delete", None).unwrap().unwrap();
    let after = head_of(&fixture);
    let refused = commit_new_files(&fixture.repo, &[task(format!(".tasks/{a}/{d}/x-{c}.md"))], "Add").unwrap_err();
    assert!(refused.downcast_ref::<crate::note_moves::Refused>().is_some(), "{refused:#}");
    assert_eq!(head_of(&fixture), after, "HEAD must not move");
}

/// A task is deleted in one commit, and not while a subtask is under it.
#[test]
fn commit_task_delete_refuses_a_task_with_subtasks() {
    let fixture = write_fixture();
    let a = ".tasks/00000001-0000-4000-8000-000000000000";
    let b = "00000002-0000-4000-8000-000000000000";
    add_new(&fixture, &format!("{a}.md"), b"a\n");
    add_new(&fixture, &format!("{a}/{b}.md"), b"b\n");
    let before = head_of(&fixture);

    let refused = crate::models::commit_task_delete(&fixture.repo, &format!("{a}.md"), "Delete", None)
        .expect_err("a task with a subtask is not deleted");
    assert!(refused.downcast_ref::<crate::note_moves::Refused>().is_some_and(|why| why.0.starts_with("It has subtasks.")));
    let not_a_task = crate::models::commit_task_delete(&fixture.repo, "note.md", "Delete", None)
        .expect_err("a note is not a task");
    assert!(not_a_task.downcast_ref::<crate::note_moves::Refused>().is_some());
    let absent = crate::models::commit_task_delete(&fixture.repo, ".tasks/00000009-0000-4000-8000-000000000000.md", "Delete", None);
    assert_eq!(absent.unwrap(), None);
    assert_eq!(head_of(&fixture), before, "HEAD must not move");

    // The subtask first, and then the task has nothing under it.
    let child = crate::models::commit_task_delete(&fixture.repo, &format!("{a}/{b}.md"), "Delete the subtask", None)
        .unwrap()
        .expect("the subtask is deleted");
    assert_eq!(fixture.blob_at(child, &format!("{a}/{b}.md")), None);
    let parent = crate::models::commit_task_delete(&fixture.repo, &format!("{a}.md"), "Delete the task", None)
        .unwrap()
        .expect("the task is deleted");
    assert_eq!(fixture.blob_at(parent, &format!("{a}.md")), None);
    assert_eq!(fixture.repo.find_commit(parent).unwrap().parent_ids().collect::<Vec<_>>(), [child]);
}

#[test]
fn commit_note_move_makes_no_commit_where_there_is_nothing_to_move() {
    let fixture = write_fixture();
    let before = head_of(&fixture);

    let there = crate::models::commit_note_move(&fixture.repo, "note.md", crate::note_moves::Destination::Into(""), None, false)
        .expect("a note already there is not an error")
        .expect("the note exists");
    assert!(there.renames.is_empty());
    assert_eq!(there.commit, None);

    let absent = crate::models::commit_note_move(&fixture.repo, "absent.md", crate::note_moves::Destination::Into(""), None, false)
        .expect("a missing note is not an error");
    assert_eq!(absent, None);

    let refused = crate::models::commit_note_move(&fixture.repo, "note.md", crate::note_moves::Destination::Under("note.md"), None, false)
        .expect_err("a note does not go under itself");
    assert!(refused.downcast_ref::<crate::note_moves::Refused>().is_some());

    assert_eq!(head_of(&fixture), before, "HEAD must not move");
}

/// A browser names an upload, so `image.png` is as likely a second picture as a new version of
/// the first, and replacing it would change every note that shows it.
#[test]
fn commit_files_refuses_each_file_that_would_replace_or_remove_one() {
    use crate::models::Uploaded::{Refused, Written};
    let fixture = write_fixture();

    let files = vec![
        (b"note.md".to_vec(), b"replacement".to_vec()),
        (b"new.png".to_vec(), b"one".to_vec()),
        (b"new.png".to_vec(), b"two".to_vec()),
        (b"dir".to_vec(), b"file".to_vec()),
        (b"note.md/x.png".to_vec(), b"under".to_vec()),
    ];
    let (commit, outcomes) = crate::models::commit_files(&fixture.repo, &files, None)
        .expect("the upload should succeed");

    // Each says what to do instead, which only for a file in the way is to delete it.
    let taken = "A file is uploaded only where there is none: upload it under another name, or \
                 delete the one there first if it is meant to be replaced.";
    assert_eq!(outcomes, [
        Refused(format!("note.md already exists. {taken}")),
        Written,
        Refused(format!("new.png already exists. {taken}")),
        Refused("dir is a directory. Upload it under another name.".to_owned()),
        Refused("note.md is a file, so note.md/x.png cannot be created under it. Upload it under another path.".to_owned()),
    ]);
    let commit = commit.expect("one file was new, so there is a commit");
    assert_eq!(fixture.blob_at(commit, "new.png").as_deref(), Some("one"));
    assert_eq!(fixture.blob_at(commit, "note.md").as_deref(), Some("first\n"));
    assert_eq!(fixture.blob_at(commit, "dir/other.md").as_deref(), Some("other\n"));
    assert_eq!(message_of(&fixture, commit), "Upload 1 files");
}

/// Uploading the same file again, as a retry after a lost response does, takes nothing away.
#[test]
fn commit_files_accepts_the_same_content_again_without_committing() {
    let fixture = write_fixture();
    let before = head_of(&fixture);

    let files = vec![(b"note.md".to_vec(), b"first\n".to_vec())];
    let (commit, outcomes) = crate::models::commit_files(&fixture.repo, &files, None)
        .expect("the upload should succeed");

    assert_eq!(outcomes, [crate::models::Uploaded::Unchanged]);
    assert_eq!(commit, None);
    assert_eq!(head_of(&fixture), before, "HEAD must not move");
}

/// An uploaded note is made as a note is made any other way: given the time it is uploaded, and
/// refused, that file alone and with why, where it carries a `created_at` of its own. A file that
/// is no note is committed as it is, whatever it holds.
#[test]
fn commit_files_gives_an_uploaded_note_its_creation_time() {
    use crate::models::Uploaded::{Refused, Written};
    let fixture = write_fixture();
    let backdated = "---\ncreated_at: 2001-01-01 00:00:00+09:00\n---\n# Backdated\n";
    let files = vec![
        (b"plain.md".to_vec(), b"# Plain\n".to_vec()),
        (b"backdated.md".to_vec(), backdated.as_bytes().to_vec()),
        (b"Backdated.markdown".to_vec(), backdated.as_bytes().to_vec()),
        (b"backdated.txt".to_vec(), backdated.as_bytes().to_vec()),
    ];
    let (commit, outcomes) = crate::models::commit_files(&fixture.repo, &files, None)
        .expect("the upload should succeed");

    assert!(matches!(&outcomes[..], [Written, Refused(_), Refused(_), Written]), "{outcomes:?}");
    for outcome in &outcomes[1..3] {
        let why = outcome.reason().unwrap();
        assert!(why.contains("given its `created_at` by moried") && why.contains("Remove the key"), "{why}");
    }
    let commit = commit.expect("two files were written");
    let plain = fixture.blob_at(commit, "plain.md").unwrap();
    assert!(plain.starts_with("---\ncreated_at: ") && plain.ends_with("---\n\n# Plain\n"), "{plain:?}");
    assert_eq!(fixture.blob_at(commit, "backdated.md"), None);
    assert_eq!(fixture.blob_at(commit, "Backdated.markdown"), None);
    assert_eq!(fixture.blob_at(commit, "backdated.txt").as_deref(), Some(backdated));
    assert_eq!(message_of(&fixture, commit), "Upload 2 files");
}

fn assert_bad_path(result: anyhow::Result<impl std::fmt::Debug>) {
    let error = result.expect_err("the write should have been refused");
    assert!(
        error.downcast_ref::<crate::models::BadPath>().is_some(),
        "the refusal should be a BadPath, not {error:#}",
    );
}

/// `write_tree` drops a leading `/`, so `/dir/other.md` lands on `dir/other.md` while
/// `path_taken`, comparing bytes, finds nothing there: a rename to such a path reported success
/// and left one of the two files out of the tree, and a create-only save replaced what was there.
/// A rename now takes a name, which holds no slash.
#[test]
fn a_write_refuses_a_path_the_tree_would_store_under_another_name() {
    let fixture = write_fixture();
    let before = head_of(&fixture);

    let refused = crate::models::commit_rename_in_place(&fixture.repo, "note.md", "/other.md", None, false)
        .expect_err("a name holds no slash");
    assert!(refused.downcast_ref::<crate::note_moves::Refused>().is_some(), "{refused:#}");
    assert_bad_path(crate::models::commit_save(&fixture.repo, "/note.md", b"replaced\n", "Save"));
    assert_bad_path(crate::models::commit_save_checked(
        &fixture.repo, "/note.md", b"replaced\n", "Save", "absent",
    ));
    for path in ["dir//other.md", "dir/", "./note.md", "dir/../note.md", ".git/config", ""] {
        assert_bad_path(crate::models::commit_save(&fixture.repo, path, b"x\n", "Save"));
    }

    assert_eq!(head_of(&fixture), before, "HEAD must not move");
    assert_eq!(fixture.blob_at(head_of(&fixture), "note.md").as_deref(), Some("first\n"));
    assert_eq!(fixture.blob_at(head_of(&fixture), "dir/other.md").as_deref(), Some("other\n"));
}

/// libgit2 refused `..` and `.git` only at `index.add`, which failed the whole upload.
#[test]
fn commit_files_refuses_a_bad_name_alone() {
    use crate::models::Uploaded::{Refused, Written};
    let fixture = write_fixture();

    let files = vec![
        (b"/note.md".to_vec(), b"replacement".to_vec()),
        (b"../x.png".to_vec(), b"outside".to_vec()),
        (b".git/config".to_vec(), b"config".to_vec()),
        (b"new.png".to_vec(), b"one".to_vec()),
    ];
    let (commit, outcomes) = crate::models::commit_files(&fixture.repo, &files, None)
        .expect("the upload should succeed");

    assert!(matches!(outcomes.as_slice(), [Refused(_), Refused(_), Refused(_), Written]), "{outcomes:?}");
    assert_eq!(outcomes[2].reason(), Some(".git/config must not contain ., .. or .git. Upload it under another name."));
    let commit = commit.expect("one file was new, so there is a commit");
    assert_eq!(fixture.blob_at(commit, "new.png").as_deref(), Some("one"));
    assert_eq!(fixture.blob_at(commit, "note.md").as_deref(), Some("first\n"));
}

/// An upload makes no file in the task tree, as a save and a rename make none: the browser names
/// a file by its base name, but the name is whatever the request says, and a task made of one
/// would be a task nothing had checked.
#[test]
fn commit_files_makes_no_file_in_the_task_tree() {
    use crate::models::Uploaded::{Refused, Written};
    let fixture = write_fixture();

    let files = vec![
        (b".tasks/00000001-0000-4000-8000-000000000000.md".to_vec(), b"---\ntask:\n    status: done\n---\n# T\n".to_vec()),
        (b".tasks/00000001-0000-4000-8000-000000000000/plot.png".to_vec(), b"png".to_vec()),
        (b".tasksx.png".to_vec(), b"one".to_vec()),
    ];
    let (commit, outcomes) = crate::models::commit_files(&fixture.repo, &files, None)
        .expect("the upload should succeed");

    assert!(matches!(outcomes.as_slice(), [Refused(_), Refused(_), Written]), "{outcomes:?}");
    assert!(outcomes[0].reason().is_some_and(|reason| reason.contains("New task")), "{outcomes:?}");
    let commit = commit.expect("one file was new, so there is a commit");
    assert_eq!(fixture.blob_at(commit, ".tasks/00000001-0000-4000-8000-000000000000.md"), None);
    assert_eq!(fixture.blob_at(commit, ".tasksx.png").as_deref(), Some("one"));
}




/// Every Markdown file under `dir`, for the tests that run against a real notes repository.
fn corpus_notes(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut notes = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(path) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&path) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            }
            else if path.extension().and_then(|e| e.to_str()) == Some("md") {
                notes.push(path);
            }
        }
    }
    notes
}

/// Every frontmatter edit the MCP tools make, run against a real notes repository.
///
/// Ignored by default: it needs a corpus, and the only honest corpus is somebody's actual notes.
/// Point it at one and run it whenever `mcp::frontmatter` changes:
///
/// ```shell
/// MORY_CORPUS=/path/to/notes cargo test frontmatter_edits_a_real_corpus -- --ignored --nocapture
/// ```
///
/// Three passes, asserting the things the module claims.
///
/// **Adding a key and removing it again is byte-identical.** This is the ordinary shape of an
/// edit and the whole reason the editor is textual: it must hold for every note but one whose YAML
/// is invalid, which is refused. Re-serializing the block with `serde_yaml` instead reproduces
/// hardly any.
///
/// **Changing every scalar and changing it back preserves the note's meaning and its body.** Not
/// its bytes: this pass overwrites block scalars, which destroys the body indentation the author
/// chose and the white space on lines that held only indentation, and no amount of care can put
/// those back once they are gone. A single real edit keeps them, because the lines are still
/// there to read the indentation from.
///
/// **An occurrence added to a list and removed again is byte-identical, and so is the meaning of
/// a list with each item taken out and put back.** The meaning only, for the same reason as
/// above: an item put back is written in block style, whatever style it was taken out in.
#[test]
#[ignore]
fn frontmatter_edits_a_real_corpus() {
    use crate::mcp::frontmatter::{apply, Change, Note};
    use serde_yaml::Value;

    let Ok(dir) = std::env::var("MORY_CORPUS") else {
        eprintln!("set MORY_CORPUS to a notes repository to run this");
        return;
    };

    let notes = corpus_notes(Path::new(&dir));

    let (mut with_frontmatter, mut exact, mut declined) = (0, 0, 0);
    let (mut touched, mut same_meaning, mut declined_deep) = (0, 0, 0);
    let (mut lists, mut lists_exact, mut lists_declined) = (0, 0, 0);
    let (mut items_restored, mut items_declined) = (0, 0);

    for path in &notes {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        if !text.starts_with("---\n") {
            continue;
        }
        with_frontmatter += 1;

        // Pass one: a key that no note has, added and taken away again.
        match apply(&text, &[Change::set(&["mory_corpus_probe"], "x")])
            .and_then(|edited| apply(&edited, &[Change::remove(&["mory_corpus_probe"])]))
        {
            Ok(restored) => {
                assert_eq!(
                    restored,
                    text,
                    "{}: adding and removing a key changed the note",
                    path.display(),
                );
                exact += 1;
            },
            // Declining is a correct outcome -- an unparseable note, or flow style -- and the
            // count is what is worth watching.
            Err(_) => declined += 1,
        }

        // Pass two: every scalar the task and event tools can reach, changed and changed back.
        let Ok(Value::Mapping(root)) = serde_yaml::from_str::<Value>(&Note::parse(&text).block)
        else {
            continue;
        };

        // Pass three: every list of occurrences, added to and taken from.
        if let Some(Value::Mapping(events)) = root.get(Value::String("events".into())) {
            for (name, event) in events {
                let (Value::String(name), Value::Mapping(fields)) = (name, event) else {
                    continue;
                };
                for key in ["instances", "times"] {
                    let Some(Value::Sequence(items)) = fields.get(Value::String(key.into())) else {
                        continue;
                    };
                    let list = ["events", name.as_str(), key];
                    lists += 1;
                    let probe = serde_yaml::Mapping::from_iter([("start".into(), "2099-01-01".into())]);
                    match apply(&text, &[Change::insert(&list, items.len(), Value::Mapping(probe))])
                        .and_then(|edited| apply(&edited, &[Change::remove_item(&list, items.len())]))
                    {
                        Ok(restored) => {
                            assert_eq!(
                                restored,
                                text,
                                "{}: adding and removing an occurrence of {name:?} changed the note",
                                path.display(),
                            );
                            lists_exact += 1;
                        },
                        Err(_) => lists_declined += 1,
                    }
                    for (index, item) in items.iter().enumerate() {
                        let put_back = [Change::remove_item(&list, index), Change::insert(&list, index, item.clone())];
                        match apply(&text, &put_back) {
                            Ok(restored) => {
                                let after = Note::parse(&restored);
                                let parsed: Value = serde_yaml::from_str(&after.block).unwrap_or_else(|e| {
                                    panic!("{}: the edit produced invalid YAML: {e}", path.display())
                                });
                                assert_eq!(
                                    parsed,
                                    Value::Mapping(root.clone()),
                                    "{}: putting back item {index} of {name:?} did not restore it",
                                    path.display(),
                                );
                                assert_eq!(after.body, Note::parse(&text).body, "{}", path.display());
                                items_restored += 1;
                            },
                            Err(_) => items_declined += 1,
                        }
                    }
                }
            }
        }

        let mut restore = Vec::new();
        if let Some(Value::Mapping(task)) = root.get(Value::String("task".into())) {
            for (key, value) in task {
                if let (Value::String(key), value) = (key, value) {
                    if !matches!(value, Value::Mapping(_)) {
                        restore.push(Change::set(&["task", key], value.clone()));
                    }
                }
            }
        }
        if let Some(Value::Mapping(events)) = root.get(Value::String("events".into())) {
            for (name, event) in events {
                let (Value::String(name), Value::Mapping(fields)) = (name, event) else {
                    continue;
                };
                for (key, value) in fields {
                    if let (Value::String(key), value) = (key, value) {
                        if !matches!(value, Value::Mapping(_) | Value::Sequence(_)) {
                            restore.push(Change::set(&["events", name, key], value.clone()));
                        }
                    }
                }
            }
        }
        if restore.is_empty() {
            continue;
        }
        touched += 1;

        let disturb = restore
            .iter()
            .map(|change| match change {
                Change::Set { path, .. } => Change::Set {
                    path: path.clone(),
                    value: Value::String("corpus-probe".to_owned()),
                },
                other => other.clone(),
            })
            .collect::<Vec<_>>();

        match apply(&text, &disturb).and_then(|edited| apply(&edited, &restore)) {
            Ok(restored) => {
                let after = Note::parse(&restored);
                let parsed: Value = serde_yaml::from_str(&after.block).unwrap_or_else(|e| {
                    panic!("{}: the edit produced invalid YAML: {e}", path.display())
                });
                assert_eq!(
                    parsed,
                    Value::Mapping(root.clone()),
                    "{}: restoring every value did not restore the note's meaning",
                    path.display(),
                );
                assert_eq!(
                    after.body,
                    Note::parse(&text).body,
                    "{}: a frontmatter edit changed the body",
                    path.display(),
                );
                same_meaning += 1;
            },
            Err(_) => declined_deep += 1,
        }
    }

    println!("notes with frontmatter:             {with_frontmatter}");
    println!("  add and remove is byte-identical: {exact}");
    println!("  declined with an explanation:     {declined}");
    println!("notes carrying a task or an event:  {touched}");
    println!("  meaning and body preserved:       {same_meaning}");
    println!("  declined with an explanation:     {declined_deep}");
    println!("lists of occurrences:               {lists}");
    println!("  add and remove is byte-identical: {lists_exact}");
    println!("  declined with an explanation:     {lists_declined}");
    println!("  items taken out and put back:     {items_restored}");
    println!("  declined with an explanation:     {items_declined}");
    assert!(with_frontmatter > 0, "the corpus held no frontmatter");
}

/// What the alarm scheduler costs each minute on a real notes repository.
///
/// Ignored by default, like `frontmatter_edits_a_real_corpus`: the only honest corpus is somebody's
/// actual notes, and a debug build's timings mean nothing, so run it in release:
///
/// ```shell
/// MORY_CORPUS=/path/to/notes cargo test --release scheduler_cost_on_a_real_corpus -- --ignored --nocapture
/// ```
///
/// criterion is driven from here because the crate is a binary, so a `benches/` target could not
/// import `Schedule`. `configure_from_args` is left out: it would read the test harness's flags as
/// its own.
///
/// **What counts as cheap**, decided before the first run: a pass under 10 ms for one zone. The
/// scheduler makes one pass per zone with a subscriber each minute, so that is a small share of a
/// minute and nothing in it is worth restructuring for speed. Over that, the passes are worth
/// making cheaper, in the order the numbers point to.
#[test]
#[ignore]
fn scheduler_cost_on_a_real_corpus() {
    use std::hint::black_box;

    use chrono::{Duration, Utc};
    use criterion::{BatchSize, Criterion};

    use crate::alarms::{task_dates, Defaults, Reach};
    use crate::models::ListEntry;
    use crate::note_events::Reader;
    use crate::schedule::{alarms_between, Schedule};

    let Ok(dir) = std::env::var("MORY_CORPUS") else {
        eprintln!("set MORY_CORPUS to a notes repository to run this");
        return;
    };
    let root = Path::new(&dir);
    // Listed by their path in the repository, as the cache lists them, so that `.tasks/` is the
    // task tree.
    let entries: Vec<ListEntry> = corpus_notes(root)
        .iter()
        .filter_map(|path| Some(listed_note(path.strip_prefix(root).ok()?, &std::fs::read(path).ok()?)))
        .collect();
    assert!(!entries.is_empty(), "the corpus held no notes");

    let defaults = Defaults::default();
    let schedule = Schedule::new(entries.clone(), defaults.clone());
    // The reach is one number for the whole listing, so one wide alarm widens the window every
    // rule is expanded over. The corpus may have no rule to expand, so a daily one stands in, with
    // the furthest an alarm may be set, and without it for the same listing to be compared with.
    let with_rule = |extra: &[(&str, &str)]| {
        let mut entries = entries.clone();
        entries.push(ListEntry::note(
            "rule.md",
            "events: { Daily: { start: '2024-01-01 09:00', repeat: { freq: daily } } }",
        ));
        entries.extend(extra.iter().map(|(path, yaml)| ListEntry::note(path, yaml)));
        entries
    };
    let rule_entries = with_rule(&[]);
    let wide_entries =
        with_rule(&[("wide.md", "events: { Wide: { start: '2030-01-01 09:00', alarms: [-366d] } }")]);
    let rule = Schedule::new(rule_entries.clone(), defaults.clone());
    let wide = Schedule::new(wide_entries.clone(), defaults.clone());

    // What `plan` asks for in the steady state: from the last look, a `CHECK_INTERVAL` ago, to a
    // `CHECK_INTERVAL` ahead.
    let now = Utc::now();
    let (after, until) = (now - Duration::seconds(60), now + Duration::seconds(60));
    let reader = |zone| Reader { zone, now };
    let zones = [chrono_tz::Asia::Tokyo, chrono_tz::America::Los_Angeles, chrono_tz::Europe::London];

    let declaring = |key: &str| {
        entries
            .iter()
            .filter(|entry| entry.metadata.as_ref().and_then(|metadata| metadata.get(key)).is_some())
            .count()
    };
    println!("notes in the listing:        {}", entries.len());
    println!("notes declaring events:      {}", declaring("events"));
    println!("notes declaring a task:      {}", declaring("task"));
    println!("reach of the listing:        {:?}", Reach::of(&entries, &defaults));
    println!("reach with a -366d alarm:    {:?}", Reach::of(&wide_entries, &defaults));
    println!("task dates:                  {}", task_dates(&entries, &reader(zones[0])).len());
    println!("alarms in the span:          {}", alarms_between(&schedule, after, until, &reader(zones[0])).len());

    let mut criterion = Criterion::default().without_plots();
    criterion.bench_function("alarms_between, one zone", |b| {
        b.iter(|| alarms_between(black_box(&schedule), after, until, &reader(zones[0])));
    });
    criterion.bench_function("alarms_between, three zones", |b| {
        b.iter(|| {
            for zone in zones {
                black_box(alarms_between(black_box(&schedule), after, until, &reader(zone)));
            }
        });
    });
    criterion.bench_function("alarms_between, one zone, a daily rule", |b| {
        b.iter(|| alarms_between(black_box(&rule), after, until, &reader(zones[0])));
    });
    criterion.bench_function("alarms_between, one zone, a daily rule and a -366d alarm", |b| {
        b.iter(|| alarms_between(black_box(&wide), after, until, &reader(zones[0])));
    });
    criterion.bench_function("task_dates", |b| {
        b.iter(|| task_dates(black_box(&entries), &reader(zones[0])));
    });
    criterion.bench_function("Reach::of", |b| b.iter(|| Reach::of(black_box(&entries), &defaults)));
    criterion.bench_function("Schedule::new", |b| {
        b.iter_batched(
            || entries.clone(),
            |entries| Schedule::new(entries, defaults.clone()),
            BatchSize::LargeInput,
        );
    });
}

/// What the task and event tools emit, validated against the schema the frontend validates with.
///
/// `frontend/src/metadata-schema.json` stays the only copy. `include_str!` reaches it from the
/// repository checkout, where both components exist; the Docker build copies only `backend/` and
/// never compiles tests, so it never sees this.
#[cfg(test)]
const METADATA_SCHEMA: &str = include_str!("../../frontend/src/metadata-schema.json");

#[test]
fn the_task_tools_emit_frontmatter_the_frontend_would_accept() {
    use crate::mcp::frontmatter::{apply, Change, Note};

    let schema: serde_json::Value =
        serde_json::from_str(METADATA_SCHEMA).expect("the schema should be JSON");
    let validator = jsonschema::validator_for(&schema).expect("the schema should compile");

    // One case per member of the status union, each carrying exactly the keys that member
    // requires -- the shapes `status_changes` produces.
    let statuses: Vec<Vec<Change>> = vec![
        vec![Change::set(&["task", "status", "kind"], "todo")],
        vec![Change::set(&["task", "status", "kind"], "in_progress")],
        vec![
            Change::set(&["task", "status", "kind"], "waiting"),
            Change::set(&["task", "status", "waiting_for"], "a reply"),
            Change::set(&["task", "status", "contact"], "someone"),
        ],
        vec![
            Change::set(&["task", "status", "kind"], "blocked"),
            Change::set(&["task", "status", "blocked_by"], "the other thing"),
        ],
        vec![
            Change::set(&["task", "status", "kind"], "on_hold"),
            Change::set(&["task", "status", "hold_reason"], "waiting on budget"),
            Change::set(&["task", "status", "review_at"], "2026-04-01"),
        ],
        vec![
            Change::set(&["task", "status", "kind"], "done"),
            Change::set(&["task", "status", "completed_at"], "2026-03-15 18:17:46+09:00"),
            Change::set(&["task", "status", "completion_note"], "went fine"),
        ],
        vec![
            Change::set(&["task", "status", "kind"], "canceled"),
            Change::set(&["task", "status", "canceled_at"], "2026-03-15"),
            Change::set(&["task", "status", "cancel_reason"], "no longer needed"),
        ],
    ];

    for status in statuses {
        let mut changes = vec![
            Change::set(&["tags"], serde_yaml::Value::Sequence(vec!["work".into()])),
            Change::set(&["task", "importance"], "medium"),
            Change::set(&["task", "lead_time"], "2w"),
            Change::set(&["task", "estimate"], "1h 30m"),
            Change::set(&["created_at"], "2026-10-04 14:05:12+09:00"),
            Change::set(&["task", "due_by"], "2026-03-15"),
        ];
        changes.extend(status.clone());

        let note = apply("# A task\n", &changes).expect("the frontmatter should be written");
        let block = Note::parse(&note).block;
        let parsed: serde_yaml::Value =
            serde_yaml::from_str(&block).expect("the emitted YAML should parse");
        let as_json = serde_json::to_value(&parsed).expect("it should convert to JSON");

        if let Err(error) = validator.validate(&as_json) {
            panic!("{changes:?}\nemitted:\n{block}\nrejected by the schema: {error}");
        }
    }
}

#[test]
fn the_event_tools_emit_frontmatter_the_frontend_would_accept() {
    use crate::mcp::frontmatter::{apply, Change, Note};

    let schema: serde_json::Value =
        serde_json::from_str(METADATA_SCHEMA).expect("the schema should be JSON");
    let validator = jsonschema::validator_for(&schema).expect("the schema should compile");

    let changes = vec![
        Change::set(&["events", "Book club", "start"], "2026-03-12 19:00:00+09:00"),
        Change::set(&["events", "Book club", "end"], "+1.5h"),
        Change::set(&["events", "Book club", "color"], "indigo"),
        Change::set(&["events", "Book club", "location"], "the library"),
        Change::set(&["events", "Standup", "start"], "2026-01-05 09:30:00+09:00"),
        Change::set(&["events", "Standup", "repeat", "freq"], "weekly"),
        Change::set(&["events", "Standup", "repeat", "interval"], 1),
        Change::set(
            &["events", "Standup", "repeat", "byday"],
            // Three letters, not iCal's two, and an ordinal is allowed.
            serde_yaml::Value::Sequence(vec!["mon".into(), "wed".into(), "-1fri".into()]),
        ),
        // An IANA zone name, never an offset: a zone maps a date to an offset, and a series
        // crossing a daylight-saving boundary needs the name to do it.
        Change::set(&["events", "Standup", "repeat", "tz"], "Asia/Tokyo"),
        Change::set(
            &["events", "Standup", "exclusions"],
            serde_yaml::Value::Sequence(vec!["2026-01-07 09:30:00+09:00".into()]),
        ),
        Change::set(&["events", "Standup", "category"], "meeting/1on1"),
        // An event that lists its occurrences rather than having a start of its own, as
        // `add_instances` writes one.
        Change::insert(
            &["events", "Planning", "instances"],
            0,
            serde_yaml::from_str::<serde_yaml::Value>(
                "{ start: '2026-11-05 10:00:00+09:00', end: '+1h', location: Room 4, alarms: [-10m] }",
            )
            .expect("an occurrence"),
        ),
        Change::insert(
            &["events", "Planning", "instances"],
            1,
            serde_yaml::from_str::<serde_yaml::Value>("{ start: '2026-12-03', name: Year-end }")
                .expect("an occurrence"),
        ),
    ];

    let note = apply("# Some events\n", &changes).expect("the frontmatter should be written");
    let block = Note::parse(&note).block;
    let parsed: serde_yaml::Value =
        serde_yaml::from_str(&block).expect("the emitted YAML should parse");
    let as_json = serde_json::to_value(&parsed).expect("it should convert to JSON");

    if let Err(error) = validator.validate(&as_json) {
        panic!("emitted:\n{block}\nrejected by the schema: {error}");
    }
}

// ---------------------------------------------------------------------------
// `.mory/calendars.yaml`, as the backend reads it
// ---------------------------------------------------------------------------

#[test]
fn the_calendar_configuration_lists_its_categories_in_the_file_order() {
    let config = crate::v2::parse_calendar_config("\
calendars: []
categories:
    trip:
        color: '#2e7d32'
    meeting:
        name: '[MTG] {{name}}'
    meeting/1on1:
")
    .expect("a valid configuration");

    let ids = config
        .categories()
        .expect("a categories block")
        .keys()
        .filter_map(|id| id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(ids, ["trip", "meeting", "meeting/1on1"]);
}

/// Only the web app draws with categories, so a block it cannot use must not cost the imported
/// events, which are read from the same file.
#[test]
fn a_malformed_category_block_leaves_the_subscriptions_readable() {
    let config = crate::v2::parse_calendar_config("\
calendars:
    - id: work
      url: https://example.invalid/work.ics
categories:
    - meeting
")
    .expect("the subscriptions still parse");

    assert!(config.categories().is_none());
}

/// A description is for the MCP tools to hand on, so one that is not text describes nothing rather
/// than costing every calendar's events, which are read from the same file. One described by
/// nothing says nothing, rather than `"description": null`.
#[test]
fn a_calendar_is_described_in_text_or_not_at_all() {
    let config = crate::v2::parse_calendar_config("\
calendars:
    - id: team
      url: https://example.invalid/team.ics
      description: |
          The club's practice, and the matches I play.
    - id: odd
      url: https://example.invalid/odd.ics
      description: 5
    - id: blank
      url: https://example.invalid/blank.ics
      description: '  '
    - id: none
      url: https://example.invalid/none.ics
")
    .expect("the subscriptions still parse");

    let reports = config.reports();
    let descriptions: Vec<_> = reports.iter().map(|report| report.description.as_deref()).collect();
    assert_eq!(descriptions, [Some("The club's practice, and the matches I play.\n"), None, None, None]);
    let report = serde_json::to_value(&reports[3]).expect("a report is JSON");
    assert!(report.get("description").is_none(), "{report}");
}

/// A subscription written by hand that moried cannot read is left out and said, and costs nothing
/// else: the other calendars, and the alarms and categories set beside them, are read as ever. A key
/// that is not text, in a subscription or beside the blocks, names nothing and costs nothing.
#[test]
fn an_unreadable_subscription_costs_only_itself() {
    let config = crate::v2::parse_calendar_config("\
calendars:
    - id: work
      url: https://example.invalid/work.ics
      2024: a key that is not text, which names nothing
    - id: paused
      url: https://example.invalid/paused.ics
      enabled: off
    - [listed, Listed, https://example.invalid/listed.ics]
    - id: home
      url: https://example.invalid/home.ics
alarms:
    deadline: [-1d 18:00]
categories:
    meeting:
        alarms: [-10m]
true: nor does a key here
")
    .expect("one subscription does not fail the file");

    let (_, problems) = config.subscriptions();
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems[0].starts_with("calendars[1]: paused: ") && problems[0].contains("boolean"), "{problems:?}");
    assert!(problems[1].starts_with("calendars[2]: "), "{problems:?}");
    assert_eq!(config.category_ids(), ["meeting"]);
    assert_ne!(config.alarm_defaults(), crate::alarms::Defaults::default());
    let ids: Vec<_> = config.reports().into_iter().map(|report| report.id).collect();
    assert_eq!(ids, ["work", "home"]);

    // Subscriptions that are not a list are none, said once, and the rest still stands.
    let config = crate::v2::parse_calendar_config("calendars: { work: {} }\nalarms: { timed: [-5m] }\n")
        .expect("the alarms still read");
    let (subscriptions, problems) = config.subscriptions();
    assert!(subscriptions.is_empty());
    assert_eq!(problems, ["calendars: is not a list of subscriptions"]);
    assert_ne!(config.alarm_defaults(), crate::alarms::Defaults::default());

    // Only a file that is not a mapping has nothing to read.
    assert!(crate::v2::parse_calendar_config("- id: work\n").is_err());
    assert!(crate::v2::parse_calendar_config("~\n").is_ok());
}

#[test]
fn a_calendar_configuration_without_categories_has_none() {
    let config = crate::v2::parse_calendar_config("calendars: []\n").expect("valid");
    assert!(config.categories().is_none());
    assert!(crate::v2::parse_calendar_config("").expect("empty").categories().is_none());
}

#[test]
fn category_ids_come_in_the_file_order_and_none_from_a_malformed_block() {
    let config = crate::v2::parse_calendar_config("\
categories:
    trip:
    meeting:
    meeting/1on1: {}
")
    .expect("a valid configuration");
    assert_eq!(config.category_ids(), ["trip", "meeting", "meeting/1on1"]);

    let config = crate::v2::parse_calendar_config("categories: [meeting]\n").expect("valid");
    assert!(config.category_ids().is_empty());
}

/// What the web app takes for a category (`readCategories`) is what the tools must take for one,
/// or a model is told a category exists that the calendar then reports as unknown, and refused
/// one the calendar would have drawn.
#[test]
fn a_category_is_configured_as_the_web_app_reads_it() {
    let config = crate::v2::parse_calendar_config("\
categories:
    mapping: {}
    nothing:
    text: 5
    list: [meeting]
    1: {}
    true:
    ? [a, b]
    : {}
    alarmed:
        alarms: [-10m]
")
    .expect("a valid configuration");
    // Scalar keys are named as the frontend names them, JSON having only strings.
    assert_eq!(config.category_ids(), ["mapping", "nothing", "1", "true", "alarmed"]);
}

#[test]
fn plan_reads_supply_the_version_accepted_by_checked_writes() {
    use crate::models::{commit_save, commit_save_checked};
    let fixture = write_fixture();
    let path = ".mory/plans/2026-10.yaml";
    assert!(crate::entry_blob(&fixture.repo, path).is_none());
    assert!(commit_save_checked(&fixture.repo, path, b"{}\n", "Create plan", "absent").unwrap().is_some());
    let (version, content) = crate::entry_blob(&fixture.repo, path).unwrap();
    assert_eq!(content, b"{}\n");
    assert_ne!(version, head_of(&fixture), "a file version is not the repository commit");
    let etag = format!("\"{version}\"");

    commit_save(&fixture.repo, "note.md", b"unrelated change\n", "Update another note").unwrap();
    assert_eq!(crate::entry_blob(&fixture.repo, path).unwrap().0, version);
    let updated = b"2026-10-04: []\n";
    assert!(commit_save_checked(&fixture.repo, path, updated, "Update plan", &etag).unwrap().is_some());
    let (next_version, content) = crate::entry_blob(&fixture.repo, path).unwrap();
    assert_eq!(content, updated);
    assert_ne!(next_version, version);

    // A genuine stale write, including a stale absence check, must leave HEAD untouched.
    let before = head_of(&fixture);
    for stale in [&etag, "absent"] {
        assert!(commit_save_checked(&fixture.repo, path, b"{}\n", "Stale edit", stale).unwrap().is_none());
        assert_eq!(head_of(&fixture), before);
        assert_eq!(crate::entry_blob(&fixture.repo, path).unwrap().1, updated);
    }
    let next_etag = format!("\"{next_version}\"");
    assert!(commit_save_checked(&fixture.repo, path, b"2026-10-05: []\n", "Next edit", &next_etag).unwrap().is_some());
}

// ---------------------------------------------------------------------------
// Task assessment
// ---------------------------------------------------------------------------

fn assessment_request(body: serde_json::Value) -> crate::v2::AssessmentRequest {
    serde_json::from_value(body).expect("a request the web app sends")
}

#[test]
fn an_assessment_puts_the_instructions_before_the_task_and_keeps_them_out_of_it() {
    let request = assessment_request(serde_json::json!({
        "instructions": "  Judge the title only.\n",
        "ancestor_titles": ["Move house", "Pack"],
        "title": "Kitchen",
        "note": "",
    }));
    let messages = crate::v2::assessment_messages(&request, "2026-10-08").unwrap();
    let [developer, user] = &messages[..] else { panic!("two messages") };
    assert_eq!(developer.role, "developer");
    assert!(developer.content.contains("\"quality_score\""), "the answer's shape is the app's");
    assert_eq!(user.role, "user");
    assert!(user.content.starts_with("Judge the title only.\n\nToday's date: 2026-10-08\n\n"), "{}", user.content);
    assert!(user.content.contains("\"title\": \"Kitchen\""), "{}", user.content);
    assert!(!user.content.contains("\"instructions\""), "the task JSON is the task alone");
    assert!(user.content.ends_with("1. <task-title>Move house</task-title>\n2. <task-title>Pack</task-title>"), "{}", user.content);
}

#[test]
fn an_assessment_without_instructions_still_shows_the_task() {
    // What a web app from before the instructions were sent asks.
    let request = assessment_request(serde_json::json!({ "ancestor_titles": [], "title": "Kitchen" }));
    let messages = crate::v2::assessment_messages(&request, "2026-10-08").unwrap();
    assert!(messages[1].content.starts_with("Today's date: 2026-10-08\n\nTask Information (JSON):\n{"), "{}", messages[1].content);
    assert!(!messages[1].content.contains("hierarchy"), "no parents, no hierarchy");
}

#[test]
fn an_assessment_is_held_to_the_shape_moried_parses() {
    use std::collections::BTreeSet;
    let format = crate::v2::assessment_response_format();
    let schema = &format["json_schema"]["schema"];
    let answer = serde_json::to_value(crate::v2::AssessmentResponse {
        quality_score: 0.0,
        suggestions: vec![],
        feedback: String::new(),
        note_suggestions: vec![],
    }).unwrap();
    let fields: BTreeSet<&str> = answer.as_object().unwrap().keys().map(String::as_str).collect();
    let properties: BTreeSet<&str> = schema["properties"].as_object().unwrap().keys().map(String::as_str).collect();
    let required: BTreeSet<&str> = schema["required"].as_array().unwrap().iter().map(|key| key.as_str().unwrap()).collect();
    // Strict mode needs every property required, and an answer missing one would not parse.
    assert_eq!(properties, fields);
    assert_eq!(required, fields);
}

#[test]
fn an_edited_assessment_prompt_is_not_answered_from_the_cache() {
    let asked = |instructions: &str| crate::v2::assessment_cache_key(&assessment_request(serde_json::json!({
        "instructions": instructions,
        "title": "Kitchen",
    }))).unwrap();
    assert_eq!(asked("Judge the title only."), asked("Judge the title only."));
    assert_ne!(asked("Judge the title only."), asked("Judge the note only."));
}

/// The route the web app's Grep box used before `/v2/search` runs `git grep` itself, and kept the
/// C locale and the one message for a malformed pattern after grep mode left them.
#[tokio::test]
async fn the_older_grep_route_greps_as_grep_mode_does() {
    let fixture = RepoFixture::new();
    let commit = fixture.commit_at("refs/heads/main", &[], &[("memo.md", Some("日本語のメモ\n"))], 1_700_000_000, 0, "Root");
    let git_dir = fixture.repo.path().to_str().unwrap();

    for pattern in ["日.語", "日[本]語"] {
        let found = crate::grep_bare_repo(git_dir, pattern, &commit.to_string()).await;
        assert!(matches!(found.as_deref(), Ok([_])), "{pattern}");
    }
    for malformed in ["[abc", "\\(abc", "a**"] {
        let refused = crate::grep_bare_repo(git_dir, malformed, &commit.to_string()).await;
        assert!(matches!(refused, Err(crate::GrepBareError::Invalid)), "{malformed}");
    }
}

/// Moves main from its commit to one that holds `content` at `path`, as a push does: it holds the branch
/// locked for a moment, and what it holds is where the branch then goes.
fn pushed(fixture: &RepoFixture, path: &str, content: &str) -> std::thread::JoinHandle<Oid> {
    let head = head_of(fixture);
    let commit = fixture.commit_at(&format!("refs/heads/pushed-onto-{head}"), &[head], &[(path, Some(content))], 1_700_000_100, 0, "Push");
    let branch = fixture.repo.path().join("refs/heads/main");
    let lock = branch.with_extension("lock");
    std::fs::write(&lock, format!("{commit}\n")).unwrap();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        std::fs::rename(lock, branch).unwrap();
        commit
    })
}

#[test]
fn a_change_a_push_overtakes_is_made_of_what_was_pushed() {
    use crate::models::{changed, commit_save_checked};
    let fixture = write_fixture();
    let repo = std::sync::Mutex::new(Repository::open(fixture.repo.path()).unwrap());
    let version = |path: &str| repo.lock().unwrap().revparse_single(&format!("HEAD:{path}")).unwrap().id().to_string();
    let read = version("note.md");

    let push = pushed(&fixture, "dir/other.md", "pushed\n");
    let saved = changed(&repo, |repo| commit_save_checked(repo, "note.md", b"second\n", "Save", &read)).unwrap();
    let push = push.join().unwrap();
    assert_eq!(head_of(&fixture), saved.unwrap());
    assert_eq!(fixture.repo.head().unwrap().peel_to_commit().unwrap().parent_id(0).unwrap(), push);

    // Changed by the push, the file is no longer the one the save replaces.
    let read = version("note.md");
    let push = pushed(&fixture, "note.md", "pushed\n");
    let saved = changed(&repo, |repo| commit_save_checked(repo, "note.md", b"third\n", "Save", &read)).unwrap();
    assert_eq!(saved, None);
    assert_eq!(head_of(&fixture), push.join().unwrap());
}

/// As while a gc packs the branch, or after a git that was killed left its lock.
#[test]
fn a_save_waits_for_a_branch_git_holds_locked_for_a_moment() {
    let fixture = write_fixture();
    let lock = fixture.repo.path().join("refs/heads/main.lock");
    std::fs::write(&lock, "").unwrap();
    let released = std::thread::spawn({
        let lock = lock.clone();
        move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            std::fs::remove_file(lock).unwrap();
        }
    });
    let commit = crate::models::commit_save(&fixture.repo, "a.txt", b"text", "Save").unwrap();
    released.join().unwrap();
    assert_eq!(head_of(&fixture), commit);

    std::fs::write(&lock, "").unwrap();
    let why = crate::models::commit_save(&fixture.repo, "b.txt", b"text", "Save").unwrap_err();
    assert!(format!("{why:#}").contains("main.lock"), "{why:#}");
    assert_eq!(head_of(&fixture), commit);
}

#[test]
fn an_image_is_served_as_it_is_where_it_is_small() {
    let small = vec![0; crate::SMALL_IMAGE];
    let large = vec![0; crate::SMALL_IMAGE + 1];
    for (path, content, whole) in [
        ("icon.png", &small, true),
        ("a/icon.ICO", &small, true),
        // It holds the icon in several sizes, which would be converted to an animation of them.
        ("icon.ico", &large, true),
        ("icon.avif", &small, true),
        ("icon.bmp", &small, true),
        ("photo.jpg", &large, false),
        // A browser given its address would run a script in it.
        ("drawing.svg", &small, false),
        // Drawn by some browsers alone.
        ("scan.tiff", &small, false),
    ] {
        assert_eq!(crate::is_served_whole(content, std::path::Path::new(path)), whole, "{path}");
    }

    let answer = tokio::runtime::Runtime::new().unwrap().block_on(crate::serve_image_content(small, std::path::Path::new("icon.png")));
    assert_eq!(answer.headers()["content-type"], "image/png");
}

#[test]
fn an_image_that_cannot_be_converted_runs_no_script() {
    let drawing = br#"<svg xmlns="http://www.w3.org/2000/svg" width="9999999"><script>steal()</script></svg>"#;
    let answer = crate::unconverted_response(drawing.to_vec(), std::path::Path::new("icon.svg"));
    assert_eq!(answer.headers()["content-type"], "image/svg+xml");
    assert_eq!(answer.headers()["content-security-policy"], "sandbox");
}
