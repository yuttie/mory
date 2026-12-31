use super::*;
use crate::models::{commit_note_move, commit_rename_in_place};
use crate::note_moves::Destination;
use crate::tests::RepoFixture;

const ITEMS_NOTE: &str = "---\ntable:\n    key: name\n    fields:\n        name: text\n        price: number\n        memo: note\n---\n# Items\n";
const ITEMS: &str = "name,price,memo\npen,120,\n\"paper, white\",480,\nglue,90,\n";
const PURCHASES_NOTE: &str = "---\ntable:\n    fields:\n        day: {type: date, required: true, default: =today}\n        shop: [market, online]\n        item: {type: relation, to: item.csv, required: true}\n        amount: {type: number, default: 1}\n---\n# Purchases\n";
const PURCHASES: &str = "day,shop,item,amount\n2026-12-20,online,pen,2\n2026-12-20,online,pen,2\n2026-12-21,,\"paper, white\",1.5\n";

fn fixture() -> RepoFixture {
    let fixture = RepoFixture::new();
    {
        let mut config = fixture.repo.config().unwrap();
        config.set_str("user.name", "Fixture").unwrap();
        config.set_str("user.email", "fixture@example.invalid").unwrap();
    }
    fixture.commit_at(
        "refs/heads/main",
        &[],
        &[
            ("log/item.md", Some(ITEMS_NOTE)),
            ("log/item.csv", Some(ITEMS)),
            ("log/purchases.md", Some(PURCHASES_NOTE)),
            ("log/purchases.csv", Some(PURCHASES)),
            ("plain.csv", Some("a,b\n1,x\n")),
            ("new.md", Some("---\ntable:\n    fields:\n        day: date\n        text: text\n---\n# New\n")),
            ("note.md", Some("# Note\n")),
        ],
        1_700_000_000,
        0,
        "Root",
    );
    fixture.set_head("refs/heads/main");
    fixture
}

fn values(cells: &[(&str, &str)]) -> Values {
    cells.iter().map(|(name, value)| ((*name).to_owned(), Cell((*value).to_owned()))).collect()
}

fn add(cells: &[(&str, &str)]) -> Change {
    Change::Add { values: values(cells) }
}

fn update(row: usize, cells: &[(&str, &str)]) -> Change {
    Change::Update { row, values: values(cells) }
}

fn text(fixture: &RepoFixture, path: &str) -> String {
    let head = fixture.repo.head().unwrap().peel_to_commit().unwrap().id();
    fixture.blob_at(head, path).unwrap_or_else(|| panic!("{path} is there"))
}

fn version(fixture: &RepoFixture, path: &str) -> String {
    read(&fixture.repo, path).unwrap().unwrap().version
}

fn make(fixture: &RepoFixture, path: &str, changes: &[Change]) -> Changed {
    commit(&fixture.repo, path, &version(fixture, path), changes, None).unwrap().unwrap()
}

fn refused(fixture: &RepoFixture, path: &str, version: &str, changes: &[Change]) -> String {
    let error = commit(&fixture.repo, path, version, changes, None).expect_err("refused");
    error.downcast_ref::<Refused>().unwrap_or_else(|| panic!("{error:?}")).0.clone()
}

fn messages(view: &View) -> Vec<String> {
    view.problems.iter().map(|problem| problem.message.clone()).collect()
}

#[test]
fn a_table_is_read_by_either_of_its_files() {
    let fixture = fixture();
    for path in ["log/purchases.md", "log/purchases.csv"] {
        let view = read(&fixture.repo, path).unwrap().unwrap();
        assert_eq!((view.note.as_deref(), view.csv.as_str(), view.title.as_deref()), (Some("log/purchases.md"), "log/purchases.csv", Some("Purchases")));
        assert_eq!(view.columns[2].to.as_deref(), Some("log/item.csv"));
        assert_eq!(view.rows[2], ["2026-12-21", "", "paper, white", "1.5"]);
        assert_eq!(messages(&view), Vec::<String>::new());
    }
    assert!(read(&fixture.repo, "note.md").unwrap().is_none());
    assert!(read(&fixture.repo, "none.csv").unwrap().is_none());
    let new = read(&fixture.repo, "new.md").unwrap().unwrap();
    assert_eq!((new.version.as_str(), new.rows.len()), ("absent", 0));
}

#[test]
fn a_value_its_column_does_not_take_is_reported_where_it_is() {
    let fixture = fixture();
    crate::models::commit_save(
        &fixture.repo,
        "log/purchases.csv",
        b"item,day,shop,extra\npen,2026-02-30,kiosk,\ntape,,online,x,more\n",
        "By hand",
    ).unwrap();
    let view = read(&fixture.repo, "log/purchases.csv").unwrap().unwrap();
    assert_eq!(view.columns.iter().map(|column| column.name.as_str()).collect::<Vec<_>>(), ["day", "shop", "item", "amount", "extra"]);
    assert_eq!(view.rows[0], ["2026-02-30", "kiosk", "pen", "", ""]);
    assert_eq!(messages(&view), [
        "The row has 5 cells for 4 columns.",
        "\"2026-02-30\" is not a date as YYYY-MM-DD.",
        "day is empty.",
        "\"kiosk\" is not one of market, online.",
        "\"tape\" is no row of log/item.csv.",
        "The schema has no field extra, so it is read as text.",
    ]);
    let faulty = problems(&fixture.repo, &["log/purchases.md".to_owned(), "log/item.md".to_owned()]).unwrap();
    assert_eq!(faulty.len(), 1);
    assert_eq!(faulty[0].2, 6);
}

#[test]
fn a_row_added_leaves_every_other_byte() {
    let fixture = fixture();
    let changed = make(&fixture, "log/purchases.md", &[
        add(&[("day", "2026-12-22"), ("item", "paper, white"), ("shop", "")]),
        add(&[("day", "2026-12-22"), ("item", "glue"), ("amount", "0.5")]),
    ]);
    assert_eq!(text(&fixture, "log/purchases.csv"), format!("{PURCHASES}2026-12-22,,\"paper, white\",1\n2026-12-22,,glue,0.5\n"));
    assert_eq!(changed.version, version(&fixture, "log/purchases.csv"));
    let commit = fixture.repo.find_commit(changed.commit.unwrap()).unwrap();
    assert_eq!(commit.message().unwrap(), "Add 2 rows to log/purchases.csv");
}

#[test]
fn a_default_is_worked_out_as_the_row_is_added() {
    let fixture = fixture();
    make(&fixture, "log/purchases.md", &[add(&[("item", "pen")])]);
    let view = read(&fixture.repo, "log/purchases.md").unwrap().unwrap();
    let today = chrono::Utc::now().with_timezone(&crate::urgency::local_zone()).format("%Y-%m-%d").to_string();
    // A run over midnight may add it a day before it asks.
    assert!(view.rows[3][0] == today || view.rows[3][0] < today);
    assert_eq!(view.rows[3][1..], ["", "pen", "1"]);
}

#[test]
fn the_first_row_makes_the_file_a_note_declares() {
    let fixture = fixture();
    let first = add(&[("day", "2026-12-22"), ("text", "a \"b\"")]);
    let changed = commit(&fixture.repo, "new.md", "absent", &[first.clone()], None).unwrap().unwrap();
    assert_eq!(text(&fixture, "new.csv"), "day,text\n2026-12-22,\"a \"\"b\"\"\"\n");
    // Its answer lost, it is asked for again, and finds itself made.
    let again = commit(&fixture.repo, "new.md", "absent", &[first], None).unwrap().unwrap();
    assert_eq!((again.commit, again.version), (None, changed.version));
}

#[test]
fn what_a_column_does_not_take_is_refused() {
    let fixture = fixture();
    let at = version(&fixture, "log/purchases.csv");
    let pen = ("item", "pen");
    for (change, why) in [
        (add(&[("day", "")]), "day is required."),
        (add(&[("day", "2026-12-22")]), "item is required."),
        (add(&[pen, ("day", "22/12")]), "day: \"22/12\" is not a date"),
        (add(&[pen, ("shop", "bank")]), "shop: \"bank\" is not one of"),
        (add(&[pen, ("amount", "1e3")]), "amount: \"1e3\" is not a number"),
        (add(&[("item", "tape")]), "item: \"tape\" is no row of log/item.csv"),
        (add(&[pen, ("size", "1")]), "log/purchases.csv has no column size"),
        (update(0, &[("item", "")]), "item is required."),
        (update(9, &[pen]), "There is no row 9."),
        (Change::Note { row: 0, column: "shop".to_owned() }, "no column shop of the type note"),
    ] {
        let said = refused(&fixture, "log/purchases.csv", &at, &[change]);
        assert!(said.contains(why), "{said}");
    }
    assert_eq!(text(&fixture, "log/purchases.csv"), PURCHASES);
}

#[test]
fn an_address_is_one_a_click_opens() {
    let column = Column { kind: Kind::Url, ..Column::text("link", true) };
    for address in ["https://example.com/", "HTTP://example.com/a?b=c#d", "https://example.com/\u{98df}"] {
        assert_eq!(column.fault(address), None);
    }
    for other in ["http:example.com", "https:/example.com", "https://example.com/a b", "https://example.com/\na", "https://", "javascript:alert(1)//https://a.b", "example.com"] {
        assert!(column.fault(other).is_some(), "{other}");
    }
}

#[test]
fn a_list_is_joined_only_where_it_reads_back_the_same() {
    let cell = |json: serde_json::Value| serde_json::from_value::<Cell>(json).map_err(|error| error.to_string());
    assert_eq!(cell(serde_json::json!(["a", 1, "b c"])), Ok(Cell("a;1;b c".to_owned())));
    assert_eq!(cell(serde_json::json!("a;b")), Ok(Cell("a;b".to_owned())));
    let said = cell(serde_json::json!(["salt; pepper", "b"])).unwrap_err();
    assert!(said.contains("which parts the values"), "{said}");
}

#[test]
fn a_change_finds_its_row_where_others_moved_it() {
    let fixture = fixture();
    let read = version(&fixture, "log/item.csv");
    make(&fixture, "log/item.csv", &[update(0, &[("price", "150")]), add(&[("name", "ruler")])]);
    let pen = refused(&fixture, "log/item.csv", &read, &[update(0, &[("price", "1")])]);
    assert!(pen.contains("changed or deleted since"), "{pen}");
    let glue = [update(2, &[("price", "95")])];
    let made = commit(&fixture.repo, "log/item.csv", &read, &glue, None).unwrap().unwrap();
    assert!(made.commit.is_some());
    assert_eq!(text(&fixture, "log/item.csv"), "name,price,memo\npen,150,\n\"paper, white\",480,\nglue,95,\nruler,,\n");
    // Made again with the version it was made of, it finds the row as it left it.
    assert_eq!(commit(&fixture.repo, "log/item.csv", &read, &glue, None).unwrap().unwrap().commit, None);
}

#[test]
fn a_version_of_another_file_is_none_of_the_tables() {
    let fixture = fixture();
    // The row is there already, so over another file's version it would seem to be added since.
    let set = [add(&[("day", "2026-12-20"), ("shop", "online"), ("item", "pen"), ("amount", "2")])];
    let head = fixture.repo.head().unwrap().peel_to_tree().unwrap();
    for other in ["log/purchases.md", "log/item.csv", "note.md"] {
        let version = head.get_path(std::path::Path::new(other)).unwrap().id().to_string();
        let said = refused(&fixture, "log/purchases.csv", &version, &set);
        assert_eq!(said, format!("{version} is no version of log/purchases.csv: read the table again."));
    }
    // One from before a column was added is.
    let read = version(&fixture, "log/purchases.csv");
    crate::models::commit_save(&fixture.repo, "log/purchases.csv", PURCHASES.replace("amount\n", "amount,extra\n").as_bytes(), "By hand").unwrap();
    commit(&fixture.repo, "log/purchases.csv", &read, &set, None).unwrap().unwrap().commit.expect("added");
}

#[test]
fn one_of_two_rows_alike_is_changed_by_its_place_among_them() {
    let fixture = fixture();
    let read = version(&fixture, "log/purchases.csv");
    make(&fixture, "log/purchases.csv", &[add(&[("day", "2026-12-23"), ("item", "glue")])]);
    commit(&fixture.repo, "log/purchases.csv", &read, &[update(1, &[("amount", "3")])], None).unwrap();
    assert!(text(&fixture, "log/purchases.csv").starts_with("day,shop,item,amount\n2026-12-20,online,pen,2\n2026-12-20,online,pen,3\n"));
    // One of the two is gone from what was read, so which is meant is not known.
    let said = refused(&fixture, "log/purchases.csv", &read, &[Change::Delete { row: 0 }]);
    assert!(said.contains("changed or deleted since"), "{said}");
}

#[test]
fn rows_like_one_added_since_are_added_beside_it() {
    let fixture = fixture();
    let read = version(&fixture, "log/purchases.csv");
    let (pen, glue) = (add(&[("day", "2026-12-23"), ("item", "pen")]), add(&[("day", "2026-12-23"), ("item", "glue")]));
    make(&fixture, "log/purchases.csv", &[pen.clone()]);
    let both = [pen.clone(), glue];
    let made = commit(&fixture.repo, "log/purchases.csv", &read, &both, None).unwrap().unwrap();
    assert!(made.commit.is_some());
    let rows = format!("{PURCHASES}2026-12-23,,pen,1\n2026-12-23,,pen,1\n2026-12-23,,glue,1\n");
    assert_eq!(text(&fixture, "log/purchases.csv"), rows);
    // Made again, all of them are there, and so are two alike.
    for again in [&both[..], &[pen.clone(), pen.clone()]] {
        assert_eq!(commit(&fixture.repo, "log/purchases.csv", &read, again, None).unwrap().unwrap().commit, None);
    }
    commit(&fixture.repo, "log/purchases.csv", &read, &[pen.clone(), pen.clone(), pen], None).unwrap().unwrap().commit.expect("three are more than were added");
}

#[test]
fn a_key_renamed_is_renamed_where_it_is_named() {
    let fixture = fixture();
    let changed = make(&fixture, "log/item.csv", &[update(1, &[("name", "paper")])]);
    assert_eq!(changed.others, ["log/purchases.csv"]);
    assert_eq!(text(&fixture, "log/item.csv"), "name,price,memo\npen,120,\npaper,480,\nglue,90,\n");
    assert!(text(&fixture, "log/purchases.csv").ends_with("2026-12-21,,paper,1.5\n"));
}

#[test]
fn a_key_is_not_renamed_to_one_named_that_another_row_is_yet_to_leave() {
    let fixture = fixture();
    let at = version(&fixture, "log/item.csv");
    let (pen, paper) = (update(0, &[("name", "paper, white")]), update(1, &[("name", "paper")]));
    // The purchases of pen and of paper would both read "paper, white" after the first of these.
    let said = refused(&fixture, "log/item.csv", &at, &[pen.clone(), paper.clone()]);
    assert_eq!(said, "\"paper, white\" is in log/item.csv already, and a key names one row.");
    make(&fixture, "log/item.csv", &[paper, pen]);
    assert_eq!(text(&fixture, "log/item.csv"), "name,price,memo\n\"paper, white\",120,\npaper,480,\nglue,90,\n");
    assert_eq!(
        text(&fixture, "log/purchases.csv"),
        "day,shop,item,amount\n2026-12-20,online,\"paper, white\",2\n2026-12-20,online,\"paper, white\",2\n2026-12-21,,paper,1.5\n",
    );
    // The same where the row itself goes on to another key, by one no purchase names.
    let through = [update(1, &[("name", "glue")]), update(1, &[("name", "blue paper")])];
    let said = refused(&fixture, "log/item.csv", &version(&fixture, "log/item.csv"), &through);
    assert_eq!(said, "\"glue\" is in log/item.csv already, and a key names one row.");
    // Where no row names either, there is nothing to confuse.
    make(&fixture, "log/item.csv", &[add(&[("name", "ruler")])]);
    make(&fixture, "log/item.csv", &[update(2, &[("name", "ruler")]), update(3, &[("name", "glue")])]);
    assert!(text(&fixture, "log/item.csv").ends_with("paper,480,\nruler,90,\nglue,,\n"));
}

#[test]
fn a_key_renamed_is_renamed_through_a_table_it_is_the_key_of() {
    let fixture = fixture();
    let relation = |to: &str, key: &str| format!("---\ntable:\n    {key}fields:\n        item: {{type: relation, to: {to}}}\n---\n");
    for (path, content) in [
        ("log/stock.md", relation("item.csv", "key: item\n    ")),
        ("log/stock.csv", "item\npen\nglue\n".to_owned()),
        ("log/orders.md", relation("stock.csv", "")),
        ("log/orders.csv", "item\nglue\npen\n".to_owned()),
    ] {
        crate::models::commit_save(&fixture.repo, path, content.as_bytes(), "By hand").unwrap();
    }
    let changed = make(&fixture, "log/item.csv", &[update(0, &[("name", "pens")])]);
    assert_eq!(changed.others, ["log/orders.csv", "log/purchases.csv", "log/stock.csv"]);
    assert_eq!(text(&fixture, "log/orders.csv"), "item\nglue\npens\n");
    assert_eq!(messages(&read(&fixture.repo, "log/orders.md").unwrap().unwrap()), Vec::<String>::new());
}

#[test]
fn a_key_names_one_row_and_one_named_is_not_deleted() {
    let fixture = fixture();
    let at = version(&fixture, "log/item.csv");
    for change in [add(&[("name", "pen")]), update(2, &[("name", "pen")])] {
        let said = refused(&fixture, "log/item.csv", &at, &[change]);
        assert_eq!(said, "\"pen\" is in log/item.csv already, and a key names one row.");
    }
    let said = refused(&fixture, "log/item.csv", &at, &[Change::Delete { row: 0 }]);
    assert_eq!(said, "\"pen\" is named by 2 rows of log/purchases.csv, so it was not deleted.");
    make(&fixture, "log/item.csv", &[Change::Delete { row: 2 }]);
    assert_eq!(text(&fixture, "log/item.csv"), "name,price,memo\npen,120,\n\"paper, white\",480,\n");
}

#[test]
fn a_key_is_kept_as_a_relation_can_name_it() {
    let fixture = fixture();
    // As the keyboard of a phone leaves a word it completed.
    make(&fixture, "log/item.csv", &[add(&[("name", "tape "), ("memo", "")])]);
    assert!(text(&fixture, "log/item.csv").ends_with("tape,,\n"));
    make(&fixture, "log/purchases.csv", &[add(&[("day", "2026-12-22"), ("item", "tape ")])]);
    assert!(text(&fixture, "log/purchases.csv").ends_with("2026-12-22,,tape,1\n"));

    crate::models::commit_save(&fixture.repo, "log/item.csv", b"name,price\ntape ,\n", "By hand").unwrap();
    let view = read(&fixture.repo, "log/item.csv").unwrap().unwrap();
    assert_eq!(messages(&view), ["\"tape \" has white space around it, which no relation is written with."]);
}

#[test]
fn a_change_that_says_what_is_there_writes_nothing() {
    let fixture = fixture();
    assert_eq!(make(&fixture, "log/item.csv", &[update(0, &[("price", "120")])]).commit, None);
}

#[test]
fn a_column_the_file_lacks_is_added_as_it_is_first_written() {
    let fixture = fixture();
    crate::models::commit_save(&fixture.repo, "log/item.csv", b"name\npen\nglue\n", "By hand").unwrap();
    make(&fixture, "log/item.csv", &[update(1, &[("price", "90")])]);
    assert_eq!(text(&fixture, "log/item.csv"), "name,price\npen,\nglue,90\n");

    // One each row must hold a value of is missed while the file has no column for it.
    crate::models::commit_save(&fixture.repo, "log/purchases.csv", b"day,shop\n2026-12-20,online\n", "By hand").unwrap();
    let view = read(&fixture.repo, "log/purchases.csv").unwrap().unwrap();
    assert_eq!(messages(&view), ["No row has a item, as the file has no column of that name."]);

    // What a row has beyond the columns is no value of the new one, nor lost to it.
    crate::models::commit_save(&fixture.repo, "log/item.csv", b"name\npaper, white\nglue\n", "By hand").unwrap();
    make(&fixture, "log/item.csv", &[update(0, &[("price", "480")])]);
    assert_eq!(text(&fixture, "log/item.csv"), "name,price\npaper,480, white\nglue,\n");
    let view = read(&fixture.repo, "log/item.csv").unwrap().unwrap();
    assert!(messages(&view).contains(&"The row has 3 cells for 2 columns.".to_owned()), "{:?}", messages(&view));
}

#[test]
fn a_row_is_given_a_note_named_by_its_key() {
    let fixture = fixture();
    let changed = make(&fixture, "log/item.csv", &[Change::Note { row: 1, column: "memo".to_owned() }]);
    assert_eq!(changed.notes, ["log/item/paper, white.md"]);
    let note = text(&fixture, "log/item/paper, white.md");
    assert!(note.starts_with("---\ncreated_at: ") && note.ends_with("---\n\n# paper, white\n"), "{note}");
    assert!(text(&fixture, "log/item.csv").contains("\"paper, white\",480,\"/log/item/paper, white.md\"\n"));
    assert_eq!(messages(&read(&fixture.repo, "log/item.csv").unwrap().unwrap()), Vec::<String>::new());
}

#[test]
fn a_note_for_a_row_takes_no_file_away() {
    let fixture = fixture();
    crate::models::commit_save(&fixture.repo, "log/item", b"A file\n", "By hand").unwrap();
    let change = Change::Note { row: 0, column: "memo".to_owned() };
    let error = commit(&fixture.repo, "log/item.csv", &version(&fixture, "log/item.csv"), &[change], None).unwrap_err();
    assert!(error.to_string().contains("log/item is a file"), "{error}");
    assert_eq!(text(&fixture, "log/item"), "A file\n");
}

#[test]
fn a_change_makes_no_file_in_the_task_tree() {
    let fixture = fixture();
    let task = ".tasks/trip-00000001-0000-4000-8000-000000000000";
    let (note, csv) = (format!("{task}.md"), format!("{task}.csv"));
    let by_hand = |path: &str, content: &str| {
        let head = fixture.repo.head().unwrap().target().unwrap();
        fixture.commit_at("refs/heads/main", &[head], &[(path, Some(content))], 1_700_000_001, 0, "By hand");
    };
    by_hand(&note, ITEMS_NOTE);
    let said = refused(&fixture, &note, "absent", &[add(&[("name", "pen")])]);
    assert!(said.contains(&csv) && said.contains("read as a task"), "{said}");

    // One put there by hand is still a table, but its rows are given no note there.
    by_hand(&csv, ITEMS);
    let said = refused(&fixture, &csv, &version(&fixture, &csv), &[Change::Note { row: 0, column: "memo".to_owned() }]);
    assert!(said.contains("pen.md"), "{said}");
    make(&fixture, &csv, &[update(0, &[("price", "150")])]);
}

#[test]
fn a_table_moves_with_its_note_and_is_still_named() {
    let fixture = fixture();
    make(&fixture, "log/item.csv", &[Change::Note { row: 0, column: "memo".to_owned() }]);
    let renamed = commit_rename_in_place(&fixture.repo, "log/item.md", "items.md", None, false).unwrap().unwrap();
    assert!(renamed.renames.contains(&("log/item.csv".to_owned(), "log/items.csv".to_owned())));
    assert!(text(&fixture, "log/purchases.md").contains("to: items.csv"), "{}", text(&fixture, "log/purchases.md"));
    assert!(text(&fixture, "log/items.csv").contains("pen,120,/log/items/pen.md\n"));

    commit_note_move(&fixture.repo, "log/items.md", Destination::Into("base"), None, false).unwrap().unwrap();
    assert!(text(&fixture, "log/purchases.md").contains("to: /base/items.csv"), "{}", text(&fixture, "log/purchases.md"));
    commit_note_move(&fixture.repo, "log/purchases.md", Destination::Into(""), None, false).unwrap().unwrap();
    for path in ["base/items.md", "purchases.md"] {
        assert_eq!(messages(&read(&fixture.repo, path).unwrap().unwrap()), Vec::<String>::new(), "{path}");
    }

    // A note a row names, moved by itself, is still named too.
    commit_note_move(&fixture.repo, "base/items/pen.md", Destination::Into(""), None, false).unwrap().unwrap();
    assert!(text(&fixture, "base/items.csv").contains("pen,120,/pen.md\n"));

    let alone = commit_rename_in_place(&fixture.repo, "purchases.csv", "item.csv", None, true).unwrap_err();
    assert!(alone.to_string().contains("Move or rename that note"), "{alone}");
    let extension = commit_rename_in_place(&fixture.repo, "purchases.md", "purchases.txt", None, true).unwrap_err();
    assert!(extension.to_string().contains("ends with .md"), "{extension}");
    assert!(commit_rename_in_place(&fixture.repo, "plain.csv", "other.csv", None, false).unwrap().is_some());
}

#[test]
fn a_table_without_a_row_takes_no_others() {
    let fixture = fixture();
    let error = commit_rename_in_place(&fixture.repo, "new.md", "plain.md", None, true).unwrap_err();
    assert!(error.to_string().contains("plain.csv is there already"), "{error}");
    crate::models::commit_save(&fixture.repo, "log/new.csv", b"a\n1\n", "By hand").unwrap();
    let error = commit_note_move(&fixture.repo, "new.md", Destination::Into("log"), None, false).unwrap_err();
    assert!(error.to_string().contains("log/new.csv is there already"), "{error}");
    // A note that declares none goes beside a file as it ever did.
    commit_rename_in_place(&fixture.repo, "note.md", "plain.md", None, false).unwrap().unwrap().commit.expect("renamed");
}

#[test]
fn a_table_named_with_quotes_is_followed_again() {
    let fixture = fixture();
    let schema = |to: &str| PURCHASES_NOTE.replace("to: item.csv", &format!("to: {to}"));
    let mut from = "item.md";
    for (name, to) in [
        ("the \"new\".md", r#""the \"new\".csv""#),
        ("Tom's.md", r#""Tom's.csv""#),
        ("item.md", "item.csv"),
    ] {
        commit_rename_in_place(&fixture.repo, &format!("log/{from}"), name, None, false).unwrap().unwrap();
        assert_eq!(text(&fixture, "log/purchases.md"), schema(to));
        from = name;
    }
    // As YAML spells one in single quotes, by hand.
    commit_rename_in_place(&fixture.repo, "log/item.md", "Tom's.md", None, false).unwrap().unwrap();
    crate::models::commit_save(&fixture.repo, "log/purchases.md", schema("'Tom''s.csv'").as_bytes(), "By hand").unwrap();
    commit_rename_in_place(&fixture.repo, "log/Tom's.md", "item.md", None, false).unwrap().unwrap();
    assert!(text(&fixture, "log/purchases.md").contains("to: item.csv,"));
}

#[test]
fn a_cell_that_names_no_note_is_left_as_its_table_moves() {
    let fixture = fixture();
    let rows = b"name,price,memo\npen,120,in a box of ten\nglue,90,../note.md\n";
    crate::models::commit_save(&fixture.repo, "log/item.csv", rows, "By hand").unwrap();
    commit_note_move(&fixture.repo, "log/item.md", Destination::Into("base/of"), None, false).unwrap().unwrap();
    assert_eq!(text(&fixture, "base/of/item.csv"), "name,price,memo\npen,120,in a box of ten\nglue,90,/note.md\n");
}

const PLANTS_NOTE: &str = "---\ntable:\n    key: name\n    fields:\n        name: text\n        photo: image\n        shown: =photo\n---\n# Plants\n";

/// A fixture with the table `garden/plants.md`, whose rows name the images beside it.
fn pictured() -> RepoFixture {
    let fixture = fixture();
    let rows = "name,photo\nfern,plants/fern.png\nmoss,/moss.JPG\nreed,\n";
    for (path, content) in [("garden/plants.md", PLANTS_NOTE), ("garden/plants/fern.png", "png"), ("moss.JPG", "jpg"), ("garden/plants.csv", rows)] {
        crate::models::commit_save(&fixture.repo, path, content.as_bytes(), "By hand").unwrap();
    }
    fixture
}

#[test]
fn a_cell_names_an_image_that_is_there() {
    let fixture = pictured();
    assert_eq!(messages(&view_of(&fixture, "garden/plants.csv")), Vec::<String>::new());
    // Its path is from the table that names it, which a column worked out may not be of.
    assert_eq!(view_of(&fixture, "garden/plants.csv").columns.iter().map(|column| column.kind).collect::<Vec<_>>(), [Kind::Text, Kind::Image, Kind::Text]);
    make(&fixture, "garden/plants.csv", &[update(2, &[("photo", "../moss.JPG")])]);

    let before = version(&fixture, "garden/plants.csv");
    for (value, why) in [
        ("plants/reed.png", "photo: there is no image at plants/reed.png."),
        ("/note.md", "photo: \"/note.md\" is not the name of an image, which ends with one of .png,"),
        ("https://example.com/reed.png", "photo: there is no image at https://example.com/reed.png."),
    ] {
        let said = refused(&fixture, "garden/plants.csv", &before, &[update(2, &[("photo", value)])]);
        assert!(said.starts_with(why), "{value}: {said}");
    }

    crate::models::commit_delete(&fixture.repo, "moss.JPG", "By hand", None).unwrap();
    assert_eq!(messages(&view_of(&fixture, "garden/plants.csv")), ["There is no image at /moss.JPG.", "There is no image at ../moss.JPG."]);
}

#[test]
fn an_image_a_row_names_is_named_wherever_either_moves() {
    let fixture = pictured();
    // The images in the folder of the table's note go with it, and the ones elsewhere stay.
    commit_note_move(&fixture.repo, "garden/plants.md", Destination::Into(""), None, false).unwrap().unwrap();
    assert_eq!(text(&fixture, "plants/fern.png"), "png");
    assert_eq!(text(&fixture, "plants.csv"), "name,photo\nfern,plants/fern.png\nmoss,/moss.JPG\nreed,\n");
    commit_rename_in_place(&fixture.repo, "plants.md", "herbs.md", None, false).unwrap().unwrap();
    assert_eq!(text(&fixture, "herbs.csv"), "name,photo\nfern,herbs/fern.png\nmoss,/moss.JPG\nreed,\n");

    commit_rename_in_place(&fixture.repo, "moss.JPG", "moss-1.jpg", None, false).unwrap().unwrap();
    assert_eq!(text(&fixture, "herbs.csv"), "name,photo\nfern,herbs/fern.png\nmoss,/moss-1.jpg\nreed,\n");
    assert_eq!(messages(&view_of(&fixture, "herbs.csv")), Vec::<String>::new());
}

#[test]
fn an_image_a_schema_gives_is_named_wherever_either_moves() {
    let fixture = fixture();
    let note = |default: &str, set: &str, wanted: &str| format!(
        "table:\n    fields:\n        name: text\n        photo: {{ type: image, default: {default} }}\n    actions:\n        Fern: {{ set: {{ name: fern, photo: {set} }} }}\n    views:\n        Unseen:\n            where: {{ photo: {wanted} }}\n---\n# Plants\n",
    );
    let before = format!("---\n{}", note("none.png", "plants/fern.png", "../none.png"));
    for (path, content) in [("garden/plants.md", &before[..]), ("garden/none.png", "a"), ("garden/plants/fern.png", "b"), ("none.png", "c")] {
        crate::models::commit_save(&fixture.repo, path, content.as_bytes(), "By hand").unwrap();
    }
    commit_note_move(&fixture.repo, "garden/plants.md", Destination::Into(""), None, false).unwrap().unwrap();
    assert!(text(&fixture, "plants.md").ends_with(&note("garden/none.png", "plants/fern.png", "none.png")));
    make(&fixture, "plants.csv", &[add(&[("name", "reed")])]);
    commit_rename_in_place(&fixture.repo, "garden/none.png", "blank.png", None, false).unwrap().unwrap();
    assert!(text(&fixture, "plants.md").ends_with(&note("garden/blank.png", "plants/fern.png", "none.png")));
    make(&fixture, "plants.csv", &[add(&[("name", "moss")])]);
    assert_eq!(text(&fixture, "plants.csv"), "name,photo\nreed,garden/blank.png\nmoss,garden/blank.png\n");
}

#[test]
fn an_image_a_new_row_begins_with_is_reported_where_none_is_there() {
    let fixture = pictured();
    let note = "---\ntable:\n    fields:\n        name: text\n        photo: { type: image, default: none.png }\n    actions:\n        Fern: { set: { photo: plants/fern.png } }\n        Reed: { set: { photo: plants/reed.png } }\n---\n# Plants\n";
    crate::models::commit_delete(&fixture.repo, "garden/plants.md", "By hand", None).unwrap();
    crate::models::commit_save(&fixture.repo, "garden/plants.md", note.as_bytes(), "By hand").unwrap();
    assert_eq!(messages(&view_of(&fixture, "garden/plants.csv")), [
        "There is no image at none.png, the default of photo, so a new row that names no other is refused.",
        "There is no image at plants/reed.png, which the action Reed sets photo to.",
    ]);
}

/// A formula is no path, and what it comes to is asked as the row is added.
#[test]
fn an_image_an_action_works_out_is_not_taken_for_a_path() {
    let fixture = pictured();
    let note = "---\ntable:\n    fields:\n        plant: { type: relation, to: ../garden/plants.csv }\n        photo: image\n        first: =plant.photo\n    row_actions:\n        Again: { set: { plant: =plant, photo: =plant.photo } }\n        See: { into: ../garden/seen.csv, set: { photo: =first } }\n        Moss: { into: ../garden/seen.csv, set: { photo: none.png } }\n---\n# Visits\n";
    crate::models::commit_save(&fixture.repo, "visits/day.md", note.as_bytes(), "By hand").unwrap();
    crate::models::commit_save(&fixture.repo, "garden/seen.md", b"---\ntable:\n    fields:\n        photo: image\n---\n# Seen\n", "By hand").unwrap();
    make(&fixture, "visits/day.csv", &[add(&[("plant", "fern")])]);
    let visits = view_of(&fixture, "visits/day.csv");
    assert_eq!(messages(&visits), ["There is no image at none.png, which the action Moss sets photo to."]);
    let shown = visits.columns.iter().position(|column| column.name == "first").unwrap();
    assert_eq!(visits.rows[0][shown], "/garden/plants/fern.png");
    // Each path is from the directory of the table that holds it.
    let act = |action: &str, into: &str| {
        act(&fixture.repo, "visits/day.csv", Versions { own: &version(&fixture, "visits/day.csv"), into: Some(&version(&fixture, into)) }, action, Some(0), &Values::new(), None).unwrap().unwrap()
    };
    act("Again", "visits/day.csv");
    assert_eq!(text(&fixture, "visits/day.csv"), "plant,photo\nfern,\nfern,/garden/plants/fern.png\n");
    act("See", "garden/seen.csv");
    assert_eq!(text(&fixture, "garden/seen.csv"), "photo\n/garden/plants/fern.png\n");
}

#[test]
fn paths_in_a_list_or_for_another_table_follow_too() {
    let fixture = pictured();
    let note = |fern: &str, moss: &str, seen: &str, blank: &str| format!(
        "---\ntable:\n    fields:\n        name: text\n        photo: {{ type: image, default: {blank} }}\n    views:\n        Both:\n            where: {{ photo: [{fern}, {moss}] }}\n        Listed:\n            where:\n                photo:\n                    - {moss}\n                    - {fern}\n    row_actions:\n        See: {{ into: ../visits/day.csv, set: {{ photo: {seen} }} }}\n---\n# Plants\n",
    );
    crate::models::commit_save(&fixture.repo, "visits/day.md", b"---\ntable:\n    fields:\n        photo: image\n---\n# Visits\n", "By hand").unwrap();
    for (path, content) in [("visits/none.png", "a"), ("garden/none.png", "b")] {
        crate::models::commit_save(&fixture.repo, path, content.as_bytes(), "By hand").unwrap();
    }
    crate::models::commit_delete(&fixture.repo, "garden/plants.md", "By hand", None).unwrap();
    crate::models::commit_save(&fixture.repo, "garden/plants.md", note("plants/fern.png", "/moss.JPG", "none.png", "none.png").as_bytes(), "By hand").unwrap();
    let rename = |path: &str, name: &str| commit_rename_in_place(&fixture.repo, path, name, None, false).unwrap().unwrap();
    rename("garden/plants/fern.png", "shade.png");
    rename("moss.JPG", "wet.JPG");
    rename("visits/none.png", "blank.png");
    // No image any more, which the column would not be read with: it is said to be gone instead.
    rename("garden/none.png", "none.txt");
    let made = text(&fixture, "garden/plants.md");
    assert!(made.ends_with(&note("plants/shade.png", "/wet.JPG", "blank.png", "none.png")[4..]), "{made}");
    assert_eq!(messages(&view_of(&fixture, "garden/plants.csv")), ["There is no image at none.png, the default of photo, so a new row that names no other is refused."]);
}

/// The path is from the directory of each table's note.
#[test]
fn an_action_names_an_image_from_where_the_other_table_is() {
    let fixture = pictured();
    let note = PLANTS_NOTE.replace("---\n# Plants", "    row_actions:\n        See: { into: ../visits/day.csv, set: { photo: =photo } }\n---\n# Plants");
    crate::models::commit_delete(&fixture.repo, "garden/plants.md", "By hand", None).unwrap();
    crate::models::commit_save(&fixture.repo, "garden/plants.md", note.as_bytes(), "By hand").unwrap();
    crate::models::commit_save(&fixture.repo, "visits/day.md", b"---\ntable:\n    fields:\n        photo: image\n---\n# Visits\n", "By hand").unwrap();
    // One of the same name there is another image.
    crate::models::commit_save(&fixture.repo, "visits/plants/fern.png", b"another", "By hand").unwrap();
    for row in 0..2 {
        let (own, into) = (version(&fixture, "garden/plants.csv"), version(&fixture, "visits/day.csv"));
        act(&fixture.repo, "garden/plants.csv", Versions { own: &own, into: Some(&into) }, "See", Some(row), &Values::new(), None).unwrap().unwrap();
    }
    // Whoever reads the table is told what is set, however it is come by.
    assert_eq!(view_of(&fixture, "garden/plants.csv").row_actions[0].set[0].text.as_deref(), Some("=photo"));
    assert_eq!(text(&fixture, "visits/day.csv"), "photo\n/garden/plants/fern.png\n/moss.JPG\n");
}

#[test]
fn a_table_without_a_row_yet_follows_and_is_followed() {
    let fixture = fixture();
    let relation = |to: &str| format!("---\ntable:\n    fields:\n        2026: {{type: relation, to: {to}}}\n---\n");
    crate::models::commit_save(&fixture.repo, "log/plan.md", relation("item.csv").as_bytes(), "Declare").unwrap();
    crate::models::commit_save(&fixture.repo, "uses.md", relation("new.csv").as_bytes(), "Declare").unwrap();
    // The one named moves, then the one naming it, and then one that has no row itself.
    commit_rename_in_place(&fixture.repo, "log/item.md", "items.md", None, false).unwrap().unwrap();
    assert!(text(&fixture, "log/plan.md").contains("to: items.csv"), "{}", text(&fixture, "log/plan.md"));
    commit_note_move(&fixture.repo, "log/plan.md", Destination::Into(""), None, false).unwrap().unwrap();
    assert!(text(&fixture, "plan.md").contains("to: log/items.csv"), "{}", text(&fixture, "plan.md"));
    commit_note_move(&fixture.repo, "new.md", Destination::Into("log"), None, false).unwrap().unwrap();
    assert!(text(&fixture, "uses.md").contains("to: log/new.csv"), "{}", text(&fixture, "uses.md"));
}

#[test]
fn a_file_without_a_schema_is_given_one_to_start_from() {
    let fixture = fixture();
    let mut rows = "day,count,weight,done,kind,\"a: b\",link\n".to_owned();
    for day in 10..30 {
        rows.push_str(&format!("2026-12-{day},{day},{day}.5,true,{},text {day},https://example.com/{day}\n", if day % 2 == 0 { "even" } else { "\"odd, 1\"" }));
    }
    crate::models::commit_save(&fixture.repo, "plain.csv", rows.as_bytes(), "Rows").unwrap();
    let view = read(&fixture.repo, "plain.csv").unwrap().unwrap();
    assert_eq!(view.note, None);
    let suggestion = view.suggestion.unwrap();
    crate::models::commit_save(&fixture.repo, "plain.md", suggestion.as_bytes(), "Declare").unwrap();
    let view = read(&fixture.repo, "plain.csv").unwrap().unwrap();
    assert_eq!(messages(&view), Vec::<String>::new(), "{suggestion}");
    let kinds: Vec<_> = view.columns.iter().map(|column| column.kind).collect();
    assert_eq!(kinds, [Kind::Date, Kind::Integer, Kind::Number, Kind::Checkbox, Kind::Choice, Kind::Text, Kind::Url]);
}

#[test]
fn the_schema_to_start_from_reads_whatever_the_file_holds() {
    let fixture = fixture();
    // A nameless index as pandas writes one, a name with an ideographic space after it, and choices
    // YAML would take for more than text.
    let mut rows = ",\u{540d}\u{524d}\u{3000},kind\n".to_owned();
    for (row, kind) in [":a", "\"b, \u{304b}\u{3099}\"", "?"].iter().cycle().take(30).enumerate() {
        rows.push_str(&format!("{row},text {row},{kind}\n"));
    }
    crate::models::commit_save(&fixture.repo, "plain.csv", rows.as_bytes(), "Rows").unwrap();
    let suggestion = read(&fixture.repo, "plain.csv").unwrap().unwrap().suggestion.unwrap();
    crate::models::commit_save(&fixture.repo, "plain.md", suggestion.as_bytes(), "Declare").unwrap();
    let view = read(&fixture.repo, "plain.csv").unwrap().unwrap();
    assert_eq!(messages(&view), ["The schema has no field , so it is read as text."], "{suggestion}");
    assert_eq!(view.columns.iter().filter(|column| column.declared).count(), 2);
    assert_eq!(view.columns[1].options, [":a", "?", "b, \u{304b}\u{3099}"]);
}

#[test]
fn a_file_that_does_not_read_is_refused_whole() {
    let fixture = fixture();
    crate::models::commit_save(&fixture.repo, "log/item.csv", b"name,name\npen,1\n", "By hand").unwrap();
    let error = read(&fixture.repo, "log/item.md").unwrap_err();
    assert!(error.to_string().contains("two columns are named \"name\""), "{error}");
    let purchases = messages(&read(&fixture.repo, "log/purchases.md").unwrap().unwrap());
    assert_eq!(purchases.len(), 1);
    assert!(purchases[0].contains("two columns are named"), "{purchases:?}");
}

#[test]
fn a_table_whose_note_does_not_read_is_neither_changed_nor_left_behind() {
    let fixture = fixture();
    let broken = ITEMS_NOTE.replace("name: text", "name: text: x");
    crate::models::commit_save(&fixture.repo, "log/item.md", broken.as_bytes(), "By hand").unwrap();
    let view = read(&fixture.repo, "log/item.csv").unwrap().unwrap();
    assert_eq!((view.note.as_deref(), view.suggestion, view.rows.len()), (Some("log/item.md"), None, 3));
    assert_eq!(view.problem_count, 1);
    assert!(view.problems[0].message.contains("does not read"), "{:?}", view.problems);
    // Its key is not known, so neither is what names the row.
    let said = refused(&fixture, "log/item.csv", &view.version, &[Change::Delete { row: 0 }]);
    assert!(said.ends_with("Mend it first."), "{said}");
    commit_rename_in_place(&fixture.repo, "log/item.md", "items.md", None, false).unwrap().unwrap();
    assert_eq!(text(&fixture, "log/items.csv"), ITEMS);
}

/// The fixture both halves read: what moried says of a schema, the web app's validator of the same
/// note must say alike.
#[test]
fn schemas_read_as_the_fixture_says() {
    let cases = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/tables/schemas.yaml")).unwrap();
    let cases: Value = serde_yaml::from_str(&cases).unwrap();
    for (key, reads) in [("read", true), ("refused", false), ("refused_by_moried", false)] {
        for case in cases[key].as_sequence().unwrap() {
            let schema = schema_of("dir/note.md", Some(case)).unwrap();
            assert_eq!(schema.problems.is_empty(), reads, "{}: {:?}", serde_yaml::to_string(case).unwrap(), schema.problems);
        }
    }
}

const DEPOT_NOTE: &str = "---\ntable:\n    key: name\n    fields:\n        name: text\n        area: [city, harbour]\n        typical: =average(\"loads.csv\", weight)\n        total: { formula: '=sum(\"loads.csv\", gross)', unit: kg, decimals: 1 }\n        loads: =count(\"loads.csv\")\n        first: =min(\"loads.csv\", day)\n    row_actions:\n        Send: { into: loads.csv, set: { day: =today, depot: =name, trip: 1, weight: =typical }, edit: [weight, boxes] }\n---\n# Depots\n";
const DEPOTS: &str = "name,area\nnorth,city\neast,harbour\nsouth,city\n";
const LOADS_NOTE: &str = "---\ntable:\n    fields:\n        day: date\n        depot: { type: relation, to: depot.csv }\n        trip: integer\n        weight: number\n        boxes: integer\n        on pallet: checkbox\n        memo: note\n        gross: =weight * boxes + 20 * `on pallet`\n        area: =depot.area\n    views:\n        daily: { group: day, sum: gross }\n    actions:\n        Begin: { set: { day: =today, trip: 1 }, edit: [depot] }\n    row_actions:\n        Next trip: { set: { day: =day, depot: =depot, trip: =trip + 1, weight: =weight, boxes: =boxes }, edit: [weight, boxes] }\n        Next depot: { set: { day: =day, trip: 1 } }\n---\n# Loads\n";
const LOADS: &str = "day,depot,trip,weight,boxes,on pallet,memo\n2026-12-20,north,1,45,10,,/note.md\n2026-12-20,north,2,47.5,8,false,\n2026-12-21,east,1,20,12,true,\n2026-12-22,north,1,,5,,\n";

fn shipping() -> RepoFixture {
    let fixture = fixture();
    for (path, text) in [("freight/depot.md", DEPOT_NOTE), ("freight/depot.csv", DEPOTS), ("freight/loads.md", LOADS_NOTE), ("freight/loads.csv", LOADS)] {
        crate::models::commit_save(&fixture.repo, path, text.as_bytes(), "Add").unwrap();
    }
    fixture
}

fn column_of(view: &View, name: &str) -> Vec<String> {
    let at = view.columns.iter().position(|column| column.name == name).unwrap_or_else(|| panic!("no column {name}"));
    view.rows.iter().map(|row| row[at].clone()).collect()
}

#[test]
fn a_formula_is_worked_out_of_the_row_those_it_names_and_those_that_name_it() {
    let fixture = shipping();
    let loads = read(&fixture.repo, "freight/loads.md").unwrap().unwrap();
    assert_eq!(messages(&loads), Vec::<String>::new());
    // Nothing recorded comes to nothing, rather than to 0.
    assert_eq!(column_of(&loads, "gross"), ["450", "380", "260", ""]);
    assert_eq!(column_of(&loads, "area"), ["city", "city", "harbour", "city"]);
    assert_eq!(loads.columns.iter().find(|column| column.name == "area").unwrap().kind, Kind::Choice);

    let depots = read(&fixture.repo, "freight/depot.csv").unwrap().unwrap();
    assert_eq!(messages(&depots), Vec::<String>::new());
    assert_eq!(column_of(&depots, "typical"), ["46.25", "20", ""]);
    assert_eq!(column_of(&depots, "total"), ["830", "260", "0"]);
    assert_eq!(column_of(&depots, "loads"), ["3", "1", "0"]);
    assert_eq!(column_of(&depots, "first"), ["2026-12-20", "2026-12-21", ""]);
    let first = depots.columns.iter().find(|column| column.name == "first").unwrap();
    assert_eq!((first.kind, first.formula.as_deref()), (Kind::Date, Some("=min(\"loads.csv\", day)")));
}

#[test]
fn a_formula_that_cannot_be_worked_out_says_why_and_costs_nothing_else() {
    let fixture = shipping();
    let with = |fields: &str| {
        let note = format!("---\ntable:\n    key: name\n    fields:\n        name: text\n        price: number\n        item: {{ type: relation, to: log/item.csv }}\n        {fields}\n---\n");
        crate::models::commit_save(&fixture.repo, "t.md", note.as_bytes(), "Add").unwrap();
        crate::models::commit_save(&fixture.repo, "t.csv", b"name,price,item\na,0,pen\n", "Add").unwrap_or(fixture.repo.head().unwrap().target().unwrap());
        let view = read(&fixture.repo, "t.md").unwrap().unwrap();
        assert_eq!(view.rows[0][..2], ["a", "0"]);
        (messages(&view), view.rows[0][3..].to_vec())
    };
    assert_eq!(with("x: =name * 2"), (vec!["x is not worked out: name holds no number.".to_owned()], vec![String::new()]));
    assert_eq!(with("x: =price.name"), (vec!["x is not worked out: price of t.csv is no relation, so nothing follows it.".to_owned()], vec![String::new()]));
    assert_eq!(with("x: =item.size"), (vec!["x is not worked out: log/item.csv has no column size.".to_owned()], vec![String::new()]));
    assert_eq!(with("x: =count(\"log/item.csv\")"), (vec!["x is not worked out: no relation of log/item.csv names a row of t.csv.".to_owned()], vec![String::new()]));
    let (messages, _) = with("x: =y + 1\n        y: =x + 1");
    assert_eq!(messages, ["x is not worked out: x of t.csv is worked out from itself.", "y is not worked out: x of t.csv is worked out from itself."]);
    // Neither is an error of the schema: the row is.
    assert_eq!(with("x: =1 / price"), (vec![], vec![String::new()]));
    assert_eq!(with("x: =item.price + 1"), (vec![], vec!["121".to_owned()]));
}

#[test]
fn a_formula_is_worked_out_at_once_however_deep_it_names_rows_of_rows() {
    let fixture = fixture();
    let formula = (0..25).fold("n".to_owned(), |of, _| format!("max(\"t.csv\", {of})"));
    let note = format!("---\ntable:\n    key: name\n    fields:\n        name: text\n        up: {{ type: relation, to: t.csv }}\n        n: number\n        x: ={formula}\n---\n");
    for (path, text) in [("t.md", note.as_str()), ("t.csv", "name,up,n\na,a,3\n")] {
        crate::models::commit_save(&fixture.repo, path, text.as_bytes(), "Add").unwrap();
    }
    let view = read(&fixture.repo, "t.md").unwrap().unwrap();
    assert_eq!(messages(&view), Vec::<String>::new());
    assert_eq!(column_of(&view, "x"), ["3"]);
}

#[test]
fn a_chain_of_formulas_longer_than_the_stack_holds_is_said_to_be() {
    let fixture = fixture();
    // The last first, so that the first one asked for is worked out by way of all the others.
    let chain: String = (1..=600).rev().map(|at| format!("        c{at}: =c{} + 1\n", at - 1)).collect();
    let note = format!("---\ntable:\n    fields:\n{chain}        c0: number\n---\n");
    for (path, text) in [("t.md", note.as_str()), ("t.csv", "c0\n1\n")] {
        crate::models::commit_save(&fixture.repo, path, text.as_bytes(), "Add").unwrap();
    }
    let view = read(&fixture.repo, "t.md").unwrap().unwrap();
    assert_eq!(messages(&view)[0], "c600 is not worked out: it is over 200 steps deep, with the formulas it names.");
    assert_eq!(column_of(&view, "c50"), ["51"]);
}

#[test]
fn a_column_worked_out_is_written_nowhere() {
    let fixture = shipping();
    let refusal = refused(&fixture, "freight/loads.csv", &version(&fixture, "freight/loads.csv"), &[update(0, &[("gross", "1")])]);
    assert_eq!(refusal, "gross is worked out by its formula, so nothing is written there.");
    make(&fixture, "freight/loads.csv", &[add(&[("depot", "north"), ("boxes", "3")])]);
    assert!(text(&fixture, "freight/loads.csv").starts_with("day,depot,trip,weight,boxes,on pallet,memo\n"));
    // One made by its first row is made without it, and a file holding one is told of.
    crate::models::commit_save(&fixture.repo, "fresh.md", b"---\ntable:\n    fields:\n        a: number\n        b: =a * 2\n---\n", "Add").unwrap();
    make(&fixture, "fresh.md", &[add(&[("a", "2")])]);
    assert_eq!(text(&fixture, "fresh.csv"), "a\n2\n");
    crate::models::commit_save(&fixture.repo, "fresh.csv", b"a,b\n2,9\n", "Add").unwrap();
    let view = read(&fixture.repo, "fresh.md").unwrap().unwrap();
    assert_eq!(view.rows, [["2", "4"]]);
    assert_eq!(messages(&view), ["The file has a column b, which the schema works out: what it holds there is not read."]);
}

#[test]
fn an_action_adds_the_row_it_begins() {
    let fixture = shipping();
    let act = |path: &str, action: &str, row: Option<usize>, given: &[(&str, &str)]| {
        super::act(&fixture.repo, path, Versions { own: &version(&fixture, path), into: Some(&version(&fixture, "freight/loads.md")) }, action, row, &values(given), None)
    };
    act("freight/loads.md", "Next trip", Some(0), &[("boxes", "9")]).unwrap().unwrap();
    // Nothing of the note about the row, which it does not set.
    assert!(text(&fixture, "freight/loads.csv").ends_with("\n2026-12-20,north,2,45,9,,\n"));
    act("freight/loads.md", "Next depot", Some(1), &[("depot", "east")]).unwrap().unwrap();
    assert!(text(&fixture, "freight/loads.csv").ends_with("\n2026-12-20,east,1,,,,\n"));

    let today = at_present("=today");
    let changed = act("freight/depot.md", "Send", Some(2), &[("weight", "60")]).unwrap().unwrap();
    assert_eq!(changed.csv, "freight/loads.csv");
    assert!(text(&fixture, "freight/loads.csv").ends_with(&format!("\n{today},south,1,60,,,\n")));
    act("freight/loads.md", "Begin", None, &[("depot", "north")]).unwrap().unwrap();
    assert!(text(&fixture, "freight/loads.csv").ends_with(&format!("\n{today},north,1,,,,\n")));

    let why = |result: Result<Option<Changed>>| result.unwrap_err().to_string();
    assert_eq!(why(act("freight/loads.md", "Next trip", None, &[])), "freight/loads.md has no action Next trip. The ones taken with no row: Begin.");
    assert_eq!(why(act("freight/loads.md", "Next trip", Some(99), &[])), "There is no row 99.");
    let stale = super::act(&fixture.repo, "freight/loads.md", Versions { own: "0", into: None }, "Begin", None, &values(&[]), None);
    assert!(why(stale).starts_with("The table is no longer at 0"));

    // A version names the table however it is spelt, as it does for the rows a tool adds itself.
    let spellings: [fn(String) -> String; 3] = [|id| format!("W/\"{id}\""), |id| id.to_uppercase(), |id| format!(" \"{id}\" ")];
    for spelt in spellings {
        let named = spelt(version(&fixture, "freight/loads.md"));
        assert!(super::act(&fixture.repo, "freight/loads.md", Versions { own: &named, into: None }, "Begin", None, &values(&[]), None).is_ok(), "{named}");
    }
    let blank = super::act(&fixture.repo, "freight/loads.md", Versions { own: " ", into: None }, "Begin", None, &values(&[]), None);
    assert!(why(blank).starts_with("The table is no longer at"));
}

#[test]
fn a_number_named_alone_is_given_as_it_was_recorded() {
    let fixture = fixture();
    let note = |rest: &str| format!("---\ntable:\n    fields:\n        code: integer\n        place: number\n{rest}---\n");
    for (path, text) in [
        ("shelf.md", note("    row_actions:\n        Take: { into: taken.csv, set: { code: =code, place: =place } }\n")),
        ("shelf.csv", "code,place\n4901234567894,139.7671248301\n".to_owned()),
        ("taken.md", note("")),
    ] {
        crate::models::commit_save(&fixture.repo, path, text.as_bytes(), "Add").unwrap();
    }
    act(&fixture.repo, "shelf.md", Versions { own: &version(&fixture, "shelf.md"), into: Some("absent") }, "Take", Some(0), &values(&[]), None).unwrap().unwrap();
    assert_eq!(text(&fixture, "taken.csv"), "code,place\n4901234567894,139.7671248301\n");
}

/// The table that declares it stays as it was, so its version tells nothing of a row added already.
#[test]
fn an_action_into_another_table_made_again_adds_its_row_once() {
    let fixture = shipping();
    let own = version(&fixture, "freight/depot.md");
    let act = |into: Option<&str>| super::act(&fixture.repo, "freight/depot.md", Versions { own: &own, into }, "Send", Some(2), &values(&[]), None);
    let rows = || text(&fixture, "freight/loads.csv").lines().count();
    let before = rows();
    let read = version(&fixture, "freight/loads.md");
    let added = act(Some(&read)).unwrap().unwrap();
    let again = act(Some(&read)).unwrap().unwrap();
    assert_eq!((again.commit, again.version, rows()), (None, added.version.clone(), before + 1));
    // Asked for of the table as the first left it, it is a second one.
    assert!(act(Some(&added.version)).unwrap().unwrap().commit.is_some());
    assert_eq!(rows(), before + 2);
    let unnamed = act(None).unwrap_err().to_string();
    assert_eq!(unnamed, "Send adds a row to freight/loads.csv, so name that table's version too, as into_version. read_table gives it.");
    assert_eq!(rows(), before + 2);
}

#[test]
fn an_action_begins_a_row_from_the_defaults_but_for_what_it_sets() {
    let fixture = fixture();
    let note = "---\ntable:\n    fields:\n        day: { type: date, default: =today }\n        item: text\n        amount: { type: number, default: 1 }\n        as noted: =amount\n    \
        actions:\n        Plain:\n    row_actions:\n        Plain: {}\n        Shown: { edit: [item] }\n        Same day: { set: { day: =day } }\n        \
        Again: { set: { item: =item, amount: =amount } }\n        Twice: { set: { item: =item, amount: =amount * 2 } }\n        Noted: { set: { item: '=`as noted`' } }\n---\n";
    for (path, text) in [("t.md", note), ("t.csv", "day,item,amount\n2026-12-20,pen,3.50\n2026-12-21,paper,\n")] {
        crate::models::commit_save(&fixture.repo, path, text.as_bytes(), "Add").unwrap();
    }
    let today = at_present("=today");
    for (action, row, begun) in [
        ("Plain", None, format!("{today},,1")),
        ("Plain", Some(0), format!("{today},,1")),
        ("Shown", Some(0), format!("{today},,1")),
        ("Same day", Some(0), "2026-12-20,,1".to_owned()),
        ("Again", Some(0), format!("{today},pen,3.50")),
        // A cell with nothing in it is what the row holds too, rather than the default.
        ("Again", Some(1), format!("{today},paper,")),
        ("Twice", Some(0), format!("{today},pen,7")),
        ("Noted", Some(0), format!("{today},3.5,1")),
    ] {
        super::act(&fixture.repo, "t.md", Versions { own: &version(&fixture, "t.md"), into: None }, action, row, &values(&[]), None).unwrap().unwrap();
        assert_eq!(text(&fixture, "t.csv").lines().last().unwrap(), begun, "{action} of {row:?}");
    }
}

#[test]
fn an_action_into_a_table_that_cannot_take_it_is_left_out() {
    let fixture = shipping();
    for (action, why) in [
        ("{ into: none.csv }", ""),
        ("{ into: none.csv, set: { a: 1 } }", "The row action X is not read: there is no table at none.csv."),
        ("{ into: freight/loads.csv, set: { a: 1 } }", "The row action X is not read: freight/loads.csv has no column a."),
        ("{ into: freight/loads.csv, set: { trip: one } }", "The row action X is not read: trip does not take \"one\"."),
        ("{ into: freight/loads.csv, edit: [gross] }", "The row action X is not read: freight/loads.csv has no column gross to write."),
        ("{ set: { a: =b * 2 } }", "The row action X is not read: a: b holds no number."),
    ] {
        let note = format!("---\ntable:\n    fields: {{ a: number, b: text }}\n    row_actions:\n        X: {action}\n---\n");
        crate::models::commit_save(&fixture.repo, "t.md", note.as_bytes(), "Add").unwrap();
        let view = read(&fixture.repo, "t.md").unwrap().unwrap();
        let why = if why.is_empty() { "The row action X is not read: there is no table at none.csv." } else { why };
        assert_eq!(messages(&view), [why], "{action}");
        assert!(view.row_actions.is_empty());
    }
}

#[test]
fn a_table_moved_is_followed_by_the_formulas_and_actions_that_name_it() {
    let fixture = shipping();
    commit_rename_in_place(&fixture.repo, "freight/loads.md", "all loads.md", None, false).unwrap();
    let note = text(&fixture, "freight/depot.md");
    assert_eq!(note[note.find("table:").unwrap()..], DEPOT_NOTE.replace("\"loads.csv\"", "\"all loads.csv\"").replace("into: loads.csv", "into: \"all loads.csv\"")["---\n".len()..]);
    let view = read(&fixture.repo, "freight/depot.md").unwrap().unwrap();
    assert_eq!(messages(&view), Vec::<String>::new());
    assert_eq!(column_of(&view, "loads"), ["3", "1", "0"]);

    // The one that names it moved: the link is then written from there.
    commit_note_move(&fixture.repo, "freight/depot.md", Destination::Into(""), None, false).unwrap();
    let view = read(&fixture.repo, "depot.md").unwrap().unwrap();
    assert_eq!(messages(&view), Vec::<String>::new());
    assert!(text(&fixture, "depot.md").contains("=average(\"freight/all loads.csv\", weight)"));
    assert_eq!(column_of(&view, "typical"), ["46.25", "20", ""]);
}

#[test]
fn a_formula_follows_a_table_to_a_name_with_a_quote_in_it() {
    for (to, linked) in [("Bob's loads.md", "\"Bob's loads.csv\""), ("5\" loads.md", "'5\" loads.csv'")] {
        let fixture = shipping();
        let formulas = DEPOT_NOTE.replace("=count(\"loads.csv\")", "=count('loads.csv')");
        crate::models::commit_save(&fixture.repo, "freight/depot.md", formulas.as_bytes(), "Change").unwrap();
        commit_rename_in_place(&fixture.repo, "freight/loads.md", to, None, false).unwrap();
        assert!(text(&fixture, "freight/depot.md").contains(&format!("        loads: =count({linked})\n")));
        let view = read(&fixture.repo, "freight/depot.md").unwrap().unwrap();
        assert_eq!(messages(&view), Vec::<String>::new());
        assert_eq!(column_of(&view, "total"), ["830", "260", "0"]);
    }
}

#[test]
fn a_formula_that_cannot_be_edited_in_place_keeps_no_other_from_following() {
    let fixture = shipping();
    let note = "---\ntable:\n    key: name\n    fields:\n        name: text\n        typical: >-\n            =average(\"loads.csv\",\n            weight)\n        \
        loads: =count(\"loads.csv\")\n        first: { type: relation, to: loads.csv }\n---\n# Depots\n";
    crate::models::commit_save(&fixture.repo, "freight/depot.md", note.as_bytes(), "Change").unwrap();
    commit_rename_in_place(&fixture.repo, "freight/loads.md", "all.md", None, false).unwrap();
    let followed = note.replace("count(\"loads.csv\")", "count(\"all.csv\")").replace("to: loads.csv", "to: all.csv");
    assert!(text(&fixture, "freight/depot.md").ends_with(&followed["---\n".len()..]));
}

#[test]
fn a_view_by_a_formula_that_holds_no_day_is_said_not_to_be_read() {
    let fixture = shipping();
    let note = LOADS_NOTE.replace("{ group: day, sum: gross }", "{ where: { gross: last 10d } }\n        lately: { where: { first: last 10d } }")
        .replace("        gross: =", "        first: =depot.first\n        gross: =");
    crate::models::commit_save(&fixture.repo, "freight/loads.md", note.as_bytes(), "Change").unwrap();
    let view = read(&fixture.repo, "freight/loads.md").unwrap().unwrap();
    assert_eq!(messages(&view), ["The view daily is not read: gross holds no day to look back to."]);
    assert_eq!(view.views.iter().map(|view| view.name.as_str()).collect::<Vec<_>>(), ["lately"]);
}

/// `frontend/src/tables.spec.ts` holds the web app to the same views.
#[test]
fn views_show_what_the_fixture_says() {
    let fixture = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/tables/views.json")).unwrap();
    let fixture: serde_json::Value = serde_json::from_str(&fixture).unwrap();
    let metadata: Value = serde_yaml::to_value(serde_json::json!({ "table": fixture["table"] })).unwrap();
    let mut schema = schema_of("note.md", Some(&metadata)).unwrap();
    // JSON as it is read here is in no order.
    let columns = fixture["columns"].as_array().unwrap();
    schema.columns.sort_by_key(|column| columns.iter().position(|known| known["name"] == column.name.as_str()));
    assert_eq!(schema.problems, Vec::<String>::new());
    let rows: Vec<Vec<String>> = serde_json::from_value(fixture["rows"].clone()).unwrap();
    let today = fixture["today"].as_str().unwrap().parse().unwrap();
    for expected in fixture["views"].as_array().unwrap() {
        let view = schema.views.iter().find(|view| view.name == expected["given"]["name"]).unwrap();
        assert_eq!(serde_json::to_value(view).unwrap(), expected["given"]);
        let shown = arrangement::matching(&schema.columns, &rows, &view.filters, today);
        assert_eq!(serde_json::json!(shown), expected["rows"], "{}", view.name);
        assert_eq!(serde_json::json!(arrangement::sums(&schema.columns, &rows, &shown, &view.sum)), expected["sums"], "{}", view.name);
        let groups = view.group.as_ref().map_or(Vec::new(), |group| arrangement::grouped(&schema.columns, &rows, &shown, group, &view.sum));
        assert_eq!(serde_json::json!(groups), expected["groups"], "{}", view.name);
    }
    assert_eq!(schema.views.len(), fixture["views"].as_array().unwrap().len());
}

const LOG_NOTE: &str = "---\ntable:\n    key: name\n    fields:\n        name: text\n        weight: number\n        note: text\n        twice: =weight * 2\n---\n# Log\n";

/// A repository whose table `log.md` has the rows of `files`, each a path with its text, and nothing else.
fn parted(files: &[(&str, &str)]) -> RepoFixture {
    let fixture = fixture();
    for (path, text) in [("log.md", LOG_NOTE)].iter().chain(files) {
        crate::models::commit_save(&fixture.repo, path, text.as_bytes(), "By hand").unwrap();
    }
    fixture
}

fn view_of(fixture: &RepoFixture, path: &str) -> View {
    read(&fixture.repo, path).unwrap().unwrap()
}

fn there(fixture: &RepoFixture, path: &str) -> bool {
    let head = fixture.repo.head().unwrap().peel_to_commit().unwrap().id();
    fixture.blob_at(head, path).is_some()
}

/// A CSV file one row short of being full, of rows named from `a0` on.
fn nearly_full(header: &str, end: &str) -> String {
    let mut text = format!("{header}{end}");
    let filler = "x".repeat(200);
    for count in 0.. {
        let row = format!("a{count},1,{filler}{end}");
        if text.len() + row.len() > rows::FULL {
            break;
        }
        text.push_str(&row);
    }
    text
}

#[test]
fn a_row_added_where_the_last_file_is_full_begins_the_next() {
    let first = nearly_full("\u{feff}name,weight,note,twice", "\r\n");
    let fixture = parted(&[("log.csv", &first)]);
    let filler = "y".repeat(300);
    make(&fixture, "log.md", &[add(&[("name", "b"), ("note", &filler)])]);
    // It was not full before, so that row is the last the file is given.
    let full = format!("{first}b,,{filler},\r\n");
    assert!(full.len() > rows::FULL);
    assert_eq!(text(&fixture, "log.csv"), full);
    assert!(!there(&fixture, "log.2.csv"));
    let one = view_of(&fixture, "log.md");
    let changed = make(&fixture, "log.md", &[add(&[("name", "c"), ("weight", "3")]), add(&[("name", "d")])]);
    // In the form of the file before it, but for the column that is worked out.
    assert_eq!(text(&fixture, "log.2.csv"), "\u{feff}name,weight,note\r\nc,3,\r\nd,,\r\n");
    assert_eq!(text(&fixture, "log.csv"), full);
    assert_eq!((changed.csv.as_str(), changed.version.as_str()), ("log.csv", version(&fixture, "log.csv").as_str()));
    for path in ["log.md", "log.csv", "log.2.csv"] {
        let view = view_of(&fixture, path);
        assert_eq!((view.csv.as_str(), view.rows.len()), ("log.csv", one.rows.len() + 2));
        assert_eq!(view.rows[one.rows.len()], ["c", "3", "", "6"]);
        assert_eq!(view.files, [("log.csv".to_owned(), one.rows.len()), ("log.2.csv".to_owned(), 2)]);
    }
}

#[test]
fn rows_added_together_go_on_from_file_to_file() {
    let fixture = parted(&[]);
    let filler = "z".repeat(1000);
    let rows: Vec<Change> = (0..600).map(|count| add(&[("name", &format!("r{count}")), ("note", &filler)])).collect();
    make(&fixture, "log.md", &rows);
    let view = view_of(&fixture, "log.md");
    assert_eq!(view.files.iter().map(|(path, _)| path.as_str()).collect::<Vec<_>>(), ["log.csv", "log.2.csv", "log.3.csv"]);
    assert_eq!(view.rows.iter().map(|row| row[0].clone()).collect::<Vec<_>>(), (0..600).map(|count| format!("r{count}")).collect::<Vec<_>>());
    for (path, _) in &view.files[..2] {
        let size = text(&fixture, path).len();
        assert!((rows::FULL + 1..rows::FULL + 1100).contains(&size), "{path} is {size} bytes");
    }
}

#[test]
fn a_change_writes_only_the_file_its_row_is_in() {
    let files = [("log.csv", "name,weight,note\na,1,\nb,2,\n"), ("log.2.csv", "name,weight,note\nc,3,\n"), ("log.3.csv", "name,weight,note\nd,4,\n")];
    let fixture = parted(&files);
    make(&fixture, "log.md", &[update(2, &[("weight", "30")])]);
    assert_eq!(text(&fixture, "log.csv"), files[0].1);
    assert_eq!(text(&fixture, "log.2.csv"), "name,weight,note\nc,30,\n");
    assert_eq!(text(&fixture, "log.3.csv"), files[2].1);
    // Emptied, a file keeps its place and its columns, and the last is given the next row.
    make(&fixture, "log.md", &[Change::Delete { row: 2 }, Change::Delete { row: 3 }]);
    assert_eq!(text(&fixture, "log.2.csv"), "name,weight,note\n");
    assert_eq!(text(&fixture, "log.3.csv"), "name,weight,note\n");
    assert_eq!(text(&fixture, "log.csv"), files[0].1);
    make(&fixture, "log.md", &[add(&[("name", "e")])]);
    assert_eq!(text(&fixture, "log.3.csv"), "name,weight,note\ne,,\n");
    assert_eq!(column_of(&view_of(&fixture, "log.md"), "name"), ["a", "b", "e"]);
}

#[test]
fn a_row_is_found_by_an_older_version_of_several_files() {
    let fixture = parted(&[("log.csv", "name,weight,note\na,1,\nb,2,\n")]);
    let alone = version(&fixture, "log.md");
    assert_eq!(alone, fixture.repo.revparse_single("HEAD:log.csv").unwrap().id().to_string());
    crate::models::commit_save(&fixture.repo, "log.2.csv", b"name,weight,note\nc,3,\nd,4,\n", "By hand").unwrap();
    let several = version(&fixture, "log.md");
    let added = add(&[("name", "e")]);
    commit(&fixture.repo, "log.md", &several, &[Change::Delete { row: 0 }, added.clone()], None).unwrap();
    // Each names a row of the version it was read in, counted over the files of that one.
    commit(&fixture.repo, "log.md", &several, &[update(3, &[("weight", "40")])], None).unwrap();
    commit(&fixture.repo, "log.md", &alone, &[update(1, &[("weight", "20")])], None).unwrap();
    assert_eq!(text(&fixture, "log.csv"), "name,weight,note\nb,20,\n");
    assert_eq!(text(&fixture, "log.2.csv"), "name,weight,note\nc,3,\nd,40,\ne,,\n");
    assert_eq!(refused(&fixture, "log.md", &several, &[update(0, &[("weight", "9")])]), CHANGED_SINCE);
    // Added again after its answer was lost.
    let again = commit(&fixture.repo, "log.md", &several, &[added], None).unwrap().unwrap();
    assert_eq!((again.commit, again.version), (None, version(&fixture, "log.md")));
    let tree = fixture.repo.head().unwrap().peel_to_tree().unwrap().id().to_string();
    assert!(refused(&fixture, "log.md", &tree, &[update(0, &[("weight", "9")])]).contains("is no version of log.csv"));
}

#[test]
fn files_are_read_by_the_names_of_their_columns() {
    let fixture = parted(&[
        ("log.csv", "weight,name\n1,a\n"),
        ("log.4.csv", "name,note,extra\nb,x,y\n"),
        // None of the table's: a file has one name.
        ("log.1.csv", "name\nc\n"),
        ("log.02.csv", "name\nd\n"),
        ("log.old.csv", "name\ne\n"),
    ]);
    let view = view_of(&fixture, "log.md");
    assert_eq!(view.columns.iter().map(|column| column.name.as_str()).collect::<Vec<_>>(), ["name", "weight", "note", "twice", "extra"]);
    assert_eq!(view.rows, [["a", "1", "", "2", ""], ["b", "", "x", "", "y"]]);
    assert_eq!(messages(&view), ["The schema has no field extra, which log.4.csv has, so it is read as text."]);
    // A column is added to the file of the row it is written in, and to no other.
    make(&fixture, "log.md", &[update(1, &[("weight", "2")]), add(&[("name", "f"), ("weight", "3")])]);
    assert_eq!(text(&fixture, "log.csv"), "weight,name\n1,a\n");
    assert_eq!(text(&fixture, "log.4.csv"), "name,note,extra,weight\nb,x,y,2\nf,,,3\n");
}

#[test]
fn a_table_without_its_first_file_is_the_same_table() {
    let fixture = parted(&[("log.2.csv", "name\na\n")]);
    crate::models::commit_save(&fixture.repo, "uses.md", b"---\ntable:\n    fields:\n        what: {type: relation, to: log.csv}\n---\n", "By hand").unwrap();
    make(&fixture, "log.md", &[add(&[("name", "b")])]);
    assert_eq!(text(&fixture, "log.2.csv"), "name\na\nb\n");
    assert!(!there(&fixture, "log.csv"));
    make(&fixture, "uses.md", &[add(&[("what", "a")])]);
    commit_rename_in_place(&fixture.repo, "log.md", "diary.md", None, false).unwrap().unwrap();
    assert_eq!(text(&fixture, "diary.2.csv"), "name\na\nb\n");
    assert_eq!(view_of(&fixture, "uses.md").columns[0].to.as_deref(), Some("diary.csv"));
    assert_eq!(messages(&view_of(&fixture, "uses.md")), Vec::<String>::new());
}

#[test]
fn a_file_that_does_not_read_refuses_the_table_by_its_name() {
    let fixture = parted(&[("log.csv", "name\na\n"), ("log.2.csv", "name,name\nb,c\n")]);
    let why = "log.2.csv cannot be read as a table: two columns are named \"name\".";
    assert_eq!(read(&fixture.repo, "log.md").unwrap_err().to_string(), why);
    assert_eq!(problems(&fixture.repo, &["log.md".to_owned()]).unwrap()[0].1[0].message, why);
}

#[test]
fn a_file_no_note_declares_is_a_table_alone() {
    let first = nearly_full("name,weight,note", "\n");
    let fixture = parted(&[("bare.csv", &first), ("bare.2.csv", "name\nz\n")]);
    let count = view_of(&fixture, "bare.csv").rows.len();
    let long = "y".repeat(400);
    make(&fixture, "bare.csv", &[add(&[("name", "b"), ("note", &long)]), add(&[("name", "c")])]);
    assert_eq!(view_of(&fixture, "bare.csv").rows.len(), count + 2);
    assert_eq!(text(&fixture, "bare.2.csv"), "name\nz\n");
    assert_eq!(column_of(&view_of(&fixture, "bare.2.csv"), "name"), ["z"]);
    assert!(!there(&fixture, "bare.3.csv"));
}

#[test]
fn a_file_beside_a_note_that_declares_a_table_is_that_tables() {
    let other = "---\ntable:\n    fields:\n        day: date\n---\n# Another\n";
    let first = nearly_full("name,weight,note", "\n");
    let fixture = fixture();
    for (path, text) in [("log.2.md", other), ("log.2.csv", "day\n2026-12-20\n"), ("log.md", LOG_NOTE), ("log.csv", &first), ("log.3.md", other)] {
        crate::models::commit_save(&fixture.repo, path, text.as_bytes(), "By hand").unwrap();
    }
    let count = view_of(&fixture, "log.md").rows.len();
    assert_eq!(view_of(&fixture, "log.2.csv").rows, [["2026-12-20"]]);
    // The next file passes over that one, and over one whose own table has no row yet.
    let long = "y".repeat(400);
    make(&fixture, "log.md", &[add(&[("name", "b"), ("note", &long)]), add(&[("name", "c")])]);
    assert_eq!(text(&fixture, "log.4.csv"), "name,weight,note\nc,,\n");
    assert_eq!(view_of(&fixture, "log.md").rows.len(), count + 2);
    // A note that says nothing of a table beside one of its files declares none.
    crate::models::commit_save(&fixture.repo, "log.4.md", b"# On the fourth\n", "By hand").unwrap();
    assert!(read(&fixture.repo, "log.4.md").unwrap().is_none());
    assert_eq!(view_of(&fixture, "log.4.csv").csv, "log.csv");
    // Nor may one come to declare one there, by any door: it would take the rows.
    let why = "log.4.csv holds rows of the table log.csv, so log.4.md cannot declare a table of its own";
    let saved = crate::models::commit_save(&fixture.repo, "log.4.md", other.as_bytes(), "Claim").unwrap_err();
    assert!(saved.downcast_ref::<crate::note_moves::Refused>().unwrap().0.contains(why), "{saved}");
    crate::models::commit_delete(&fixture.repo, "log.4.md", "Delete", None).unwrap();
    let (_, uploaded) = crate::models::commit_files(&fixture.repo, &[(b"log.4.md".to_vec(), other.as_bytes().to_vec())], None).unwrap();
    assert!(uploaded[0].reason().unwrap().contains(why));
    let renamed = commit_rename_in_place(&fixture.repo, "log.3.md", "log.4.md", None, true).unwrap_err();
    assert!(renamed.to_string().contains(why), "{renamed}");
    // What declared one before may be saved as ever, or so that it does not read, and be moved away.
    for text in [format!("{other}More.\n"), other.replace("day: date", "day: [date"), other.to_owned()] {
        crate::models::commit_save(&fixture.repo, "log.2.md", text.as_bytes(), "Edit").unwrap();
        assert_eq!(view_of(&fixture, "log.md").rows.len(), count + 2);
    }
    // But not cease to declare it, which would give its rows to the other.
    let why = "without that its rows would be taken for rows of log.csv";
    let saved = crate::models::commit_save(&fixture.repo, "log.2.md", b"# Another\n", "Mistake").unwrap_err();
    assert!(saved.downcast_ref::<crate::note_moves::Refused>().unwrap().0.contains(why), "{saved}");
    let deleted = crate::models::commit_delete(&fixture.repo, "log.2.md", "Delete", None).unwrap_err();
    assert!(deleted.downcast_ref::<crate::note_moves::Refused>().unwrap().0.contains(why), "{deleted}");
    // One without a row has none to give.
    crate::models::commit_delete(&fixture.repo, "log.3.md", "Delete", None).unwrap().unwrap();
    commit_rename_in_place(&fixture.repo, "log.2.md", "another.md", None, false).unwrap().unwrap();
    assert_eq!(view_of(&fixture, "another.md").rows, [["2026-12-20"]]);
    assert_eq!(view_of(&fixture, "log.md").rows.len(), count + 2);
}

#[test]
fn another_table_sees_one_table_by_one_name() {
    let fixture = parted(&[("log.csv", "name,weight,note\na,1,\n"), ("log.2.csv", "name,weight,note\nb,2,\n")]);
    let uses = "---\ntable:\n    fields:\n        what: {type: relation, to: log.csv}\n        weight: =what.weight\n---\n";
    crate::models::commit_save(&fixture.repo, "uses.md", uses.as_bytes(), "By hand").unwrap();
    crate::models::commit_save(&fixture.repo, "uses.csv", b"what\nb\n", "By hand").unwrap();
    crate::models::commit_save(&fixture.repo, "uses.2.csv", b"what\na\nb\n", "By hand").unwrap();
    crate::models::commit_save(&fixture.repo, "log.md", LOG_NOTE.replace("=weight * 2", "=count(\"uses.csv\")").as_bytes(), "By hand").unwrap();
    assert_eq!(view_of(&fixture, "uses.md").rows, [["b", "2"], ["a", "1"], ["b", "2"]]);
    assert_eq!(column_of(&view_of(&fixture, "log.md"), "twice"), ["1", "2"]);
    // A key names one row of all the files, and is renamed in whichever a row naming it is in.
    let now = version(&fixture, "log.md");
    assert_eq!(refused(&fixture, "log.md", &now, &[add(&[("name", "a")])]), "\"a\" is in log.csv already, and a key names one row.");
    assert!(refused(&fixture, "log.md", &now, &[Change::Delete { row: 1 }]).contains("is named by 2 rows of uses.csv"));
    let changed = make(&fixture, "log.md", &[update(1, &[("name", "c")])]);
    assert_eq!(changed.others, ["uses.csv"]);
    assert_eq!((text(&fixture, "uses.csv"), text(&fixture, "uses.2.csv")), ("what\nc\n".to_owned(), "what\na\nc\n".to_owned()));
    // By another of its files it is named nowhere.
    crate::models::commit_save(&fixture.repo, "uses.md", uses.replace("log.csv", "log.2.csv").as_bytes(), "By hand").unwrap();
    let said = messages(&view_of(&fixture, "uses.md"));
    assert_eq!(said, [
        "weight is not worked out: log.2.csv goes on with the rows of log.csv, which is what names them.",
        "The rows what names are not known: log.2.csv goes on with the rows of log.csv, which is what names them.",
    ]);
}

#[test]
fn a_table_moves_with_all_its_files() {
    let fixture = parted(&[("log.csv", "name\na\n"), ("log.2.csv", "name\nb\n"), ("log.3.csv", "name\nc\n"), ("other.4.csv", "name\nd\n")]);
    for path in ["log.csv", "log.2.csv"] {
        let alone = commit_rename_in_place(&fixture.repo, path, "x.csv", None, false).unwrap_err();
        assert_eq!(alone.to_string(), format!("{path} holds rows of the table log.md declares. Move or rename that note, and the rows go with it."));
    }
    // A file there would be read as the next of its rows.
    let taking = commit_rename_in_place(&fixture.repo, "log.md", "other.md", None, true).unwrap_err();
    assert_eq!(taking.to_string(), "other.4.csv is there already, and would be taken for the rows of the table log.md declares.");
    commit_note_move(&fixture.repo, "log.md", Destination::Into("kept"), None, false).unwrap().unwrap();
    assert_eq!(column_of(&view_of(&fixture, "kept/log.md"), "name"), ["a", "b", "c"]);
    for path in ["log.csv", "log.2.csv", "log.3.csv"] {
        assert!(!there(&fixture, path), "{path} is still there");
    }
}

#[test]
fn a_table_moves_to_no_place_where_a_note_would_take_one_of_its_files() {
    let other = "---\ntable:\n    fields:\n        day: date\n---\n# Another\n";
    // The one there has no row yet, so no file of its own is in the way.
    let fixture = parted(&[("log.csv", "name\na\n"), ("log.2.csv", "name\nb\n"), ("new.2.md", other), ("kept/log.2.md", other)]);
    let why = "log.2.md declares a table of its own, and would take the rows of log.2.csv for it.";
    for dry_run in [true, false] {
        let renamed = commit_rename_in_place(&fixture.repo, "log.md", "new.md", None, dry_run).unwrap_err();
        assert_eq!(renamed.to_string(), "new.2.md declares a table of its own, and would take the rows of log.2.csv for it.");
        let moved = commit_note_move(&fixture.repo, "log.md", Destination::Into("kept"), None, dry_run).unwrap_err();
        assert_eq!(moved.to_string(), format!("kept/{why}"));
    }
    // The note renamed is in nobody's way: a table named by a number may lose it, and take its files.
    for (path, text) in [("v.2.md", other), ("v.2.csv", "day\n2026-12-20\n"), ("v.2.2.csv", "day\n2026-12-21\n")] {
        crate::models::commit_save(&fixture.repo, path, text.as_bytes(), "By hand").unwrap();
    }
    commit_rename_in_place(&fixture.repo, "v.2.md", "v.md", None, false).unwrap().unwrap();
    assert_eq!(view_of(&fixture, "v.md").rows, [["2026-12-20"], ["2026-12-21"]]);
}

#[test]
fn a_file_renamed_to_a_note_takes_no_rows_of_another_table() {
    let other = "---\ntable:\n    fields:\n        name: text\n---\n# Another\n";
    let fixture = parted(&[("log.csv", "name\na\n"), ("log.2.csv", "name\nb\n"), ("draft.txt", other)]);
    let renamed = commit_rename_in_place(&fixture.repo, "draft.txt", "log.2.md", None, true).unwrap_err();
    assert!(renamed.to_string().starts_with("log.2.csv holds rows of the table log.csv, so log.2.md cannot declare a table of its own"), "{renamed}");
    commit_rename_in_place(&fixture.repo, "draft.txt", "log.3.md", None, false).unwrap().unwrap();
    assert_eq!(column_of(&view_of(&fixture, "log.md"), "name"), ["a", "b"]);
}

#[test]
fn a_note_and_its_rows_are_uploaded_together_in_either_order() {
    let other = "---\ntable:\n    fields:\n        name: text\n---\n# Another\n";
    let fixture = parted(&[("log.csv", "name\na\n")]);
    let file = |path: &str, text: &str| (path.as_bytes().to_vec(), text.as_bytes().to_vec());
    for files in [[file("log.2.csv", "name\nb\n"), file("log.2.md", other)], [file("log.3.md", other), file("log.3.csv", "name\nc\n")]] {
        let (_, uploaded) = crate::models::commit_files(&fixture.repo, &files, None).unwrap();
        assert_eq!(uploaded.iter().map(|outcome| outcome.reason()).collect::<Vec<_>>(), [None, None]);
    }
    assert_eq!(column_of(&view_of(&fixture, "log.md"), "name"), ["a"]);
    assert_eq!(column_of(&view_of(&fixture, "log.2.md"), "name"), ["b"]);
}

#[test]
fn the_version_of_one_file_is_not_the_tables() {
    let fixture = parted(&[("log.csv", "name,weight\na,1\n"), ("log.2.csv", "name,weight\nb,2\n")]);
    // `a` is no row of the second file, so it would be taken for one added since that version.
    let head = fixture.repo.head().unwrap().peel_to_tree().unwrap();
    let second = head.get_name("log.2.csv").unwrap().id().to_string();
    let why = format!("{second} is the version of log.2.csv alone, and not of the table log.csv: read the table again.");
    assert_eq!(refused(&fixture, "log.md", &second, &[add(&[("name", "a"), ("weight", "1")])]), why);
    // The first's is that of the table while it was all there was, and is still taken for it.
    let first = head.get_name("log.csv").unwrap().id().to_string();
    let made = commit(&fixture.repo, "log.md", &first, &[add(&[("name", "b"), ("weight", "2")])], None).unwrap().unwrap();
    assert_eq!(made.commit, None);
}

#[test]
fn a_reader_is_given_the_rows_it_does_not_hold() {
    let fixture = parted(&[("log.csv", "name,weight\na,1\nb,2\n"), ("log.2.csv", "name,weight\nc,3\n"), ("log.3.csv", "name\n")]);
    let ask = |holds: &[&str]| -> (serde_json::Value, String) {
        let partial = view_of(&fixture, "log.md").partial(&holds.iter().copied().collect()).unwrap();
        (serde_json::to_value(&partial).unwrap(), partial.version().unwrap())
    };
    let tags = |answer: &serde_json::Value| -> Vec<String> {
        answer["files"].as_array().unwrap().iter().map(|file| file["tag"].as_str().unwrap().to_owned()).collect()
    };
    let (whole, first) = ask(&[""]);
    assert!(whole.get("rows").is_none());
    assert_eq!(whole["version"], version(&fixture, "log.md"));
    assert_eq!(whole["columns"].as_array().unwrap().len(), 4);
    let files = whole["files"].as_array().unwrap();
    assert_eq!(files.iter().map(|file| (file["csv"].as_str().unwrap(), file["count"].as_u64().unwrap())).collect::<Vec<_>>(), [("log.csv", 2), ("log.2.csv", 1), ("log.3.csv", 0)]);
    assert_eq!(files[0]["rows"], serde_json::json!([["a", "1", "", "2"], ["b", "2", "", "4"]]));
    assert_eq!(files[2]["rows"], serde_json::json!([]));
    let held = tags(&whole);
    let holds: Vec<&str> = held.iter().map(String::as_str).collect();

    // Named the same whichever rows are given, so that one who holds all of them is told so.
    let (again, second) = ask(&holds);
    assert_eq!((second, tags(&again)), (first.clone(), held.clone()));
    assert!(again["files"].as_array().unwrap().iter().all(|file| file.get("rows").is_none()));

    make(&fixture, "log.md", &[update(2, &[("weight", "30")])]);
    let (changed, third) = ask(&holds);
    assert_ne!(third, first);
    let files = changed["files"].as_array().unwrap();
    assert_eq!(files.iter().map(|file| file.get("rows").is_some()).collect::<Vec<_>>(), [false, true, false]);
    assert_eq!(files[1]["rows"], serde_json::json!([["c", "30", "", "60"]]));

    // The schema changes what each row is shown as.
    crate::models::commit_save(&fixture.repo, "log.md", LOG_NOTE.replace("weight * 2", "weight * 3").as_bytes(), "By hand").unwrap();
    let (worked_out, _) = ask(&holds);
    assert_eq!(worked_out["files"][0]["rows"][1], serde_json::json!(["b", "2", "", "6"]));
}

#[test]
fn rows_another_table_changes_are_given_though_their_file_is_as_it_was() {
    let fixture = parted(&[("log.csv", "name\na\n"), ("log.2.csv", "name\nb\n"), ("uses.csv", "what,much\nb,1\n")]);
    let note = "---\ntable:\n    key: name\n    fields:\n        name: text\n        used: =sum(\"uses.csv\", much)\n    row_actions:\n        Again:\n            set: {name: =used + 1}\n---\n";
    crate::models::commit_save(&fixture.repo, "log.md", note.as_bytes(), "By hand").unwrap();
    crate::models::commit_save(&fixture.repo, "uses.md", b"---\ntable:\n    fields:\n        what: {type: relation, to: log.csv}\n        much: number\n---\n", "By hand").unwrap();
    let answer = |holds: &[&str]| serde_json::to_value(view_of(&fixture, "log.md").partial(&holds.iter().copied().collect()).unwrap()).unwrap();
    let whole = answer(&[]);
    assert_eq!((&whole["files"][1]["rows"], &whole["files"][1]["derived"]), (&serde_json::json!([["b", "1"]]), &serde_json::json!([["2"]])));
    let holds: Vec<&str> = whole["files"].as_array().unwrap().iter().map(|file| file["tag"].as_str().unwrap()).collect();
    make(&fixture, "uses.md", &[add(&[("what", "b"), ("much", "4")])]);
    let after = answer(&holds);
    assert_eq!(after["version"], whole["version"]);
    assert_eq!(after["files"][0].get("rows"), None);
    assert_eq!((&after["files"][1]["rows"], &after["files"][1]["derived"]), (&serde_json::json!([["b", "5"]]), &serde_json::json!([["6"]])));
}

#[test]
fn the_files_of_a_table_are_the_fixtures() {
    let cases: serde_json::Value = serde_json::from_str(include_str!("../../../fixtures/tables/files.json")).unwrap();
    let fixture = fixture();
    for (kind, text) in [("declaring", "---\ntable:\n    fields:\n        file: text\n---\n"), ("plain", "# A note\n")] {
        for path in cases[kind].as_array().unwrap() {
            crate::models::commit_save(&fixture.repo, path.as_str().unwrap(), text.as_bytes(), "By hand").unwrap();
        }
    }
    // Each file holds its own path, for the rows to say which files a table was read from.
    let files = cases["files"].as_object().unwrap();
    for path in files.keys() {
        crate::models::commit_save(&fixture.repo, path, format!("file\n{path}\n").as_bytes(), "By hand").unwrap();
    }
    for (path, note) in files {
        let view = view_of(&fixture, path);
        assert_eq!(view.note.as_deref(), note.as_str(), "{path}");
        let mut held = column_of(&view, "file");
        let mut beside: Vec<&String> = match note.as_str() {
            Some(_) => files.iter().filter(|(_, other)| *other == note).map(|(path, _)| path).collect(),
            None => vec![path],
        };
        held.sort();
        beside.sort();
        assert_eq!(held.iter().collect::<Vec<_>>(), beside, "{path}");
    }
}
