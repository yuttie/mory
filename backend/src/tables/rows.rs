//! The rows of a table, apart from the file they are in: a row is found by its place among all of
//! them, and a cell by the place of its column among the table's.

use crate::csv::{Csv, Record};

/// The CSV file the rows are in.
struct Part {
    path: String,
    csv: Csv,
    /// Where the file has each column of the table: nowhere, for one it does not hold.
    places: Vec<Option<usize>>,
    /// Whether the file is there. One a note declares may not be yet: the first row makes it.
    made: bool,
    changed: bool,
}

pub(super) struct Rows {
    names: Vec<String>,
    part: Part,
}

#[derive(Clone, Copy)]
pub(super) struct Row<'a> {
    names: &'a [String],
    places: &'a [Option<usize>],
    record: &'a Record,
    /// How many columns the file has.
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

    /// How many cells it has and how many the file has columns, where it has more.
    pub fn beyond(&self) -> Option<(usize, usize)> {
        let cells = self.record.values().len();
        (cells > self.width).then_some((cells, self.width))
    }
}

impl Rows {
    pub fn read(path: &str, csv: Csv) -> Rows {
        let names = csv.header.values().to_vec();
        let places = (0..names.len()).map(Some).collect();
        Rows { names, part: Part { path: path.to_owned(), csv, places, made: true, changed: false } }
    }

    /// None yet, of a table whose file its first row makes.
    pub fn unmade(path: &str, names: &[String]) -> Rows {
        let mut rows = Rows::read(path, Csv::new(names));
        rows.part.made = false;
        rows
    }

    /// The names of the columns, in the order the file has them.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn column(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|known| known == name)
    }

    pub fn len(&self) -> usize {
        self.part.csv.records.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = Row<'_>> {
        self.part.csv.records.iter().map(|record| self.row_of(record))
    }

    pub fn get(&self, row: usize) -> Row<'_> {
        self.row_of(&self.part.csv.records[row])
    }

    fn row_of<'a>(&'a self, record: &'a Record) -> Row<'a> {
        Row { names: &self.names, places: &self.part.places, record, width: self.part.csv.header.values().len() }
    }

    /// Add a column after the others, and give its place. The file gets it with the first cell
    /// written there.
    pub fn add_column(&mut self, name: &str) -> usize {
        self.names.push(name.to_owned());
        self.part.places.push(None);
        self.names.len() - 1
    }

    pub fn set(&mut self, row: usize, column: usize, value: &str) {
        if self.get(row).get(column) == value {
            return;
        }
        let part = &mut self.part;
        let place = match part.places[column] {
            Some(place) => place,
            None => {
                let place = part.csv.add_column(&self.names[column]);
                part.places[column] = Some(place);
                place
            },
        };
        part.csv.records[row].set(place, value);
        part.changed = true;
    }

    /// Add a row that holds nothing yet after the last, and give its place.
    pub fn push(&mut self) -> usize {
        let width = self.part.csv.header.values().len();
        self.part.csv.push(&vec![String::new(); width]);
        self.part.changed = true;
        self.len() - 1
    }

    pub fn remove(&mut self, row: usize) {
        self.part.csv.remove(row);
        self.part.changed = true;
    }

    pub fn is_changed(&self) -> bool {
        self.part.changed
    }

    /// The file a change wrote to: its path, whether it was there, and its text.
    pub fn written(&self) -> Option<(&str, bool, String)> {
        let Part { path, csv, made, changed, .. } = &self.part;
        changed.then(|| (path.as_str(), *made, csv.render()))
    }
}
