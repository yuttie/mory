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
    for (key, reads) in [("read", true), ("refused", false)] {
        for case in cases[key].as_sequence().unwrap() {
            let schema = schema_of("dir/note.md", Some(case)).unwrap();
            assert_eq!(schema.problems.is_empty(), reads, "{}: {:?}", serde_yaml::to_string(case).unwrap(), schema.problems);
        }
    }
}
