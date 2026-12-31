//! What a save comes to in the search index: the files it changed are read again, and what is held of
//! the others stays.

use sqlx::sqlite::SqlitePoolOptions;
use tempfile::TempDir;

use super::*;
use crate::tests::{sync_to, FileChange, RepoFixture};

/// A repository with the listing and the index moried keeps of it.
struct Indexed {
    fixture: RepoFixture,
    head: Option<Oid>,
    pool: SqlitePool,
    manager: SearchManager,
    _directory: TempDir,
}

/// What the cache holds of a passage.
type Held = (String, String, String, Option<String>, String, String);

impl Indexed {
    async fn new() -> Self {
        let fixture = RepoFixture::new();
        fixture.set_head("refs/heads/main");
        Self::of(fixture).await
    }

    /// An index begun now, of whatever `fixture` holds.
    async fn of(fixture: RepoFixture) -> Self {
        let pool = SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::init_cache_database(&mut pool.acquire().await.unwrap()).await.unwrap();
        let directory = tempfile::tempdir().unwrap();
        let repo = Repository::open(fixture.repo.path()).unwrap();
        let manager = tests::image_manager(directory.path(), repo, &pool);
        Indexed { fixture, head: None, pool, manager, _directory: directory }
    }

    async fn commit(&mut self, changes: &[FileChange<'_>]) {
        let parents: Vec<Oid> = self.head.into_iter().collect();
        self.head = Some(self.fixture.commit_at("refs/heads/main", &parents, changes, 1_000_000, 0, "Change"));
        self.index().await;
    }

    async fn index(&self) {
        let head = self.fixture.repo.head().unwrap().target().unwrap();
        sync_to(&mut *self.pool.acquire().await.unwrap(), &self.fixture, head).await.unwrap();
        self.manager.reconcile_current().await.unwrap();
    }

    async fn passages(&self) -> Vec<Held> {
        sqlx::query_as("SELECT path, blob_id, passage_id, title, snippet, semantic_text FROM search_passage ORDER BY path, passage_id;")
            .fetch_all(&self.pool)
            .await
            .unwrap()
    }

    /// The paths of what a search by words finds, in order.
    fn found(&self, query: &str) -> Vec<String> {
        let head = self.fixture.repo.head().unwrap().target().unwrap();
        let mut paths: Vec<_> = self.manager.search_text(head, &parse(query).unwrap(), 100).unwrap().into_iter().map(|hit| hit.path).collect();
        paths.sort();
        paths
    }
}

#[tokio::test]
async fn an_index_brought_up_to_date_is_one_begun_anew() {
    let mut indexed = Indexed::new().await;
    indexed.commit(&[
        ("kept.md", Some("# Kept\n\nThe heron waits.\n")),
        ("edited.md", Some("# Edited\n\nA heron stands.\n\n## Later\n\nMore of it.\n")),
        ("moved.md", Some("# Moved\n\nThree herons fly.\n")),
        ("deleted.md", Some("# Deleted\n\nThe last heron.\n")),
    ]).await;
    assert_eq!(indexed.found("heron"), ["deleted.md", "edited.md", "kept.md", "moved.md"]);

    indexed.commit(&[
        ("edited.md", Some("# Edited\n\nA stork stands.\n")),
        ("moved.md", None),
        ("there/moved.md", Some("# Moved\n\nThree herons fly.\n")),
        ("deleted.md", None),
        ("added.md", Some("# Added\n\nAnother heron.\n")),
    ]).await;
    assert_eq!(indexed.found("heron"), ["added.md", "kept.md", "there/moved.md"]);
    assert_eq!(indexed.found("stork"), ["edited.md"]);

    let passages = indexed.passages().await;
    let anew = Indexed::of(indexed.fixture).await;
    anew.index().await;
    assert_eq!(passages, anew.passages().await);
}

#[tokio::test]
async fn a_save_leaves_what_is_held_of_the_other_files() {
    let mut indexed = Indexed::new().await;
    indexed.commit(&[("kept.md", Some("# Kept\n\nThe heron waits.\n")), ("edited.md", Some("# Edited\n\nBefore.\n"))]).await;
    sqlx::query("UPDATE search_passage SET snippet = 'as held' WHERE path = 'kept.md';").execute(&indexed.pool).await.unwrap();

    indexed.commit(&[("edited.md", Some("# Edited\n\nAfter.\n"))]).await;
    let snippets: Vec<_> = indexed.passages().await.into_iter().map(|(path, _, _, _, snippet, _)| (path, snippet)).collect();
    assert_eq!(snippets, [("edited.md".to_owned(), "Edited\n\nAfter.".to_owned()), ("kept.md".to_owned(), "as held".to_owned())]);
}
