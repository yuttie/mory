//! What a save comes to in the search index: the files it changed are read again, and what is held of
//! the others stays.

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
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
        Self::cached_in(SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap(), fixture).await
    }

    async fn cached_in(pool: SqlitePool, fixture: RepoFixture) -> Self {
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
        let mut paths: Vec<_> = self.hits(query, Among::All).into_iter().map(|hit| hit.path).collect();
        paths.sort();
        paths
    }

    fn hits(&self, query: &str, among: Among) -> Vec<LexicalHit> {
        let head = self.fixture.repo.head().unwrap().target().unwrap();
        self.manager.search_text(head, &parse(query).unwrap(), among, 100).unwrap()
    }

    /// The rows a search by words finds as its reader is given them: each by its name and its number.
    async fn rows(&self, query: &str) -> Vec<(String, usize)> {
        let hits = self.hits(query, Among::Rows).into_iter().map(|hit| hit_of(hit)).collect();
        let snapshot = SearchSnapshot::read(&self.pool).await.unwrap();
        let mut rows: Vec<_> = with_their_tables(&self.manager, &snapshot, diversify(hits, 100))
            .unwrap()
            .into_iter()
            .map(|hit| (hit.title.unwrap(), hit.row.unwrap().row))
            .collect();
        rows.sort();
        rows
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

fn hit_of(hit: LexicalHit) -> SearchHit {
    SearchHit {
        path: hit.path,
        blob_id: hit.blob_id,
        passage_id: hit.passage_id,
        mime_type: hit.mime_type,
        title: hit.title,
        start_line: hit.start_line,
        end_line: hit.end_line,
        snippet: hit.snippet,
        content_kind: hit.content_kind,
        row: hit.row.map(RowHit::from),
        sources: vec![SearchMode::Text],
        score: Some(hit.score),
    }
}

/// The note of a table of books, searched in `columns`.
fn books(columns: &str) -> String {
    format!("---\ntable:\n    key: isbn\n    search: {columns}\n    fields:\n        isbn: text\n        title: text\n        subjects: choices\n        about: text\n        page: url\n        read: date\n---\n# Books\n")
}

const BOOKS: &str = "isbn,title,subjects,about,page,read\n\
    1,Wading Birds,birds;water,How a heron fishes,https://example.com/wading,2026-01-01\n\
    2,Tide Tables,water,,,2026-01-02\n\
    3,,birds,Feathers and flight,https://example.com/flight,2026-01-03\n\
    4,,,,,2026-01-04\n";

#[tokio::test]
async fn a_row_is_found_by_the_columns_its_table_is_searched_in() {
    let mut indexed = Indexed::new().await;
    let note = books("[title, subjects, about]");
    indexed.commit(&[
        ("books.md", Some(&note)),
        ("books.csv", Some(BOOKS)),
        ("loans.md", Some("---\ntable:\n    fields: { name: text }\n---\n# Loans\n")),
        ("loans.csv", Some("name\nheron\n")),
        ("bare.csv", Some("name\nheron\n")),
        ("heron.md", Some("# Heron\n\nIt stands in the water.\n")),
    ]).await;

    // Of a table that names no columns, and of a file no note declares, nothing is found.
    assert_eq!(indexed.found("heron"), ["books.csv", "heron.md"]);
    let [hit] = &indexed.hits("fishes", Among::All)[..] else {
        panic!("one row says so");
    };
    assert_eq!((hit.title.as_deref(), hit.snippet.as_str(), hit.content_kind.as_str()), (Some("Wading Birds"), "birds, water\nHow a heron fishes", "row"));
    assert_eq!(hit.row, Some(Place {
        table: "books.md".to_owned(),
        file: 1,
        place: 0,
        key: Some("1".to_owned()),
        url: Some("https://example.com/wading".to_owned()),
    }));
    // A row without a title goes by the next it holds, and one that holds nothing by none.
    assert_eq!(indexed.rows("birds").await, [("Wading Birds".to_owned(), 0), ("birds".to_owned(), 2)]);
    // The date it was read is in no column named.
    assert_eq!(indexed.rows("2026").await, []);

    assert_eq!(indexed.hits("water", Among::Notes).len(), 1);
    assert_eq!(indexed.hits("water", Among::Rows).len(), 2);
    assert_eq!(indexed.hits("water", Among::All).len(), 3);
}

#[tokio::test]
async fn rows_are_found_as_their_note_says_now() {
    let mut indexed = Indexed::new().await;
    let note = books("[title, about]");
    indexed.commit(&[("books.md", Some(&note)), ("books.csv", Some(BOOKS)), ("books.2.csv", Some("isbn,title\n5,Night Herons\n"))]).await;
    assert_eq!(indexed.rows("herons").await, [("Night Herons".to_owned(), 4), ("Wading Birds".to_owned(), 0)]);
    assert_eq!(indexed.rows("water").await, []);

    // Its CSV files stay as they are throughout.
    let note = books("[title, subjects]");
    indexed.commit(&[("books.md", Some(&note))]).await;
    assert_eq!(indexed.rows("heron").await, [("Night Herons".to_owned(), 4)]);
    assert_eq!(indexed.rows("water").await, [("Tide Tables".to_owned(), 1), ("Wading Birds".to_owned(), 0)]);

    indexed.commit(&[("books.2.md", Some("---\ntable:\n    fields: { isbn: text, title: text }\n---\n# Another\n"))]).await;
    assert_eq!(indexed.rows("heron").await, []);
    indexed.commit(&[("books.2.md", None)]).await;
    assert_eq!(indexed.rows("heron").await, [("Night Herons".to_owned(), 4)]);

    assert_eq!(indexed.found("water"), ["books.csv"; 2]);
    indexed.commit(&[("books.md", None)]).await;
    assert_eq!(indexed.found("water"), Vec::<String>::new());

    let passages = indexed.passages().await;
    let anew = Indexed::of(indexed.fixture).await;
    anew.index().await;
    assert_eq!(passages, anew.passages().await);
}

#[tokio::test]
async fn a_row_added_leaves_the_others_as_they_were_embedded() {
    let mut indexed = Indexed::new().await;
    let note = books("[title, subjects, about]");
    indexed.commit(&[("books.md", Some(&note)), ("books.csv", Some(BOOKS))]).await;
    let ids = |passages: Vec<Held>| passages.into_iter().filter(|passage| passage.0 == "books.csv").map(|passage| passage.2).collect::<HashSet<_>>();
    let before = ids(indexed.passages().await);
    assert_eq!(before.len(), 3);

    // The first is gone, so each of the others has another place, and one is there more.
    let after = BOOKS.replacen("1,Wading Birds,birds;water,How a heron fishes,https://example.com/wading,2026-01-01\n", "", 1) + "5,Night Herons,birds,,,\n";
    indexed.commit(&[("books.csv", Some(&after))]).await;
    assert_eq!(indexed.rows("birds").await, [("Night Herons".to_owned(), 3), ("birds".to_owned(), 1)]);
    let now = ids(indexed.passages().await);
    assert_eq!((now.len(), now.difference(&before).count()), (3, 1));
}

#[tokio::test]
async fn rows_that_read_alike_are_one_unless_a_key_tells_them_apart() {
    let mut indexed = Indexed::new().await;
    let visits = "---\ntable:\n    search: place\n    fields: { day: date, place: text }\n---\n# Visits\n";
    let stops = "---\ntable:\n    key: code\n    search: place\n    fields: { code: text, place: text }\n---\n# Stops\n";
    indexed.commit(&[
        ("visits.md", Some(visits)),
        ("visits.csv", Some("day,place\n2026-01-01,Harbour\n2026-01-02,Harbour\n2026-01-03,Market\n")),
        ("visits.3.csv", Some("day,place\n2026-01-04,Mill\n2026-01-05,Harbour\n2026-01-06,Mill\n")),
    ]).await;
    assert_eq!(indexed.rows("harbour").await, [("Harbour".to_owned(), 4)]);
    assert_eq!(indexed.rows("market").await, [("Market".to_owned(), 2)]);
    assert_eq!(indexed.rows("mill").await, [("Mill".to_owned(), 5)]);

    indexed.commit(&[("stops.md", Some(stops)), ("stops.csv", Some("code,place\na,Harbour\nb,Harbour\n"))]).await;
    assert_eq!(indexed.rows("harbour").await, [("Harbour".to_owned(), 0), ("Harbour".to_owned(), 1), ("Harbour".to_owned(), 4)]);
}

#[test]
fn neither_the_rows_nor_the_notes_are_left_out_for_the_other() {
    let hits = |rows: usize, notes: usize| -> Vec<SearchHit> {
        // The rows fit better, all of them.
        (0..rows + notes)
            .map(|at| hit_of(LexicalHit {
                path: format!("{at}"),
                blob_id: "blob".to_owned(),
                passage_id: format!("{at}"),
                mime_type: String::new(),
                title: None,
                start_line: None,
                end_line: None,
                snippet: String::new(),
                content_kind: String::new(),
                row: (at < rows).then(|| Place { table: "a.md".to_owned(), file: 1, place: at, key: None, url: None }),
                score: (rows + notes - at) as f32,
            }))
            .collect()
    };
    for ((rows, notes, limit), held) in [((100, 100, 10), (5, 5)), ((100, 2, 10), (8, 2)), ((2, 100, 10), (2, 8)), ((3, 3, 10), (3, 3)), ((100, 0, 10), (10, 0)), ((9, 9, 1), (1, 0))] {
        let shown = diversify(hits(rows, notes), limit);
        let count = shown.iter().filter(|hit| hit.row.is_some()).count();
        assert_eq!((count, shown.len() - count), held, "{rows} rows, {notes} notes and room for {limit}");
        assert!(shown.is_sorted_by(|left, right| left.score >= right.score));
    }
}

#[tokio::test]
async fn a_search_by_meaning_gives_the_closest_rows_and_the_closest_notes() {
    let mut indexed = Indexed::new().await;
    let rows: String = (0..40).map(|at| format!("{at},Book {at}\n")).collect();
    let notes: Vec<(String, String)> = (0..40).map(|at| (format!("n{at}.md"), format!("# Note {at}\n\nText {at}.\n"))).collect();
    let mut changes: Vec<FileChange> = notes.iter().map(|(path, text)| (path.as_str(), Some(text.as_str()))).collect();
    let (note, rows) = (books("title"), format!("isbn,title\n{rows}"));
    changes.extend([("books.md", Some(note.as_str())), ("books.csv", Some(rows.as_str()))]);
    indexed.commit(&changes).await;
    // Each turned away from what is asked for by its number, and the notes further than any row.
    let asked = indexed.manager.embed_interactive("a book").await.map_err(|_| "no vector").unwrap();
    let held: Vec<(String, String, String, Option<String>)> =
        sqlx::query_as("SELECT passage_id, text_hash, title, row_place FROM search_passage;").fetch_all(&indexed.pool).await.unwrap();
    for (passage, text_hash, title, row) in held {
        let Some(number) = title.split(' ').nth(1).and_then(|number| number.parse::<f32>().ok()) else {
            continue;
        };
        let (sin, cos) = (number / 100.0 + if row.is_some() { 0.0 } else { 1.0 }).sin_cos();
        let vector = [asked[0] * cos - asked[1] * sin, asked[0] * sin + asked[1] * cos];
        sqlx::query("INSERT INTO search_embedding VALUES (?, ?, 'model', 2, ?, ?, 1.0, 'ready', 0, NULL, 0);")
            .bind(passage)
            .bind(text_hash)
            .bind(EMBEDDING_TEMPLATE)
            .bind(encode_vector(&vector))
            .execute(&indexed.pool)
            .await
            .unwrap();
    }

    let head = indexed.head.unwrap();
    let titles = async |query: &str| -> Vec<String> {
        let hits = indexed.manager.search_semantic(head, &parse(query).unwrap(), 3).await.map_err(|_| "no hits").unwrap();
        hits.into_iter().map(|hit| hit.title.unwrap()).collect()
    };
    assert_eq!(titles("a book").await, ["Book 0", "Book 1", "Book 2", "Note 0", "Note 1", "Note 2"]);
    assert_eq!(titles("a book -title:0 -title:1").await, ["Book 2", "Book 3", "Book 4", "Note 2", "Note 3", "Note 4"]);
    assert_eq!(titles("a book +path:md").await, ["Note 0", "Note 1", "Note 2"]);
}

#[tokio::test]
async fn a_search_by_meaning_outlasts_a_save_made_while_the_provider_is_asked() {
    let directory = tempfile::tempdir().unwrap();
    // Read while it is written, as moried's cache is and one in memory cannot be.
    let file = SqliteConnectOptions::new().filename(directory.path().join("cache.sqlite")).create_if_missing(true).journal_mode(SqliteJournalMode::Wal);
    let pool = SqlitePoolOptions::new().max_connections(4).connect_with(file).await.unwrap();
    let mut indexed = Indexed::cached_in(pool, RepoFixture::new()).await;
    indexed.fixture.set_head("refs/heads/main");
    indexed.commit(&[("a.md", Some("# Heron\n"))]).await;
    let head = indexed.head.unwrap();
    while indexed.manager.ingest_embedding_batch().await.unwrap() == Wake::Now {}

    let asked = indexed.manager.provider_gate.lock().await;
    let query = parse("heron").unwrap();
    let search = indexed.manager.search_semantic(head, &query, 10);
    let save = async {
        while indexed.manager.interactive_waiters.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
        indexed.fixture.commit_at("refs/heads/main", &[head], &[("b.md", Some("# Egret\n"))], 1_000_001, 0, "Change");
        indexed.index().await;
        drop(asked);
    };
    let (found, ()) = tokio::join!(search, save);
    let titles: Vec<_> = found.map_err(|_| "refused").unwrap().into_iter().map(|hit| hit.title.unwrap()).collect();
    assert_eq!(titles, ["Heron"]);
}

#[tokio::test]
async fn only_a_change_of_what_a_note_declares_has_its_rows_read_again() {
    let mut indexed = Indexed::new().await;
    let note = books("[title, about]");
    let files = [("books.csv", Some(BOOKS)), ("books.2.csv", Some("isbn,title\n5,Night Herons\n")), ("other.csv", Some("a\n1\n")), ("other.md", Some("# Other\n"))];
    indexed.commit(&[&[("books.md", Some(note.as_str()))], &files[..]].concat()).await;
    let mut base = indexed.head.unwrap();
    let mut read_again = async |changes: &[FileChange<'_>]| -> Vec<String> {
        indexed.commit(changes).await;
        let snapshot = SearchSnapshot::read(&indexed.pool).await.unwrap();
        let changed = changed_paths(&indexed.manager.repo, &base.to_string(), snapshot.commit).unwrap();
        let mut paths: Vec<_> = with_their_rows(&indexed.manager.repo, &base.to_string(), changed, &snapshot).unwrap().into_iter().collect();
        paths.sort();
        base = snapshot.commit;
        paths
    };
    assert_eq!(read_again(&[("books.md", Some(&format!("{note}\nMore of them.\n")))]).await, ["books.md"]);
    assert_eq!(read_again(&[("other.md", Some("---\ntags: [a]\n---\n# Other\n"))]).await, ["other.md"]);
    let other = books("title");
    assert_eq!(read_again(&[("books.md", Some(&other))]).await, ["books.2.csv", "books.csv", "books.md"]);
    // No fence ends the frontmatter now, and then one does again.
    assert_eq!(read_again(&[("books.md", Some(&other.replace("\n---\n#", "\n--- x\n#")))]).await, ["books.2.csv", "books.csv", "books.md"]);
    assert_eq!(read_again(&[("books.md", Some(&other))]).await, ["books.2.csv", "books.csv", "books.md"]);
    assert_eq!(read_again(&[("books.2.md", Some(&other))]).await, ["books.2.csv", "books.2.md"]);
    assert_eq!(read_again(&[("books.md", None)]).await, ["books.2.csv", "books.csv", "books.md"]);
}

#[tokio::test]
async fn the_start_of_a_long_row_is_given() {
    let mut indexed = Indexed::new().await;
    let note = books("[title, about]");
    let rows = format!("isbn,title,about\n1,{},{} heron\n", "鷺".repeat(5000), "鷹".repeat(5000));
    indexed.commit(&[("books.md", Some(&note)), ("books.csv", Some(&rows))]).await;
    let hits: Vec<_> = indexed.hits("heron", Among::Rows).into_iter().map(hit_of).collect();
    let snapshot = SearchSnapshot::read(&indexed.pool).await.unwrap();
    let hits = with_their_tables(&indexed.manager, &snapshot, hits).unwrap();
    let [hit] = &hits[..] else {
        panic!("the word is past what is given, and found all the same");
    };
    assert_eq!((hit.title.clone(), hit.snippet.clone()), (Some("鷺".repeat(300) + "…"), "鷹".repeat(2000) + "…"));
}

#[test]
fn rows_leave_the_notes_as_they_would_stand_without_any() {
    let hit = |name: &str, is_row: bool| hit_of(LexicalHit {
        path: if is_row { "rows.csv".to_owned() } else { format!("{name}.md") },
        blob_id: "blob".to_owned(),
        passage_id: name.to_owned(),
        mime_type: String::new(),
        title: None,
        start_line: None,
        end_line: None,
        snippet: String::new(),
        content_kind: String::new(),
        row: is_row.then(|| Place { table: "rows.md".to_owned(), file: 1, place: 0, key: None, url: None }),
        score: 1.0,
    });
    // Notes of the words alone, of the meaning alone, and one of both, behind as many rows as are asked for.
    let search = |rows: usize| {
        let of = |kind: &str| -> Vec<SearchHit> {
            let rows = (0..rows).map(|at| hit(&format!("row {at}"), true));
            rows.chain((0..30).map(|at| hit(&if at == 7 { "both".to_owned() } else { format!("{kind} {at}") }, false))).collect()
        };
        diversify(fuse_rrf(of("words"), of("meaning")), 20)
    };
    let names = |hits: &[SearchHit], is_row: bool| -> Vec<String> {
        hits.iter().filter(|hit| hit.row.is_some() == is_row).map(|hit| hit.passage_id.clone()).collect()
    };
    let (without, with) = (search(0), search(100));
    assert_eq!(names(&without, false)[..3], ["both", "meaning 0", "words 0"]);
    assert_eq!(names(&with, false), names(&without, false)[..10]);
    assert_eq!(names(&with, true), (0..10).map(|at| format!("row {at}")).collect::<Vec<_>>());
    // By words alone the two are taken in turns.
    let turns = diversify(fuse_rrf([hit("a", false), hit("b", false), hit("c", true), hit("d", true)].to_vec(), Vec::new()), 10);
    assert_eq!(turns.iter().map(|hit| hit.passage_id.as_str()).collect::<Vec<_>>(), ["a", "c", "b", "d"]);
    assert_eq!(names(&search(100), true), names(&search(100), true));
}
