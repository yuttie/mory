//! The rows of a table, over the CSV files they are in: a row is found by its place among all of
//! them, in the order of the files, and a cell by the place of its column among the table's. Each
//! file has a header of its own, so its columns are found by their names, and one it lacks is empty
//! in its rows.

use crate::csv::{Csv, Record};

/// How large a file is, in bytes, once no further row is added to it and the next goes to a new one.
///
/// A commit holds the whole of each file it changes, and the browser reads it again, so an added row
/// costs half of this on average, before compression. A smaller limit would make that less, and
/// more files of a table that is no trouble whole. One changed later parts only what is added from
/// then on: the files there are read together whatever their sizes.
pub(super) const FULL: usize = 256 * 1024;

/// One of the CSV files.
pub(super) struct File {
    /// Its place among the table's: 1 for `item.csv`, and 3 for `item.3.csv`.
    pub number: u32,
    pub path: String,
    pub csv: Csv,
}

struct Part {
    number: u32,
    path: String,
    csv: Csv,
    /// Where the file has each column of the table: nowhere, for one it does not hold.
    places: Vec<Option<usize>>,
    /// How many bytes it is written with, kept as it changes: adding rows by the thousand would
    /// add the whole of it up for each.
    size: usize,
    /// Whether the file is there. One a note declares may not be yet: the first row makes it.
    made: bool,
    changed: bool,
}

pub(super) struct Rows {
    /// The columns the files have, those of an earlier one first.
    names: Vec<String>,
    /// Never empty, and in the order of their numbers.
    parts: Vec<Part>,
}

#[derive(Clone, Copy)]
pub(super) struct Row<'a> {
    names: &'a [String],
    places: &'a [Option<usize>],
    record: &'a Record,
    /// How many columns its file has.
    width: usize,
}

impl<'a> Row<'a> {
    /// The cell in a column, and nothing where the file has no such cell.
    pub fn get(&self, column: usize) -> &'a str {
        self.places.get(column).copied().flatten().map_or("", |place| self.record.get(place))
    }

    /// The cells that hold something, each with its column's name.
    pub fn held(&self) -> impl Iterator<Item = (&'a str, &'a str)> + use<'a> {
        let row = *self;
        self.names.iter().enumerate().map(move |(column, name)| (name.as_str(), row.get(column))).filter(|(_, value)| !value.is_empty())
    }

    /// How many cells it has and how many its file has columns, where it has more.
    pub fn beyond(&self) -> Option<(usize, usize)> {
        let cells = self.record.values().len();
        (cells > self.width).then_some((cells, self.width))
    }
}

impl Part {
    fn row<'a>(&'a self, names: &'a [String], record: &'a Record) -> Row<'a> {
        Row { names, places: &self.places, record, width: self.csv.header.values().len() }
    }
}

impl Rows {
    /// The rows of `files`, of which there is at least one, given in the order of their numbers.
    pub fn read(files: Vec<File>) -> Rows {
        let mut names: Vec<String> = Vec::new();
        for name in files.iter().flat_map(|file| file.csv.header.values()) {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        let parts = files
            .into_iter()
            .map(|File { number, path, csv }| Part {
                number,
                path,
                places: names.iter().map(|name| csv.header.values().iter().position(|known| known == name)).collect(),
                size: csv.size(),
                csv,
                made: true,
                changed: false,
            })
            .collect();
        Rows { names, parts }
    }

    /// None yet, of a table whose first file its first row makes.
    pub fn unmade(path: &str, names: &[String]) -> Rows {
        let mut rows = Rows::read(vec![File { number: 1, path: path.to_owned(), csv: Csv::new(names) }]);
        rows.parts[0].made = false;
        rows
    }

    /// The names of the columns, in the order the files have them.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn column(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|known| known == name)
    }

    pub fn len(&self) -> usize {
        self.parts.iter().map(|part| part.csv.records.len()).sum()
    }

    pub fn iter(&self) -> impl Iterator<Item = Row<'_>> {
        self.parts.iter().flat_map(|part| part.csv.records.iter().map(|record| part.row(&self.names, record)))
    }

    /// The part a row is in, and its place there.
    fn locate(&self, row: usize) -> (usize, usize) {
        let mut at = row;
        for (index, part) in self.parts.iter().enumerate() {
            if at < part.csv.records.len() {
                return (index, at);
            }
            at -= part.csv.records.len();
        }
        panic!("there are {} rows, so none at {row}", self.len());
    }

    pub fn get(&self, row: usize) -> Row<'_> {
        let (part, at) = self.locate(row);
        self.parts[part].row(&self.names, &self.parts[part].csv.records[at])
    }

    /// Add a column after the others, and give its place. A file gets it with the first cell
    /// written there, so that the others stay as they are.
    pub fn add_column(&mut self, name: &str) -> usize {
        self.names.push(name.to_owned());
        for part in &mut self.parts {
            part.places.push(None);
        }
        self.names.len() - 1
    }

    pub fn set(&mut self, row: usize, column: usize, value: &str) {
        if self.get(row).get(column) == value {
            return;
        }
        let (part, at) = self.locate(row);
        let part = &mut self.parts[part];
        let place = match part.places[column] {
            Some(place) => place,
            None => {
                let place = part.csv.add_column(&self.names[column]);
                part.places[column] = Some(place);
                part.size = part.csv.size();
                place
            },
        };
        let record = &mut part.csv.records[at];
        let before = record.size();
        record.set(place, value);
        part.size = part.size - before + record.size();
        part.changed = true;
    }

    /// Whether the last file is too large to be given another row, and its number.
    pub fn full(&self) -> Option<u32> {
        let last = self.parts.last()?;
        (last.size > FULL).then_some(last.number)
    }

    /// The columns the last file has.
    pub fn last_names(&self) -> &[String] {
        self.parts.last().map_or(&[], |last| last.csv.header.values())
    }

    /// Begin the file the next rows go to, of the columns `names`, each one of the table's, and
    /// with the line ends and the byte-order mark of the file before it.
    pub fn begin(&mut self, number: u32, path: String, names: &[String]) {
        let Some(last) = self.parts.last() else {
            return;
        };
        let csv = last.csv.next(names);
        let places = self.names.iter().map(|name| names.iter().position(|known| known == name)).collect();
        self.parts.push(Part { number, path, places, size: csv.size(), csv, made: false, changed: false });
    }

    /// Add a row that holds nothing yet after the last, and give its place.
    pub fn push(&mut self) -> usize {
        let part = self.parts.last_mut().expect("a table has a file, made or not");
        part.size += part.csv.push(&vec![String::new(); part.csv.header.values().len()]);
        part.changed = true;
        self.len() - 1
    }

    pub fn remove(&mut self, row: usize) {
        let (part, at) = self.locate(row);
        let part = &mut self.parts[part];
        part.size -= part.csv.records[at].size();
        part.csv.remove(at);
        part.changed = true;
    }

    pub fn is_changed(&self) -> bool {
        self.parts.iter().any(|part| part.changed)
    }

    /// Each file: its number, its path and how many rows it holds.
    pub fn files(&self) -> impl Iterator<Item = (u32, &str, usize)> {
        self.parts.iter().map(|part| (part.number, part.path.as_str(), part.csv.records.len()))
    }

    /// The first file that has a column, by its path.
    pub fn file_with(&self, column: &str) -> Option<&str> {
        self.parts.iter().find(|part| part.csv.header.values().iter().any(|name| name == column)).map(|part| part.path.as_str())
    }

    /// The files a change wrote to: each its path, whether it was there, and its text.
    pub fn written(&self) -> impl Iterator<Item = (&str, bool, String)> {
        self.parts.iter().filter(|part| part.changed).map(|part| (part.path.as_str(), part.made, part.csv.render()))
    }
}
