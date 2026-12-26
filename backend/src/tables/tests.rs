use super::*;
use crate::models::{commit_note_move, commit_rename_in_place};
use crate::note_moves::Destination;
use crate::tests::RepoFixture;

const FOOD_NOTE: &str = "---\ntable:\n    key: name\n    fields:\n        name: text\n        kcal: number\n        memo: note\n---\n# Food\n";
const FOOD: &str = "name,kcal,memo\negg,142,\n\"rice, white\",156,\nmilk,61,\n";
const MEALS_NOTE: &str = "---\ntable:\n    fields:\n        day: {type: date, required: true, default: =today}\n        slot: [breakfast, lunch]\n        food: {type: relation, to: food.csv, required: true}\n        amount: {type: number, default: 1}\n---\n# Meals\n";
const MEALS: &str = "day,slot,food,amount\n2026-12-20,lunch,egg,2\n2026-12-20,lunch,egg,2\n2026-12-21,,\"rice, white\",1.5\n";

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
            ("log/food.md", Some(FOOD_NOTE)),
            ("log/food.csv", Some(FOOD)),
            ("log/meals.md", Some(MEALS_NOTE)),
            ("log/meals.csv", Some(MEALS)),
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
    for path in ["log/meals.md", "log/meals.csv"] {
        let view = read(&fixture.repo, path).unwrap().unwrap();
        assert_eq!((view.note.as_deref(), view.csv.as_str(), view.title.as_deref()), (Some("log/meals.md"), "log/meals.csv", Some("Meals")));
        assert_eq!(view.columns[2].to.as_deref(), Some("log/food.csv"));
        assert_eq!(view.rows[2], ["2026-12-21", "", "rice, white", "1.5"]);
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
        "log/meals.csv",
        b"food,day,slot,extra\negg,2026-02-30,dinner,\nbread,,lunch,x,more\n",
        "By hand",
    ).unwrap();
    let view = read(&fixture.repo, "log/meals.csv").unwrap().unwrap();
    assert_eq!(view.columns.iter().map(|column| column.name.as_str()).collect::<Vec<_>>(), ["day", "slot", "food", "amount", "extra"]);
    assert_eq!(view.rows[0], ["2026-02-30", "dinner", "egg", "", ""]);
    assert_eq!(messages(&view), [
        "The row has 5 cells for 4 columns.",
        "\"2026-02-30\" is not a date as YYYY-MM-DD.",
        "day is empty.",
        "\"dinner\" is not one of breakfast, lunch.",
        "\"bread\" is no row of log/food.csv.",
        "The schema has no field extra, so it is read as text.",
    ]);
    let faulty = problems(&fixture.repo, &["log/meals.md".to_owned(), "log/food.md".to_owned()]).unwrap();
    assert_eq!(faulty.len(), 1);
    assert_eq!(faulty[0].2, 6);
}

#[test]
fn a_row_added_leaves_every_other_byte() {
    let fixture = fixture();
    let changed = make(&fixture, "log/meals.md", &[
        add(&[("day", "2026-12-22"), ("food", "rice, white"), ("slot", "")]),
        add(&[("day", "2026-12-22"), ("food", "milk"), ("amount", "0.5")]),
    ]);
    assert_eq!(text(&fixture, "log/meals.csv"), format!("{MEALS}2026-12-22,,\"rice, white\",1\n2026-12-22,,milk,0.5\n"));
    assert_eq!(changed.version, version(&fixture, "log/meals.csv"));
    let commit = fixture.repo.find_commit(changed.commit.unwrap()).unwrap();
    assert_eq!(commit.message().unwrap(), "Add 2 rows to log/meals.csv");
}

#[test]
fn a_default_is_worked_out_as_the_row_is_added() {
    let fixture = fixture();
    make(&fixture, "log/meals.md", &[add(&[("food", "egg")])]);
    let view = read(&fixture.repo, "log/meals.md").unwrap().unwrap();
    let today = chrono::Utc::now().with_timezone(&crate::urgency::local_zone()).format("%Y-%m-%d").to_string();
    // A run over midnight may add it a day before it asks.
    assert!(view.rows[3][0] == today || view.rows[3][0] < today);
    assert_eq!(view.rows[3][1..], ["", "egg", "1"]);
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
    let at = version(&fixture, "log/meals.csv");
    let egg = ("food", "egg");
    for (change, why) in [
        (add(&[("day", "")]), "day is required."),
        (add(&[("day", "2026-12-22")]), "food is required."),
        (add(&[egg, ("day", "22/12")]), "day: \"22/12\" is not a date"),
        (add(&[egg, ("slot", "tea")]), "slot: \"tea\" is not one of"),
        (add(&[egg, ("amount", "1e3")]), "amount: \"1e3\" is not a number"),
        (add(&[("food", "bread")]), "food: \"bread\" is no row of log/food.csv"),
        (add(&[egg, ("size", "1")]), "log/meals.csv has no column size"),
        (update(0, &[("food", "")]), "food is required."),
        (update(9, &[egg]), "There is no row 9."),
        (Change::Note { row: 0, column: "slot".to_owned() }, "no column slot of the type note"),
    ] {
        let said = refused(&fixture, "log/meals.csv", &at, &[change]);
        assert!(said.contains(why), "{said}");
    }
    assert_eq!(text(&fixture, "log/meals.csv"), MEALS);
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
    let read = version(&fixture, "log/food.csv");
    make(&fixture, "log/food.csv", &[update(0, &[("kcal", "150")]), add(&[("name", "tofu")])]);
    let egg = refused(&fixture, "log/food.csv", &read, &[update(0, &[("kcal", "1")])]);
    assert!(egg.contains("changed or deleted since"), "{egg}");
    let milk = [update(2, &[("kcal", "62")])];
    let made = commit(&fixture.repo, "log/food.csv", &read, &milk, None).unwrap().unwrap();
    assert!(made.commit.is_some());
    assert_eq!(text(&fixture, "log/food.csv"), "name,kcal,memo\negg,150,\n\"rice, white\",156,\nmilk,62,\ntofu,,\n");
    // Made again with the version it was made of, it finds the row as it left it.
    assert_eq!(commit(&fixture.repo, "log/food.csv", &read, &milk, None).unwrap().unwrap().commit, None);
}

#[test]
fn a_version_of_another_file_is_none_of_the_tables() {
    let fixture = fixture();
    // The row is there already, so over another file's version it would seem to be added since.
    let set = [add(&[("day", "2026-12-20"), ("slot", "lunch"), ("food", "egg"), ("amount", "2")])];
    let head = fixture.repo.head().unwrap().peel_to_tree().unwrap();
    for other in ["log/meals.md", "log/food.csv", "note.md"] {
        let version = head.get_path(std::path::Path::new(other)).unwrap().id().to_string();
        let said = refused(&fixture, "log/meals.csv", &version, &set);
        assert_eq!(said, format!("{version} is no version of log/meals.csv: read the table again."));
    }
    // One from before a column was added is.
    let read = version(&fixture, "log/meals.csv");
    crate::models::commit_save(&fixture.repo, "log/meals.csv", MEALS.replace("amount\n", "amount,extra\n").as_bytes(), "By hand").unwrap();
    commit(&fixture.repo, "log/meals.csv", &read, &set, None).unwrap().unwrap().commit.expect("added");
}

#[test]
fn one_of_two_rows_alike_is_changed_by_its_place_among_them() {
    let fixture = fixture();
    let read = version(&fixture, "log/meals.csv");
    make(&fixture, "log/meals.csv", &[add(&[("day", "2026-12-23"), ("food", "milk")])]);
    commit(&fixture.repo, "log/meals.csv", &read, &[update(1, &[("amount", "3")])], None).unwrap();
    assert!(text(&fixture, "log/meals.csv").starts_with("day,slot,food,amount\n2026-12-20,lunch,egg,2\n2026-12-20,lunch,egg,3\n"));
    // One of the two is gone from what was read, so which is meant is not known.
    let said = refused(&fixture, "log/meals.csv", &read, &[Change::Delete { row: 0 }]);
    assert!(said.contains("changed or deleted since"), "{said}");
}

#[test]
fn rows_like_one_added_since_are_added_beside_it() {
    let fixture = fixture();
    let read = version(&fixture, "log/meals.csv");
    let (egg, milk) = (add(&[("day", "2026-12-23"), ("food", "egg")]), add(&[("day", "2026-12-23"), ("food", "milk")]));
    make(&fixture, "log/meals.csv", &[egg.clone()]);
    let both = [egg.clone(), milk];
    let made = commit(&fixture.repo, "log/meals.csv", &read, &both, None).unwrap().unwrap();
    assert!(made.commit.is_some());
    let rows = format!("{MEALS}2026-12-23,,egg,1\n2026-12-23,,egg,1\n2026-12-23,,milk,1\n");
    assert_eq!(text(&fixture, "log/meals.csv"), rows);
    // Made again, all of them are there, and so are two alike.
    for again in [&both[..], &[egg.clone(), egg.clone()]] {
        assert_eq!(commit(&fixture.repo, "log/meals.csv", &read, again, None).unwrap().unwrap().commit, None);
    }
    commit(&fixture.repo, "log/meals.csv", &read, &[egg.clone(), egg.clone(), egg], None).unwrap().unwrap().commit.expect("three are more than were added");
}

#[test]
fn a_key_renamed_is_renamed_where_it_is_named() {
    let fixture = fixture();
    let changed = make(&fixture, "log/food.csv", &[update(1, &[("name", "rice")])]);
    assert_eq!(changed.others, ["log/meals.csv"]);
    assert_eq!(text(&fixture, "log/food.csv"), "name,kcal,memo\negg,142,\nrice,156,\nmilk,61,\n");
    assert!(text(&fixture, "log/meals.csv").ends_with("2026-12-21,,rice,1.5\n"));
}

#[test]
fn a_key_is_not_renamed_to_one_named_that_another_row_is_yet_to_leave() {
    let fixture = fixture();
    let at = version(&fixture, "log/food.csv");
    let (egg, rice) = (update(0, &[("name", "rice, white")]), update(1, &[("name", "rice")]));
    // The meals of egg and of rice would both read "rice, white" after the first of these.
    let said = refused(&fixture, "log/food.csv", &at, &[egg.clone(), rice.clone()]);
    assert_eq!(said, "\"rice, white\" is in log/food.csv already, and a key names one row.");
    make(&fixture, "log/food.csv", &[rice, egg]);
    assert_eq!(text(&fixture, "log/food.csv"), "name,kcal,memo\n\"rice, white\",142,\nrice,156,\nmilk,61,\n");
    assert_eq!(
        text(&fixture, "log/meals.csv"),
        "day,slot,food,amount\n2026-12-20,lunch,\"rice, white\",2\n2026-12-20,lunch,\"rice, white\",2\n2026-12-21,,rice,1.5\n",
    );
    // The same where the row itself goes on to another key, by one no meal names.
    let through = [update(1, &[("name", "milk")]), update(1, &[("name", "brown rice")])];
    let said = refused(&fixture, "log/food.csv", &version(&fixture, "log/food.csv"), &through);
    assert_eq!(said, "\"milk\" is in log/food.csv already, and a key names one row.");
    // Where no row names either, there is nothing to confuse.
    make(&fixture, "log/food.csv", &[add(&[("name", "tofu")])]);
    make(&fixture, "log/food.csv", &[update(2, &[("name", "tofu")]), update(3, &[("name", "milk")])]);
    assert!(text(&fixture, "log/food.csv").ends_with("rice,156,\ntofu,61,\nmilk,,\n"));
}

#[test]
fn a_key_renamed_is_renamed_through_a_table_it_is_the_key_of() {
    let fixture = fixture();
    let relation = |to: &str, key: &str| format!("---\ntable:\n    {key}fields:\n        food: {{type: relation, to: {to}}}\n---\n");
    for (path, content) in [
        ("log/stock.md", relation("food.csv", "key: food\n    ")),
        ("log/stock.csv", "food\negg\nmilk\n".to_owned()),
        ("log/orders.md", relation("stock.csv", "")),
        ("log/orders.csv", "food\nmilk\negg\n".to_owned()),
    ] {
        crate::models::commit_save(&fixture.repo, path, content.as_bytes(), "By hand").unwrap();
    }
    let changed = make(&fixture, "log/food.csv", &[update(0, &[("name", "eggs")])]);
    assert_eq!(changed.others, ["log/meals.csv", "log/orders.csv", "log/stock.csv"]);
    assert_eq!(text(&fixture, "log/orders.csv"), "food\nmilk\neggs\n");
    assert_eq!(messages(&read(&fixture.repo, "log/orders.md").unwrap().unwrap()), Vec::<String>::new());
}

#[test]
fn a_key_names_one_row_and_one_named_is_not_deleted() {
    let fixture = fixture();
    let at = version(&fixture, "log/food.csv");
    for change in [add(&[("name", "egg")]), update(2, &[("name", "egg")])] {
        let said = refused(&fixture, "log/food.csv", &at, &[change]);
        assert_eq!(said, "\"egg\" is in log/food.csv already, and a key names one row.");
    }
    let said = refused(&fixture, "log/food.csv", &at, &[Change::Delete { row: 0 }]);
    assert_eq!(said, "\"egg\" is named by 2 rows of log/meals.csv, so it was not deleted.");
    make(&fixture, "log/food.csv", &[Change::Delete { row: 2 }]);
    assert_eq!(text(&fixture, "log/food.csv"), "name,kcal,memo\negg,142,\n\"rice, white\",156,\n");
}

#[test]
fn a_key_is_kept_as_a_relation_can_name_it() {
    let fixture = fixture();
    // As the keyboard of a phone leaves a word it completed.
    make(&fixture, "log/food.csv", &[add(&[("name", "bread "), ("memo", "")])]);
    assert!(text(&fixture, "log/food.csv").ends_with("bread,,\n"));
    make(&fixture, "log/meals.csv", &[add(&[("day", "2026-12-22"), ("food", "bread ")])]);
    assert!(text(&fixture, "log/meals.csv").ends_with("2026-12-22,,bread,1\n"));

    crate::models::commit_save(&fixture.repo, "log/food.csv", b"name,kcal\nbread ,\n", "By hand").unwrap();
    let view = read(&fixture.repo, "log/food.csv").unwrap().unwrap();
    assert_eq!(messages(&view), ["\"bread \" has white space around it, which no relation is written with."]);
}

#[test]
fn a_change_that_says_what_is_there_writes_nothing() {
    let fixture = fixture();
    assert_eq!(make(&fixture, "log/food.csv", &[update(0, &[("kcal", "142")])]).commit, None);
}

#[test]
fn a_column_the_file_lacks_is_added_as_it_is_first_written() {
    let fixture = fixture();
    crate::models::commit_save(&fixture.repo, "log/food.csv", b"name\negg\nmilk\n", "By hand").unwrap();
    make(&fixture, "log/food.csv", &[update(1, &[("kcal", "61")])]);
    assert_eq!(text(&fixture, "log/food.csv"), "name,kcal\negg,\nmilk,61\n");

    // One each row must hold a value of is missed while the file has no column for it.
    crate::models::commit_save(&fixture.repo, "log/meals.csv", b"day,slot\n2026-12-20,lunch\n", "By hand").unwrap();
    let view = read(&fixture.repo, "log/meals.csv").unwrap().unwrap();
    assert_eq!(messages(&view), ["No row has a food, as the file has no column of that name."]);

    // What a row has beyond the columns is no value of the new one, nor lost to it.
    crate::models::commit_save(&fixture.repo, "log/food.csv", b"name\nrice, white\nmilk\n", "By hand").unwrap();
    make(&fixture, "log/food.csv", &[update(0, &[("kcal", "156")])]);
    assert_eq!(text(&fixture, "log/food.csv"), "name,kcal\nrice,156, white\nmilk,\n");
    let view = read(&fixture.repo, "log/food.csv").unwrap().unwrap();
    assert!(messages(&view).contains(&"The row has 3 cells for 2 columns.".to_owned()), "{:?}", messages(&view));
}

#[test]
fn a_row_is_given_a_note_named_by_its_key() {
    let fixture = fixture();
    let changed = make(&fixture, "log/food.csv", &[Change::Note { row: 1, column: "memo".to_owned() }]);
    assert_eq!(changed.notes, ["log/food/rice, white.md"]);
    let note = text(&fixture, "log/food/rice, white.md");
    assert!(note.starts_with("---\ncreated_at: ") && note.ends_with("---\n\n# rice, white\n"), "{note}");
    assert!(text(&fixture, "log/food.csv").contains("\"rice, white\",156,\"/log/food/rice, white.md\"\n"));
    assert_eq!(messages(&read(&fixture.repo, "log/food.csv").unwrap().unwrap()), Vec::<String>::new());
}

#[test]
fn a_note_for_a_row_takes_no_file_away() {
    let fixture = fixture();
    crate::models::commit_save(&fixture.repo, "log/food", b"A file\n", "By hand").unwrap();
    let change = Change::Note { row: 0, column: "memo".to_owned() };
    let error = commit(&fixture.repo, "log/food.csv", &version(&fixture, "log/food.csv"), &[change], None).unwrap_err();
    assert!(error.to_string().contains("log/food is a file"), "{error}");
    assert_eq!(text(&fixture, "log/food"), "A file\n");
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
    by_hand(&note, FOOD_NOTE);
    let said = refused(&fixture, &note, "absent", &[add(&[("name", "egg")])]);
    assert!(said.contains(&csv) && said.contains("read as a task"), "{said}");

    // One put there by hand is still a table, but its rows are given no note there.
    by_hand(&csv, FOOD);
    let said = refused(&fixture, &csv, &version(&fixture, &csv), &[Change::Note { row: 0, column: "memo".to_owned() }]);
    assert!(said.contains("egg.md"), "{said}");
    make(&fixture, &csv, &[update(0, &[("kcal", "150")])]);
}

#[test]
fn a_table_moves_with_its_note_and_is_still_named() {
    let fixture = fixture();
    make(&fixture, "log/food.csv", &[Change::Note { row: 0, column: "memo".to_owned() }]);
    let renamed = commit_rename_in_place(&fixture.repo, "log/food.md", "foods.md", None, false).unwrap().unwrap();
    assert!(renamed.renames.contains(&("log/food.csv".to_owned(), "log/foods.csv".to_owned())));
    assert!(text(&fixture, "log/meals.md").contains("to: foods.csv"), "{}", text(&fixture, "log/meals.md"));
    assert!(text(&fixture, "log/foods.csv").contains("egg,142,/log/foods/egg.md\n"));

    commit_note_move(&fixture.repo, "log/foods.md", Destination::Into("base"), None, false).unwrap().unwrap();
    assert!(text(&fixture, "log/meals.md").contains("to: /base/foods.csv"), "{}", text(&fixture, "log/meals.md"));
    commit_note_move(&fixture.repo, "log/meals.md", Destination::Into(""), None, false).unwrap().unwrap();
    for path in ["base/foods.md", "meals.md"] {
        assert_eq!(messages(&read(&fixture.repo, path).unwrap().unwrap()), Vec::<String>::new(), "{path}");
    }

    // A note a row names, moved by itself, is still named too.
    commit_note_move(&fixture.repo, "base/foods/egg.md", Destination::Into(""), None, false).unwrap().unwrap();
    assert!(text(&fixture, "base/foods.csv").contains("egg,142,/egg.md\n"));

    let alone = commit_rename_in_place(&fixture.repo, "meals.csv", "food.csv", None, true).unwrap_err();
    assert!(alone.to_string().contains("Move or rename that note"), "{alone}");
    let extension = commit_rename_in_place(&fixture.repo, "meals.md", "meals.txt", None, true).unwrap_err();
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
    let schema = |to: &str| MEALS_NOTE.replace("to: food.csv", &format!("to: {to}"));
    let mut from = "food.md";
    for (name, to) in [
        ("the \"best\".md", r#""the \"best\".csv""#),
        ("Tom's.md", r#""Tom's.csv""#),
        ("food.md", "food.csv"),
    ] {
        commit_rename_in_place(&fixture.repo, &format!("log/{from}"), name, None, false).unwrap().unwrap();
        assert_eq!(text(&fixture, "log/meals.md"), schema(to));
        from = name;
    }
    // As YAML spells one in single quotes, by hand.
    commit_rename_in_place(&fixture.repo, "log/food.md", "Tom's.md", None, false).unwrap().unwrap();
    crate::models::commit_save(&fixture.repo, "log/meals.md", schema("'Tom''s.csv'").as_bytes(), "By hand").unwrap();
    commit_rename_in_place(&fixture.repo, "log/Tom's.md", "food.md", None, false).unwrap().unwrap();
    assert!(text(&fixture, "log/meals.md").contains("to: food.csv,"));
}

#[test]
fn a_cell_that_names_no_note_is_left_as_its_table_moves() {
    let fixture = fixture();
    let rows = b"name,kcal,memo\negg,142,with soy sauce\nmilk,61,../note.md\n";
    crate::models::commit_save(&fixture.repo, "log/food.csv", rows, "By hand").unwrap();
    commit_note_move(&fixture.repo, "log/food.md", Destination::Into("base/of"), None, false).unwrap().unwrap();
    assert_eq!(text(&fixture, "base/of/food.csv"), "name,kcal,memo\negg,142,with soy sauce\nmilk,61,/note.md\n");
}

#[test]
fn a_table_without_a_row_yet_follows_and_is_followed() {
    let fixture = fixture();
    let relation = |to: &str| format!("---\ntable:\n    fields:\n        2026: {{type: relation, to: {to}}}\n---\n");
    crate::models::commit_save(&fixture.repo, "log/plan.md", relation("food.csv").as_bytes(), "Declare").unwrap();
    crate::models::commit_save(&fixture.repo, "uses.md", relation("new.csv").as_bytes(), "Declare").unwrap();
    // The one named moves, then the one naming it, and then one that has no row itself.
    commit_rename_in_place(&fixture.repo, "log/food.md", "foods.md", None, false).unwrap().unwrap();
    assert!(text(&fixture, "log/plan.md").contains("to: foods.csv"), "{}", text(&fixture, "log/plan.md"));
    commit_note_move(&fixture.repo, "log/plan.md", Destination::Into(""), None, false).unwrap().unwrap();
    assert!(text(&fixture, "plan.md").contains("to: log/foods.csv"), "{}", text(&fixture, "plan.md"));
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
    crate::models::commit_save(&fixture.repo, "log/food.csv", b"name,name\negg,1\n", "By hand").unwrap();
    let error = read(&fixture.repo, "log/food.md").unwrap_err();
    assert!(error.to_string().contains("two columns are named \"name\""), "{error}");
    let meals = messages(&read(&fixture.repo, "log/meals.md").unwrap().unwrap());
    assert_eq!(meals.len(), 1);
    assert!(meals[0].contains("two columns are named"), "{meals:?}");
}

#[test]
fn a_table_whose_note_does_not_read_is_neither_changed_nor_left_behind() {
    let fixture = fixture();
    let broken = FOOD_NOTE.replace("name: text", "name: text: x");
    crate::models::commit_save(&fixture.repo, "log/food.md", broken.as_bytes(), "By hand").unwrap();
    let view = read(&fixture.repo, "log/food.csv").unwrap().unwrap();
    assert_eq!((view.note.as_deref(), view.suggestion, view.rows.len()), (Some("log/food.md"), None, 3));
    assert_eq!(view.problem_count, 1);
    assert!(view.problems[0].message.contains("does not read"), "{:?}", view.problems);
    // Its key is not known, so neither is what names the row.
    let said = refused(&fixture, "log/food.csv", &view.version, &[Change::Delete { row: 0 }]);
    assert!(said.ends_with("Mend it first."), "{said}");
    commit_rename_in_place(&fixture.repo, "log/food.md", "foods.md", None, false).unwrap().unwrap();
    assert_eq!(text(&fixture, "log/foods.csv"), FOOD);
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

const EXERCISE_NOTE: &str = "---\ntable:\n    key: name\n    fields:\n        name: text\n        muscle: [chest, back]\n        best: =max(\"sets.csv\", weight)\n        total: { formula: '=sum(\"sets.csv\", volume)', unit: kg, decimals: 1 }\n        sets: =count(\"sets.csv\")\n        last: =max(\"sets.csv\", day)\n    row_actions:\n        Do it: { into: sets.csv, set: { day: =today, exercise: =name, set: 1, weight: =best }, edit: [weight, reps] }\n---\n# Exercises\n";
const EXERCISES: &str = "name,muscle\nfly,chest\nrow,back\npress,chest\n";
const SETS_NOTE: &str = "---\ntable:\n    fields:\n        day: date\n        exercise: { type: relation, to: exercise.csv }\n        set: integer\n        weight: number\n        reps: integer\n        one side: checkbox\n        memo: note\n        volume: =weight * reps * (1 + `one side`)\n        muscle: =exercise.muscle\n    views:\n        daily: { group: day, sum: volume }\n    actions:\n        Begin: { set: { day: =today, set: 1 }, edit: [exercise] }\n    row_actions:\n        Next set: { set: { day: =day, exercise: =exercise, set: =set + 1, weight: =weight, reps: =reps }, edit: [weight, reps] }\n        Next exercise: { set: { day: =day, set: 1 } }\n---\n# Sets\n";
const SETS: &str = "day,exercise,set,weight,reps,one side,memo\n2026-12-20,fly,1,45,10,,/note.md\n2026-12-20,fly,2,47.5,8,false,\n2026-12-21,row,1,20,12,true,\n2026-12-22,fly,1,,5,,\n";

fn training() -> RepoFixture {
    let fixture = fixture();
    for (path, text) in [("gym/exercise.md", EXERCISE_NOTE), ("gym/exercise.csv", EXERCISES), ("gym/sets.md", SETS_NOTE), ("gym/sets.csv", SETS)] {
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
    let fixture = training();
    let sets = read(&fixture.repo, "gym/sets.md").unwrap().unwrap();
    assert_eq!(messages(&sets), Vec::<String>::new());
    // Nothing recorded comes to nothing, rather than to 0.
    assert_eq!(column_of(&sets, "volume"), ["450", "380", "480", ""]);
    assert_eq!(column_of(&sets, "muscle"), ["chest", "chest", "back", "chest"]);
    assert_eq!(sets.columns.iter().find(|column| column.name == "muscle").unwrap().kind, Kind::Choice);

    let exercises = read(&fixture.repo, "gym/exercise.csv").unwrap().unwrap();
    assert_eq!(messages(&exercises), Vec::<String>::new());
    assert_eq!(column_of(&exercises, "best"), ["47.5", "20", ""]);
    assert_eq!(column_of(&exercises, "total"), ["830", "480", "0"]);
    assert_eq!(column_of(&exercises, "sets"), ["3", "1", "0"]);
    assert_eq!(column_of(&exercises, "last"), ["2026-12-22", "2026-12-21", ""]);
    let last = exercises.columns.iter().find(|column| column.name == "last").unwrap();
    assert_eq!((last.kind, last.formula.as_deref()), (Kind::Date, Some("=max(\"sets.csv\", day)")));
}

#[test]
fn a_formula_that_cannot_be_worked_out_says_why_and_costs_nothing_else() {
    let fixture = training();
    let with = |fields: &str| {
        let note = format!("---\ntable:\n    key: name\n    fields:\n        name: text\n        kcal: number\n        food: {{ type: relation, to: log/food.csv }}\n        {fields}\n---\n");
        crate::models::commit_save(&fixture.repo, "t.md", note.as_bytes(), "Add").unwrap();
        crate::models::commit_save(&fixture.repo, "t.csv", b"name,kcal,food\na,0,egg\n", "Add").unwrap_or(fixture.repo.head().unwrap().target().unwrap());
        let view = read(&fixture.repo, "t.md").unwrap().unwrap();
        assert_eq!(view.rows[0][..2], ["a", "0"]);
        (messages(&view), view.rows[0][3..].to_vec())
    };
    assert_eq!(with("x: =name * 2"), (vec!["x is not worked out: name holds no number.".to_owned()], vec![String::new()]));
    assert_eq!(with("x: =kcal.name"), (vec!["x is not worked out: kcal of t.csv is no relation, so nothing follows it.".to_owned()], vec![String::new()]));
    assert_eq!(with("x: =food.fat"), (vec!["x is not worked out: log/food.csv has no column fat.".to_owned()], vec![String::new()]));
    assert_eq!(with("x: =count(\"log/food.csv\")"), (vec!["x is not worked out: no relation of log/food.csv names a row of t.csv.".to_owned()], vec![String::new()]));
    let (messages, _) = with("x: =y + 1\n        y: =x + 1");
    assert_eq!(messages, ["x is not worked out: x of t.csv is worked out from itself.", "y is not worked out: x of t.csv is worked out from itself."]);
    // Neither is an error of the schema: the row is.
    assert_eq!(with("x: =1 / kcal"), (vec![], vec![String::new()]));
    assert_eq!(with("x: =food.kcal + 1"), (vec![], vec!["143".to_owned()]));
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
    let fixture = training();
    let refusal = refused(&fixture, "gym/sets.csv", &version(&fixture, "gym/sets.csv"), &[update(0, &[("volume", "1")])]);
    assert_eq!(refusal, "volume is worked out by its formula, so nothing is written there.");
    make(&fixture, "gym/sets.csv", &[add(&[("exercise", "fly"), ("reps", "3")])]);
    assert!(text(&fixture, "gym/sets.csv").starts_with("day,exercise,set,weight,reps,one side,memo\n"));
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
    let fixture = training();
    let act = |path: &str, action: &str, row: Option<usize>, given: &[(&str, &str)]| {
        super::act(&fixture.repo, path, Versions { own: &version(&fixture, path), into: Some(&version(&fixture, "gym/sets.md")) }, action, row, &values(given), None)
    };
    act("gym/sets.md", "Next set", Some(0), &[("reps", "9")]).unwrap().unwrap();
    // Nothing of the note about the row, which it does not set.
    assert!(text(&fixture, "gym/sets.csv").ends_with("\n2026-12-20,fly,2,45,9,,\n"));
    act("gym/sets.md", "Next exercise", Some(1), &[("exercise", "row")]).unwrap().unwrap();
    assert!(text(&fixture, "gym/sets.csv").ends_with("\n2026-12-20,row,1,,,,\n"));

    let today = at_present("=today");
    let changed = act("gym/exercise.md", "Do it", Some(2), &[("weight", "60")]).unwrap().unwrap();
    assert_eq!(changed.csv, "gym/sets.csv");
    assert!(text(&fixture, "gym/sets.csv").ends_with(&format!("\n{today},press,1,60,,,\n")));
    act("gym/sets.md", "Begin", None, &[("exercise", "fly")]).unwrap().unwrap();
    assert!(text(&fixture, "gym/sets.csv").ends_with(&format!("\n{today},fly,1,,,,\n")));

    let why = |result: Result<Option<Changed>>| result.unwrap_err().to_string();
    assert_eq!(why(act("gym/sets.md", "Next set", None, &[])), "gym/sets.md has no action Next set. The ones taken with no row: Begin.");
    assert_eq!(why(act("gym/sets.md", "Next set", Some(99), &[])), "There is no row 99.");
    let stale = super::act(&fixture.repo, "gym/sets.md", Versions { own: "0", into: None }, "Begin", None, &values(&[]), None);
    assert!(why(stale).starts_with("The table is no longer at 0"));

    // A version names the table however it is spelt, as it does for the rows a tool adds itself.
    let spellings: [fn(String) -> String; 3] = [|id| format!("W/\"{id}\""), |id| id.to_uppercase(), |id| format!(" \"{id}\" ")];
    for spelt in spellings {
        let named = spelt(version(&fixture, "gym/sets.md"));
        assert!(super::act(&fixture.repo, "gym/sets.md", Versions { own: &named, into: None }, "Begin", None, &values(&[]), None).is_ok(), "{named}");
    }
    let blank = super::act(&fixture.repo, "gym/sets.md", Versions { own: " ", into: None }, "Begin", None, &values(&[]), None);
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
    let fixture = training();
    let own = version(&fixture, "gym/exercise.md");
    let act = |into: Option<&str>| super::act(&fixture.repo, "gym/exercise.md", Versions { own: &own, into }, "Do it", Some(2), &values(&[]), None);
    let rows = || text(&fixture, "gym/sets.csv").lines().count();
    let before = rows();
    let read = version(&fixture, "gym/sets.md");
    let added = act(Some(&read)).unwrap().unwrap();
    let again = act(Some(&read)).unwrap().unwrap();
    assert_eq!((again.commit, again.version, rows()), (None, added.version.clone(), before + 1));
    // Asked for of the table as the first left it, it is a second one.
    assert!(act(Some(&added.version)).unwrap().unwrap().commit.is_some());
    assert_eq!(rows(), before + 2);
    let unnamed = act(None).unwrap_err().to_string();
    assert_eq!(unnamed, "Do it adds a row to gym/sets.csv, so name that table's version too, as into_version. read_table gives it.");
    assert_eq!(rows(), before + 2);
}

#[test]
fn an_action_begins_a_row_from_the_defaults_but_for_what_it_sets() {
    let fixture = fixture();
    let note = "---\ntable:\n    fields:\n        day: { type: date, default: =today }\n        food: text\n        amount: { type: number, default: 1 }\n        as noted: =amount\n    \
        actions:\n        Plain:\n    row_actions:\n        Plain: {}\n        Shown: { edit: [food] }\n        Same day: { set: { day: =day } }\n        \
        Again: { set: { food: =food, amount: =amount } }\n        Twice: { set: { food: =food, amount: =amount * 2 } }\n        Noted: { set: { food: '=`as noted`' } }\n---\n";
    for (path, text) in [("t.md", note), ("t.csv", "day,food,amount\n2026-12-20,egg,3.50\n2026-12-21,rice,\n")] {
        crate::models::commit_save(&fixture.repo, path, text.as_bytes(), "Add").unwrap();
    }
    let today = at_present("=today");
    for (action, row, begun) in [
        ("Plain", None, format!("{today},,1")),
        ("Plain", Some(0), format!("{today},,1")),
        ("Shown", Some(0), format!("{today},,1")),
        ("Same day", Some(0), "2026-12-20,,1".to_owned()),
        ("Again", Some(0), format!("{today},egg,3.50")),
        // A cell with nothing in it is what the row holds too, rather than the default.
        ("Again", Some(1), format!("{today},rice,")),
        ("Twice", Some(0), format!("{today},egg,7")),
        ("Noted", Some(0), format!("{today},3.5,1")),
    ] {
        super::act(&fixture.repo, "t.md", Versions { own: &version(&fixture, "t.md"), into: None }, action, row, &values(&[]), None).unwrap().unwrap();
        assert_eq!(text(&fixture, "t.csv").lines().last().unwrap(), begun, "{action} of {row:?}");
    }
}

#[test]
fn an_action_into_a_table_that_cannot_take_it_is_left_out() {
    let fixture = training();
    for (action, why) in [
        ("{ into: none.csv }", ""),
        ("{ into: none.csv, set: { a: 1 } }", "The row action X is not read: there is no table at none.csv."),
        ("{ into: gym/sets.csv, set: { a: 1 } }", "The row action X is not read: gym/sets.csv has no column a."),
        ("{ into: gym/sets.csv, set: { set: one } }", "The row action X is not read: set does not take \"one\"."),
        ("{ into: gym/sets.csv, edit: [volume] }", "The row action X is not read: gym/sets.csv has no column volume to write."),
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
    let fixture = training();
    commit_rename_in_place(&fixture.repo, "gym/sets.md", "all sets.md", None, false).unwrap();
    let note = text(&fixture, "gym/exercise.md");
    assert_eq!(note[note.find("table:").unwrap()..], EXERCISE_NOTE.replace("\"sets.csv\"", "\"all sets.csv\"").replace("into: sets.csv", "into: \"all sets.csv\"")["---\n".len()..]);
    let view = read(&fixture.repo, "gym/exercise.md").unwrap().unwrap();
    assert_eq!(messages(&view), Vec::<String>::new());
    assert_eq!(column_of(&view, "sets"), ["3", "1", "0"]);

    // The one that names it moved: the link is then written from there.
    commit_note_move(&fixture.repo, "gym/exercise.md", Destination::Into(""), None, false).unwrap();
    let view = read(&fixture.repo, "exercise.md").unwrap().unwrap();
    assert_eq!(messages(&view), Vec::<String>::new());
    assert!(text(&fixture, "exercise.md").contains("=max(\"gym/all sets.csv\", weight)"));
    assert_eq!(column_of(&view, "best"), ["47.5", "20", ""]);
}

#[test]
fn a_formula_follows_a_table_to_a_name_with_a_quote_in_it() {
    for (to, linked) in [("Bob's sets.md", "\"Bob's sets.csv\""), ("5\" sets.md", "'5\" sets.csv'")] {
        let fixture = training();
        let formulas = EXERCISE_NOTE.replace("=count(\"sets.csv\")", "=count('sets.csv')");
        crate::models::commit_save(&fixture.repo, "gym/exercise.md", formulas.as_bytes(), "Change").unwrap();
        commit_rename_in_place(&fixture.repo, "gym/sets.md", to, None, false).unwrap();
        assert!(text(&fixture, "gym/exercise.md").contains(&format!("        sets: =count({linked})\n")));
        let view = read(&fixture.repo, "gym/exercise.md").unwrap().unwrap();
        assert_eq!(messages(&view), Vec::<String>::new());
        assert_eq!(column_of(&view, "total"), ["830", "480", "0"]);
    }
}

#[test]
fn a_formula_that_cannot_be_edited_in_place_keeps_no_other_from_following() {
    let fixture = training();
    let note = "---\ntable:\n    key: name\n    fields:\n        name: text\n        best: >-\n            =max(\"sets.csv\",\n            weight)\n        \
        sets: =count(\"sets.csv\")\n        last: { type: relation, to: sets.csv }\n---\n# Exercises\n";
    crate::models::commit_save(&fixture.repo, "gym/exercise.md", note.as_bytes(), "Change").unwrap();
    commit_rename_in_place(&fixture.repo, "gym/sets.md", "all.md", None, false).unwrap();
    let followed = note.replace("count(\"sets.csv\")", "count(\"all.csv\")").replace("to: sets.csv", "to: all.csv");
    assert!(text(&fixture, "gym/exercise.md").ends_with(&followed["---\n".len()..]));
}

#[test]
fn a_view_by_a_formula_that_holds_no_day_is_said_not_to_be_read() {
    let fixture = training();
    let note = SETS_NOTE.replace("{ group: day, sum: volume }", "{ where: { volume: last 10d } }\n        lately: { where: { last: last 10d } }")
        .replace("        volume: =", "        last: =exercise.last\n        volume: =");
    crate::models::commit_save(&fixture.repo, "gym/sets.md", note.as_bytes(), "Change").unwrap();
    let view = read(&fixture.repo, "gym/sets.md").unwrap().unwrap();
    assert_eq!(messages(&view), ["The view daily is not read: volume holds no day to look back to."]);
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
