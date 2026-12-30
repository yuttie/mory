//! A CSV file read so that it can be written back: every record keeps the text it was read from,
//! and a change rewrites only the cells it names. A table's rows are the user's own text, so an
//! edit of one leaves the quoting, the line ends and the blank lines of the rest as they are, and
//! the commit shows the rows that changed and no others.
//!
//! RFC 4180, with the line ends of either system and a byte-order mark, as spreadsheets write
//! them. A blank line is no record, as pandas reads one, so an empty cell alone on its line is
//! written quoted.

use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// Blank lines before the record, line ends included.
    before: String,
    /// The record as the file writes it, without its line end.
    raw: String,
    /// Where each cell is in `raw`, quotes included.
    spans: Vec<Range<usize>>,
    values: Vec<String>,
    /// The line end after it: empty for a last record without one.
    end: String,
}

impl Record {
    fn new(values: &[String], end: &str) -> Self {
        let mut record = Record {
            before: String::new(),
            raw: String::new(),
            spans: Vec::with_capacity(values.len()),
            values: values.to_vec(),
            end: end.to_owned(),
        };
        for (index, value) in values.iter().enumerate() {
            if index > 0 {
                record.raw.push(',');
            }
            let start = record.raw.len();
            record.raw.push_str(&encoded(value, values.len() == 1));
            record.spans.push(start..record.raw.len());
        }
        record
    }

    pub fn values(&self) -> &[String] {
        &self.values
    }

    /// How many bytes of the file it takes, with its line end and the blank lines before it.
    pub fn size(&self) -> usize {
        self.before.len() + self.raw.len() + self.end.len()
    }

    /// The value of a cell, and nothing for one a short record does not have.
    pub fn get(&self, column: usize) -> &str {
        self.values.get(column).map_or("", String::as_str)
    }

    /// Put `value` in a cell, adding the empty ones a short record lacks before it.
    pub fn set(&mut self, column: usize, value: &str) {
        self.pad(column + 1);
        if self.values[column] == value {
            return;
        }
        let span = self.spans[column].clone();
        let text = encoded(value, self.values.len() == 1);
        self.raw.replace_range(span.clone(), &text);
        self.spans[column] = span.start..span.start + text.len();
        for later in &mut self.spans[column + 1..] {
            *later = later.start - span.len() + text.len()..later.end - span.len() + text.len();
        }
        self.values[column] = value.to_owned();
    }

    /// Give the record at least `width` cells, the ones added empty.
    pub fn pad(&mut self, width: usize) {
        while self.values.len() < width {
            self.raw.push(',');
            self.spans.push(self.raw.len()..self.raw.len());
            self.values.push(String::new());
        }
    }

    /// Put an empty cell before the one at `column`.
    fn insert(&mut self, column: usize) {
        let start = self.spans[column].start;
        self.raw.insert(start, ',');
        for later in &mut self.spans[column..] {
            *later = later.start + 1..later.end + 1;
        }
        self.spans.insert(column, start..start);
        self.values.insert(column, String::new());
    }
}

/// A cell as it is written: quoted where a reader would otherwise take it for something else.
/// White space at either end is quoted too, since some readers trim it.
fn encoded(value: &str, alone: bool) -> String {
    let quoted = value.contains([',', '"', '\n', '\r'])
        || value.trim() != value
        || value.starts_with('\u{feff}')
        || (alone && value.is_empty());
    if quoted {
        format!("\"{}\"", value.replace('"', "\"\""))
    }
    else {
        value.to_owned()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Csv {
    mark: bool,
    pub header: Record,
    pub records: Vec<Record>,
    /// Blank lines after the last record.
    after: String,
}

impl Csv {
    /// A table holding no record yet.
    pub fn new(names: &[String]) -> Self {
        Csv { mark: false, header: Record::new(names, "\n"), records: Vec::new(), after: String::new() }
    }

    /// The file `text` is, or why it cannot be read, naming the line. A file read wrong would be
    /// written wrong, so nothing is guessed: a quote left open or text after a closing one is
    /// refused.
    pub fn parse(text: &str) -> Result<Csv, String> {
        let (mark, text) = match text.strip_prefix('\u{feff}') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let bytes = text.as_bytes();
        let mut records = Vec::new();
        let mut at = 0;
        let mut line = 1;
        let mut before = String::new();
        // The length of the line end at `at`: a lone carriage return is one too, as old files
        // have it.
        let line_end = |at: usize| match bytes.get(at) {
            Some(b'\n') => 1,
            Some(b'\r') if bytes.get(at + 1) == Some(&b'\n') => 2,
            Some(b'\r') => 1,
            _ => 0,
        };
        while at < bytes.len() {
            let blank = line_end(at);
            if blank > 0 {
                before.push_str(&text[at..at + blank]);
                at += blank;
                line += 1;
                continue;
            }
            let start = at;
            let mut spans = Vec::new();
            let mut values = Vec::new();
            loop {
                let from = at;
                if bytes.get(at) == Some(&b'"') {
                    let opened = line;
                    let mut value = String::new();
                    at += 1;
                    loop {
                        let piece = at;
                        while at < bytes.len() && bytes[at] != b'"' {
                            if bytes[at] == b'\n' {
                                line += 1;
                            }
                            at += 1;
                        }
                        value.push_str(&text[piece..at]);
                        if at == bytes.len() {
                            return Err(format!("the quote opened on line {opened} is not closed"));
                        }
                        at += 1;
                        if bytes.get(at) != Some(&b'"') {
                            break;
                        }
                        value.push('"');
                        at += 1;
                    }
                    if at < bytes.len() && bytes[at] != b',' && line_end(at) == 0 {
                        return Err(format!("line {line} has text after a closing quote"));
                    }
                    values.push(value);
                }
                else {
                    while at < bytes.len() && bytes[at] != b',' && line_end(at) == 0 {
                        at += 1;
                    }
                    values.push(text[from..at].to_owned());
                }
                spans.push(from - start..at - start);
                if bytes.get(at) != Some(&b',') {
                    break;
                }
                at += 1;
            }
            let end = line_end(at);
            records.push(Record {
                before: std::mem::take(&mut before),
                raw: text[start..at].to_owned(),
                spans,
                values,
                end: text[at..at + end].to_owned(),
            });
            at += end;
            line += 1;
        }
        if records.is_empty() {
            return Err("it has no line naming the columns".to_owned());
        }
        let header = records.remove(0);
        Ok(Csv { mark, header, records, after: before })
    }

    pub fn render(&self) -> String {
        let mut text = String::new();
        if self.mark {
            text.push('\u{feff}');
        }
        for record in std::iter::once(&self.header).chain(&self.records) {
            text.push_str(&record.before);
            text.push_str(&record.raw);
            text.push_str(&record.end);
        }
        text.push_str(&self.after);
        text
    }

    /// How many bytes `render` gives.
    pub fn size(&self) -> usize {
        let mark = if self.mark { '\u{feff}'.len_utf8() } else { 0 };
        mark + std::iter::once(&self.header).chain(&self.records).map(Record::size).sum::<usize>() + self.after.len()
    }

    /// One holding no record yet, to go on after this one: of the columns `names`, with its line
    /// ends and its byte-order mark, which the program it was written with may need.
    pub fn next(&self, names: &[String]) -> Self {
        Csv { mark: self.mark, header: Record::new(names, self.line_end()), records: Vec::new(), after: String::new() }
    }

    /// How its lines end, as the header does.
    fn line_end(&self) -> &str {
        if self.header.end.is_empty() { "\n" } else { &self.header.end }
    }

    /// Add a column after the others, empty in every record, and give its place. The cells a record
    /// has beyond the header stay beyond it, or they would become the new column's.
    pub fn add_column(&mut self, name: &str) -> usize {
        let column = self.header.values.len();
        self.header.pad(column + 1);
        self.header.set(column, name);
        for record in &mut self.records {
            if record.values.len() > column {
                record.insert(column);
            }
            record.pad(column + 1);
        }
        column
    }

    /// Add a record after the last, on a line of its own, ended as the header is. Returns how many
    /// bytes that adds to the file.
    pub fn push(&mut self, values: &[String]) -> usize {
        let end = self.line_end().to_owned();
        let record = Record::new(values, &end);
        let mut added = record.size();
        let last = self.records.last_mut().unwrap_or(&mut self.header);
        if last.end.is_empty() {
            added += end.len();
            last.end = end;
        }
        self.records.push(record);
        added
    }

    pub fn remove(&mut self, record: usize) {
        self.records.remove(record);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ODD: &str = "\u{feff}\r\nname,\"a \"\"b\"\"\",note\r\n\r\nx,\"1\",\"two\r\nlines\"\r\n\"y\",2\r\n, ,z,extra";

    fn owned(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn one_that_goes_on_after_another_is_written_as_it_is() {
        let read = Csv::parse("\u{feff}a,\"b, c\"\r\n1,2\r\n").unwrap();
        let mut next = read.next(&owned(&["b, c"]));
        next.push(&owned(&["3"]));
        assert_eq!(next.render(), "\u{feff}\"b, c\"\r\n3\r\n");
        let mut next = Csv::parse("a").unwrap().next(&owned(&["a"]));
        next.push(&owned(&["1"]));
        assert_eq!(next.render(), "a\n1\n");
    }

    #[test]
    fn a_file_is_written_back_as_it_was_read() {
        for text in [ODD, "a\n", "a", "a,b\n1,2\n\n\n", "a\r1\r2", "\"\"\n\"\"\n"] {
            let read = Csv::parse(text).unwrap();
            assert_eq!((read.render().as_str(), read.size()), (text, text.len()));
        }
        let read = Csv::parse(ODD).unwrap();
        assert_eq!(read.header.values(), ["name", "a \"b\"", "note"]);
        assert_eq!(read.records.len(), 3);
        assert_eq!(read.records[0].values(), ["x", "1", "two\r\nlines"]);
        assert_eq!(read.records[1].get(2), "");
        assert_eq!(read.records[2].values(), ["", " ", "z", "extra"]);
    }

    #[test]
    fn a_change_rewrites_only_the_cells_it_names() {
        let mut csv = Csv::parse(ODD).unwrap();
        csv.records[0].set(0, "x, y");
        csv.records[0].set(1, "1");
        csv.records[1].set(2, " \"q\"");
        csv.remove(2);
        csv.push(&owned(&["w", "", ""]));
        let text = csv.render();
        assert_eq!(
            text,
            "\u{feff}\r\nname,\"a \"\"b\"\"\",note\r\n\r\n\"x, y\",\"1\",\"two\r\nlines\"\r\n\"y\",2,\" \"\"q\"\"\"\r\nw,,\r\n",
        );
        assert_eq!(Csv::parse(&text).unwrap(), csv);
    }

    #[test]
    fn a_record_added_starts_a_line_of_its_own() {
        let mut csv = Csv::parse("a,b\n1,2").unwrap();
        csv.push(&owned(&["3", "4"]));
        assert_eq!(csv.render(), "a,b\n1,2\n3,4\n");
        let mut alone = Csv::new(&owned(&["a"]));
        alone.push(&owned(&[""]));
        assert_eq!(alone.render(), "a\n\"\"\n");
        assert_eq!(Csv::parse(&alone.render()).unwrap().records.len(), 1);
    }

    #[test]
    fn a_column_added_is_empty_in_every_record() {
        let mut csv = Csv::parse("a,b\n1\n2,3\n").unwrap();
        assert_eq!(csv.add_column("c"), 2);
        assert_eq!(csv.render(), "a,b,c\n1,,\n2,3,\n");
        // Text with a comma no quotes were put round, as a file written by hand has it.
        let mut long = Csv::parse("a,b\n1,x, y,\"z\"\n2,3\n").unwrap();
        let place = long.add_column("c");
        long.records[1].set(place, "4");
        assert_eq!(long.render(), "a,b,c\n1,x,, y,\"z\"\n2,3,4\n");
        long.records[0].set(place, "5");
        assert_eq!(long.render(), "a,b,c\n1,x,5, y,\"z\"\n2,3,4\n");
        assert_eq!(Csv::parse(&long.render()).unwrap(), long);
    }

    #[test]
    fn what_cannot_be_read_is_refused_with_its_line() {
        for (text, why) in [
            ("", "no line naming the columns"),
            ("\n\n", "no line naming the columns"),
            ("a\n1\n\"open\n2\n", "opened on line 3"),
            ("a\n\"1\"2\n", "line 2 has text after"),
        ] {
            let error = Csv::parse(text).unwrap_err();
            assert!(error.contains(why), "{text:?}: {error}");
        }
    }
}
