//! What the formulas of a table come to: a column at a time, over the tables they reach.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use super::formula::{number_text, Expression, Function};
use super::{is_number, resolve, Files, Kind, Table};

/// A cell as a formula takes it.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Value {
    /// Nothing there, or nothing that reads as its column says.
    Empty,
    Number(f64),
    /// A number that may have more than the ten digits `number_text` gives, and how its cell writes
    /// it: named alone it is given so, for an action to write a barcode into another table whole.
    Recorded(f64, String),
    Text(String),
}

impl Value {
    pub fn shown(&self) -> String {
        match self {
            Value::Empty => String::new(),
            Value::Number(number) => number_text(*number),
            Value::Recorded(_, text) | Value::Text(text) => text.clone(),
        }
    }

    fn number(&self) -> Option<f64> {
        match self {
            Value::Number(number) | Value::Recorded(number, _) => Some(*number),
            // A checkbox counts as 1 or 0, and one never ticked is not ticked.
            Value::Text(text) => match text.as_str() {
                "true" => Some(1.0),
                "false" | "" => Some(0.0),
                _ => None,
            },
            Value::Empty => None,
        }
    }
}

type Cells = Rc<Vec<Value>>;
type Place = (String, String);

/// The tables read, and the columns worked out, for one reading of a table.
pub(super) struct Calculation<'a> {
    files: &'a Files<'a>,
    tables: RefCell<BTreeMap<String, Rc<Table>>>,
    kinds: RefCell<HashMap<Place, Result<Kind, String>>>,
    cells: RefCell<HashMap<Place, Cells>>,
    /// The formulas being looked into, to find one that leads back to itself.
    under: RefCell<Vec<Place>>,
    /// How many steps into a formula, and into those it names, the one being walked is.
    depth: Cell<usize>,
}

/// More than any table takes. A formula is held to its own length and depth as it is read, but a chain
/// of them is walked as one, and a stack that runs out takes the server with it.
const MAX_STEPS: usize = 200;

/// One step into a formula, until it is dropped.
struct Step<'a>(&'a Cell<usize>);

impl Drop for Step<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

fn is_numeric(kind: Kind) -> bool {
    matches!(kind, Kind::Integer | Kind::Number | Kind::Checkbox)
}

impl<'a> Calculation<'a> {
    pub fn new(files: &'a Files<'a>, own: Rc<Table>) -> Self {
        Calculation {
            files,
            tables: RefCell::new(BTreeMap::from([(own.csv.clone(), own)])),
            kinds: RefCell::default(),
            cells: RefCell::default(),
            under: RefCell::default(),
            depth: Cell::default(),
        }
    }

    fn step(&self) -> Result<Step<'_>, String> {
        if self.depth.get() == MAX_STEPS {
            return Err(format!("it is over {MAX_STEPS} steps deep, with the formulas it names"));
        }
        self.depth.set(self.depth.get() + 1);
        Ok(Step(&self.depth))
    }

    pub fn table(&self, csv: &str) -> Result<Rc<Table>, String> {
        if let Some(table) = self.tables.borrow().get(csv) {
            return Ok(table.clone());
        }
        let table = Rc::new(self.files.named(csv)?);
        self.tables.borrow_mut().insert(csv.to_owned(), table.clone());
        Ok(table)
    }

    /// What a formula of the table at `csv` comes to in each of its rows.
    pub fn work_out(&self, csv: &str, expression: &Expression) -> Result<Cells, String> {
        self.kind_of(csv, expression)?;
        self.cells_of(csv, expression)
    }

    /// The type of what a column holds, a formula's worked out from what it is made of.
    pub fn kind(&self, csv: &str, name: &str) -> Result<Kind, String> {
        let place = (csv.to_owned(), name.to_owned());
        if let Some(kind) = self.kinds.borrow().get(&place) {
            return kind.clone();
        }
        let column = self.table(csv)?.column_named(name).ok_or_else(|| format!("{csv} has no column {name}"))?;
        if column.unread {
            return Err(format!("what the schema of {csv} says of {name} is not read"));
        }
        let Some(expression) = &column.expression else {
            return Ok(column.kind);
        };
        if self.under.borrow().contains(&place) {
            return Err(format!("{name} of {csv} is worked out from itself"));
        }
        self.under.borrow_mut().push(place.clone());
        let kind = self.kind_of(csv, expression);
        self.under.borrow_mut().pop();
        self.kinds.borrow_mut().insert(place, kind.clone());
        kind
    }

    pub fn kind_of(&self, csv: &str, expression: &Expression) -> Result<Kind, String> {
        let _step = self.step()?;
        let number = |of: &Expression| -> Result<(), String> {
            let kind = self.kind_of(csv, of)?;
            match of {
                _ if is_numeric(kind) => Ok(()),
                Expression::Name(path) => Err(format!("{} holds no number", path.join("."))),
                _ => Err("a date is no number".to_owned()),
            }
        };
        match expression {
            Expression::Number(_) => Ok(Kind::Number),
            Expression::Name(path) => {
                let (last, relations) = path.split_last().expect("a name has a part");
                let mut at = csv.to_owned();
                for name in relations {
                    at = self.named_by(&at, name)?;
                }
                self.kind(&at, last)
            },
            Expression::Negated(of) => number(of).map(|()| Kind::Number),
            Expression::Binary(_, one, other) => number(one).and_then(|()| number(other)).map(|()| Kind::Number),
            Expression::Call(_, of) => of.iter().try_for_each(number).map(|()| Kind::Number),
            Expression::Rows(function, link, of) => {
                let (there, _) = self.naming(csv, link)?;
                // Asked once: asked again, each function within another would double what is asked.
                let taken = of.as_ref().map(|of| self.kind_of(&there, of)).transpose()?;
                match (function, taken) {
                    (_, None) => Ok(Kind::Integer),
                    (Function::Min | Function::Max, Some(Kind::Date)) => Ok(Kind::Date),
                    (_, Some(kind)) if is_numeric(kind) => Ok(Kind::Number),
                    _ => Err(format!("what is taken of the rows of {there} is no number")),
                }
            },
        }
    }

    /// The table the relation `name` of the one at `csv` names a row of.
    fn named_by(&self, csv: &str, name: &str) -> Result<String, String> {
        let column = self.table(csv)?.column_named(name).ok_or_else(|| format!("{csv} has no column {name}"))?;
        column.to.filter(|_| column.kind == Kind::Relation).ok_or_else(|| format!("{name} of {csv} is no relation, so nothing follows it"))
    }

    /// The table `link` names, written in the note of the one at `csv`, and the column by which its
    /// rows name that one's.
    fn naming(&self, csv: &str, link: &str) -> Result<(String, String), String> {
        let there = resolve(csv, link).filter(|path| path.ends_with(".csv")).ok_or_else(|| format!("\"{link}\" names no .csv file"))?;
        if self.table(csv)?.key().is_none() {
            return Err(format!("the schema of {csv} says no key, so no row of {there} names one of it"));
        }
        let mut names = self.table(&there)?
            .columns()
            .into_iter()
            .filter(|(column, _)| column.kind == Kind::Relation && column.to.as_deref() == Some(csv))
            .map(|(column, _)| column.name);
        match (names.next(), names.next()) {
            (Some(name), None) => Ok((there, name)),
            (None, _) => Err(format!("no relation of {there} names a row of {csv}")),
            _ => Err(format!("more than one relation of {there} names a row of {csv}, so which is meant is not known")),
        }
    }

    fn column(&self, csv: &str, name: &str) -> Result<Cells, String> {
        let place = (csv.to_owned(), name.to_owned());
        if let Some(cells) = self.cells.borrow().get(&place) {
            return Ok(cells.clone());
        }
        let table = self.table(csv)?;
        let column = table.column_named(name).ok_or_else(|| format!("{csv} has no column {name}"))?;
        let cells = match &column.expression {
            Some(expression) => self.cells_of(csv, expression)?,
            None => {
                let at = table.rows.column(name);
                Rc::new(table.rows.iter().map(|row| {
                    let text = at.map_or("", |at| row.get(at));
                    match column.kind {
                        Kind::Integer | Kind::Number => match text.parse() {
                            Ok(number) if is_number(text, true) && text.len() > 10 => Value::Recorded(number, text.to_owned()),
                            Ok(number) if is_number(text, true) => Value::Number(number),
                            _ => Value::Empty,
                        },
                        Kind::Checkbox => Value::Text(text.to_owned()),
                        _ if text.is_empty() || column.fault(text).is_some() => Value::Empty,
                        _ => Value::Text(text.to_owned()),
                    }
                }).collect())
            },
        };
        self.cells.borrow_mut().insert(place, cells.clone());
        Ok(cells)
    }

    /// Which row of the table at `csv` each key names, the first of two alike.
    fn rows_by_key(&self, csv: &str) -> Result<HashMap<String, usize>, String> {
        let table = self.table(csv)?;
        if table.key().is_none() {
            return Err(format!("the schema of {csv} says no key, the field its rows are named by"));
        }
        let mut rows = HashMap::new();
        if let Some(at) = table.key_place() {
            for (row, record) in table.rows.iter().enumerate().filter(|(_, record)| !record.get(at).is_empty()) {
                rows.entry(record.get(at).to_owned()).or_insert(row);
            }
        }
        Ok(rows)
    }

    fn cells_of(&self, csv: &str, expression: &Expression) -> Result<Cells, String> {
        let _step = self.step()?;
        let numbers = |of: &Expression| -> Result<Vec<Option<f64>>, String> {
            Ok(self.cells_of(csv, of)?.iter().map(Value::number).collect())
        };
        // Neither a division by zero nor what is too great to hold is a number to show.
        let given = |number: Option<f64>| number.filter(|number| number.is_finite()).map_or(Value::Empty, Value::Number);
        let count = self.table(csv)?.rows.len();
        Ok(Rc::new(match expression {
            Expression::Number(number) => vec![given(Some(*number)); count],
            Expression::Name(path) => match &path[..] {
                [name] => return self.column(csv, name),
                [relation, rest @ ..] => {
                    let there = self.named_by(csv, relation)?;
                    let rows = self.rows_by_key(&there)?;
                    let named = Expression::Name(rest.to_vec());
                    let mut cells = self.cells_of(&there, &named)?;
                    // The path of a file is from the directory of the table that holds it.
                    if !super::is_beside(&there, csv) && self.kind_of(&there, &named)?.file().is_some() {
                        cells = Rc::new(cells.iter().map(|cell| match cell {
                            Value::Text(path) => Value::Text(super::named_from(&there, csv, path)),
                            other => other.clone(),
                        }).collect());
                    }
                    self.column(csv, relation)?
                        .iter()
                        .map(|key| match key {
                            Value::Text(key) => rows.get(key).map_or(Value::Empty, |row| cells[*row].clone()),
                            _ => Value::Empty,
                        })
                        .collect()
                },
                [] => Vec::new(),
            },
            Expression::Negated(of) => numbers(of)?.into_iter().map(|number| given(number.map(|number| -number))).collect(),
            Expression::Binary(sign, one, other) => numbers(one)?
                .into_iter()
                .zip(numbers(other)?)
                .map(|pair| given(match pair {
                    (Some(one), Some(other)) => Some(match sign {
                        '+' => one + other,
                        '-' => one - other,
                        '*' => one * other,
                        '/' => one / other,
                        _ => one.powf(other),
                    }),
                    _ => None,
                }))
                .collect(),
            Expression::Call(function, of) => {
                let of = of.iter().map(numbers).collect::<Result<Vec<_>, _>>()?;
                (0..count)
                    .map(|row| {
                        let values: Option<Vec<f64>> = of.iter().map(|values| values[row]).collect();
                        given(values.and_then(|values| match (function, &values[..]) {
                            (Function::Round, [number, decimals]) => {
                                let scale = 10f64.powi(decimals.min(10.0) as i32);
                                Some((number * scale).round() / scale)
                            },
                            (Function::Round, [number]) => Some(number.round()),
                            (Function::Abs, [number]) => Some(number.abs()),
                            (Function::Min, values) => values.iter().copied().reduce(f64::min),
                            (_, values) => values.iter().copied().reduce(f64::max),
                        }))
                    })
                    .collect()
            },
            Expression::Rows(function, link, of) => {
                let (there, relation) = self.naming(csv, link)?;
                let rows = self.rows_by_key(csv)?;
                let mut taken: Vec<Vec<Value>> = vec![Vec::new(); count];
                let keys = self.column(&there, &relation)?;
                let cells = of.as_ref().map(|of| self.cells_of(&there, of)).transpose()?;
                for (at, key) in keys.iter().enumerate() {
                    if let Value::Text(key) = key {
                        if let Some(row) = rows.get(key) {
                            taken[*row].push(cells.as_ref().map_or(Value::Number(1.0), |cells| cells[at].clone()));
                        }
                    }
                }
                taken.into_iter().map(|taken| of_rows(*function, &taken)).collect()
            },
        }))
    }
}

fn of_rows(function: Function, taken: &[Value]) -> Value {
    let greatest = matches!(function, Function::Max);
    // Dates, which are in order as they are written. A checkbox has none of a date's length.
    let mut dates: Vec<&str> = taken.iter().filter_map(|value| match value {
        Value::Text(text) if text.len() == 10 => Some(text.as_str()),
        _ => None,
    }).collect();
    if !dates.is_empty() && matches!(function, Function::Min | Function::Max) {
        dates.sort_unstable();
        return Value::Text((if greatest { dates[dates.len() - 1] } else { dates[0] }).to_owned());
    }
    let numbers: Vec<f64> = taken.iter().filter_map(Value::number).collect();
    let sum: f64 = numbers.iter().sum();
    let found = match function {
        Function::Count => Some(taken.len() as f64),
        Function::Average => (!numbers.is_empty()).then(|| sum / numbers.len() as f64),
        Function::Min => numbers.into_iter().reduce(f64::min),
        Function::Max => numbers.into_iter().reduce(f64::max),
        _ => Some(sum),
    };
    found.filter(|number| number.is_finite()).map_or(Value::Empty, Value::Number)
}
