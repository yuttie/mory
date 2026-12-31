//! What a row is found by in the search of the notes: the columns a schema names under `search`, and
//! what each row of its CSV files holds there. A table that names none keeps its rows to itself, as
//! most hold records that would only be in the way of the notes: a year of purchases.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::Result;
use git2::{Index, Oid, Repository, Tree};
use serde::{Deserialize, Serialize};
use serde_yaml::Value;

use super::{file_path, head, numbered, says_table, scalar, Column, Files, Kind, Schema, SEPARATOR};
use crate::csv::Csv;

/// Where a row is that a search found, and what it is opened by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// The note of its table.
    pub table: String,
    /// Which of the table's files it is in: 1 for `item.csv`, and 2 for `item.2.csv`.
    pub file: u32,
    /// Its place among the rows of that file, counted from 0.
    pub place: usize,
    /// What it is named by, in a table with a `key`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The address it holds, in the first of its columns of that type that is not empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// A row as the search reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Searched {
    /// The CSV file it is in.
    pub path: String,
    pub place: Place,
    /// What it holds in the first column under `search` that is not empty, by which it is listed.
    pub name: String,
    /// What it holds in the others.
    pub texts: Vec<String>,
}

/// Reads `search` under `table`, into `schema`, whose columns are read already. A column that is
/// none to search in is said to be, and the others are searched all the same.
pub(super) fn read(table: &Value, schema: &mut Schema) {
    let named = match table.get("search") {
        None | Some(Value::Null) => return,
        Some(Value::Sequence(names)) if names.is_empty() => {
            schema.problems.push("search is an empty list: leave it out for rows no search is to find.".to_owned());
            return;
        },
        Some(Value::Sequence(names)) => names.iter().map(scalar).collect::<Option<Vec<_>>>(),
        Some(name) => scalar(name).map(|name| vec![name]),
    };
    let Some(named) = named else {
        schema.problems.push("search names no columns: list those a row is found by.".to_owned());
        return;
    };
    for name in named {
        let why = match schema.columns.iter().find(|column| column.name == name) {
            None => Some("which is no field of the table".to_owned()),
            Some(column) => why_not(column),
        };
        match why {
            Some(why) => schema.problems.push(format!("search names {name}, {why}.")),
            None if schema.search.contains(&name) => {},
            None => schema.search.push(name),
        }
    }
}

/// Why no row is to be found by what a column holds.
fn why_not(column: &Column) -> Option<String> {
    if column.formula.is_some() {
        return Some("which is worked out: it may change with a row of another table, where a row is found by what it records".to_owned());
    }
    match column.kind {
        Kind::Note => Some("a note, which is found by itself".to_owned()),
        Kind::Image => Some("an image, of which there is no more than the path to find".to_owned()),
        Kind::Checkbox => Some("a checkbox, which holds no words to find".to_owned()),
        _ => None,
    }
}

/// The rows a search finds as `commit` holds them, in the order of their files: of the files at
/// `only`, or of every one where it is `None`.
///
/// A file that does not read has none. Those of the others are found, though its table is not shown
/// until it does: the table says why, as the health page does.
pub fn rows(repo: &Repository, commit: Oid, only: Option<&HashSet<String>>) -> Result<Vec<Searched>> {
    if only.is_some_and(|only| !only.iter().any(|path| path.ends_with(".csv"))) {
        return Ok(Vec::new());
    }
    let mut index = Index::new()?;
    index.read_tree(&repo.find_commit(commit)?.tree()?)?;
    let files = Files::new(repo, &index);
    let mut found = Vec::new();
    for note in files.tables().into_iter().filter(|note| !note.starts_with(".mory/")) {
        let Some(stem) = note.strip_suffix(".md") else {
            continue;
        };
        let wanted: Vec<(u32, String)> = files.numbers(stem)
            .into_iter()
            .map(|number| (number, file_path(stem, number)))
            .filter(|(_, path)| only.is_none_or(|only| only.contains(path)))
            .collect();
        // Most notes beside a CSV file say no more of it than that.
        let may_search = files.blobs.get(&note).is_some_and(|oid| repo.find_blob(*oid).is_ok_and(|blob| says_table(blob.content())));
        if wanted.is_empty() || !may_search || files.continued(&file_path(stem, 1)).is_some() {
            continue;
        }
        let Some(schema) = files.schema(&note).0.filter(|schema| !schema.search.is_empty()) else {
            continue;
        };
        for (number, path) in wanted {
            let csv = files.text(&path).and_then(|text| Csv::parse(&text.ok()?).ok());
            found.extend(csv.iter().flat_map(|csv| rows_of(&schema, &note, number, &path, csv)));
        }
    }
    Ok(found)
}

fn rows_of(schema: &Schema, note: &str, number: u32, path: &str, csv: &Csv) -> Vec<Searched> {
    let at = |name: &str| csv.header.values().iter().position(|known| known == name);
    let searched: Vec<(usize, Kind)> = schema.search
        .iter()
        .filter_map(|name| Some((at(name)?, schema.columns.iter().find(|column| column.name == *name)?.kind)))
        .collect();
    let key = schema.key.as_deref().and_then(at);
    let urls: Vec<usize> = schema.columns.iter().filter(|column| column.kind == Kind::Url).filter_map(|column| at(&column.name)).collect();
    csv.records
        .iter()
        .enumerate()
        .filter_map(|(place, record)| {
            let held = |at: usize| Some(record.get(at)).filter(|text| !text.trim().is_empty());
            let mut texts = searched.iter().filter_map(|(at, kind)| {
                let text = held(*at)?;
                Some(if *kind == Kind::Choices { text.split(SEPARATOR).collect::<Vec<_>>().join(", ") } else { text.to_owned() })
            });
            Some(Searched {
                path: path.to_owned(),
                name: texts.next()?,
                texts: texts.collect(),
                place: Place {
                    table: note.to_owned(),
                    file: number,
                    place,
                    key: key.and_then(held).map(str::to_owned),
                    url: urls.iter().find_map(|at| held(*at)).map(str::to_owned),
                },
            })
        })
        .collect()
}

/// The notes that say whether a CSV file is their table's: that of its own name, and for one named
/// `item.2.csv` that of the file before the number.
pub fn notes_beside(path: &str) -> impl Iterator<Item = String> + use<> {
    let own = path.strip_suffix(".csv").map(|stem| format!("{stem}.md"));
    let first = numbered(path).map(|(stem, _)| format!("{stem}.md"));
    own.into_iter().chain(first)
}

/// Those of the notes at `paths` that may declare another table in `target` than in `base`, or one
/// where they did not: their frontmatter differs, and says the word in either.
pub fn declared_otherwise<'p>(repo: &Repository, base: Oid, target: Oid, paths: impl Iterator<Item = &'p str>) -> Result<HashSet<String>> {
    let (base, target) = (repo.find_commit(base)?.tree()?, repo.find_commit(target)?.tree()?);
    let held = |tree: &Tree, path: &str| {
        let blob = tree.get_path(Path::new(path)).ok()?.to_object(repo).ok()?.into_blob().ok()?;
        Some(head(blob.content()).to_vec()).filter(|head| says_table(head))
    };
    Ok(paths.filter(|path| held(&base, path) != held(&target, path)).map(str::to_owned).collect())
}

/// How many rows the files of a table before the one of a number hold, for each table and number in
/// `asked`, as `commit` holds them. `counts` keeps those of each file by its blob, which never holds
/// another: counting the rows of a table of 9 MB takes 50 ms, ten times as long as searching it.
pub fn rows_before(
    repo: &Repository,
    commit: Oid,
    asked: &HashSet<(String, u32)>,
    counts: &mut HashMap<Oid, usize>,
) -> Result<HashMap<(String, u32), usize>> {
    let mut before = HashMap::new();
    if asked.is_empty() {
        return Ok(before);
    }
    let mut index = Index::new()?;
    index.read_tree(&repo.find_commit(commit)?.tree()?)?;
    let files = Files::new(repo, &index);
    // Each save leaves the blob it replaced behind.
    if counts.len() > 4096 {
        counts.clear();
    }
    for (note, number) in asked {
        let stem = note.strip_suffix(".md").unwrap_or(note);
        let rows = files.numbers(stem)
            .into_iter()
            .take_while(|other| other < number)
            .filter_map(|other| {
                let path = file_path(stem, other);
                Some(*counts.entry(*files.blobs.get(&path)?).or_insert_with(|| {
                    files.text(&path).and_then(|text| Csv::parse(&text.ok()?).ok()).map_or(0, |csv| csv.records.len())
                }))
            })
            .sum();
        before.insert((note.clone(), *number), rows);
    }
    Ok(before)
}
