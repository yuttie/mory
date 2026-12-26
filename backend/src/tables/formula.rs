//! What a schema works out rather than keeps: `=weight * reps`, `=food.kcal * amount`,
//! `=max("sets.csv", weight)`. The text is read here, and `Calculation` in `tables` works it out.
//!
//! Numbers, the four operations with `^`, and names. A dot goes on to the row a relation names, and a
//! CSV file's name in quotes to the rows of that table that name this one. No more than that: what a
//! table is to answer beyond it is for a notebook.

/// A formula as it reads.
#[derive(Debug, Clone, PartialEq)]
pub enum Expression {
    Number(f64),
    /// A column, by way of the relations before it.
    Name(Vec<String>),
    Negated(Box<Expression>),
    Binary(char, Box<Expression>, Box<Expression>),
    /// A function of values of the row.
    Call(Function, Vec<Expression>),
    /// A function of the rows of another table that name this one, by the link to its CSV file and
    /// what is taken of each of them.
    Rows(Function, String, Option<Box<Expression>>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Function {
    Sum,
    Count,
    Min,
    Max,
    Average,
    Round,
    Abs,
}

const FUNCTIONS: [(&str, Function); 7] = [
    ("sum", Function::Sum),
    ("count", Function::Count),
    ("min", Function::Min),
    ("max", Function::Max),
    ("average", Function::Average),
    ("round", Function::Round),
    ("abs", Function::Abs),
];

impl Expression {
    /// The formula `text` is, which begins with a `=`, or why it is none.
    pub fn parse(text: &str) -> Result<Expression, String> {
        let text = text.trim().strip_prefix('=').ok_or("it does not begin with =")?;
        // A chain of thousands of terms is nested as deep, and would be walked so.
        if text.len() > MAX_LENGTH {
            return Err(format!("it is longer than {MAX_LENGTH} bytes"));
        }
        let mut reader = Reader { tokens: tokens(text)?, at: 0, depth: 0 };
        let expression = reader.sum()?;
        match reader.peek() {
            None => Ok(expression),
            Some(token) => Err(format!("{} is not expected where it is", token.shown())),
        }
    }

    /// Every column of this table's own it names, those a relation leads on from included.
    pub fn own_names(&self) -> Vec<&str> {
        match self {
            Expression::Name(path) => vec![&path[0]],
            Expression::Negated(of) => of.own_names(),
            Expression::Binary(_, one, other) => [one.own_names(), other.own_names()].concat(),
            Expression::Call(_, of) => of.iter().flat_map(Expression::own_names).collect(),
            Expression::Number(_) | Expression::Rows(..) => Vec::new(),
        }
    }

    /// Every link to a CSV file in it.
    pub fn links(&self) -> Vec<&str> {
        match self {
            Expression::Rows(_, link, of) => std::iter::once(link.as_str()).chain(of.iter().flat_map(|of| of.links())).collect(),
            Expression::Negated(of) => of.links(),
            Expression::Binary(_, one, other) => [one.links(), other.links()].concat(),
            Expression::Call(_, of) => of.iter().flat_map(Expression::links).collect(),
            Expression::Number(_) | Expression::Name(_) => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Name(String),
    Text(String),
    Sign(char),
}

impl Token {
    fn shown(&self) -> String {
        match self {
            Token::Number(number) => number.to_string(),
            Token::Name(name) => name.clone(),
            Token::Text(text) => format!("\"{text}\""),
            Token::Sign(sign) => format!("\"{sign}\""),
        }
    }
}

fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let letters: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut at = 0;
    while let Some(&letter) = letters.get(at) {
        // What goes on from `at` while it is of a kind.
        let run = |from: usize, is: fn(char) -> bool| letters[from..].iter().take_while(|letter| is(**letter)).count();
        if letter.is_whitespace() {
            at += 1;
        }
        else if letter.is_ascii_digit() {
            let mut length = run(at, |letter| letter.is_ascii_digit());
            if letters.get(at + length) == Some(&'.') {
                length += 1 + run(at + length + 1, |letter| letter.is_ascii_digit());
            }
            let digits: String = letters[at..at + length].iter().collect();
            if letters.get(at + length).is_some_and(|letter| letter.is_alphabetic() || *letter == '_') {
                return Err(format!("a name beginning with a digit, as after {digits}, is written between backquotes"));
            }
            tokens.push(Token::Number(digits.parse().map_err(|_| format!("{digits} is no number"))?));
            at += length;
        }
        else if letter.is_alphabetic() || letter == '_' {
            let length = run(at, |letter| letter.is_alphanumeric() || letter == '_');
            tokens.push(Token::Name(letters[at..at + length].iter().collect()));
            at += length;
        }
        else if matches!(letter, '`' | '"' | '\'') {
            let length = letters[at + 1..].iter().position(|other| *other == letter).ok_or_else(|| format!("the {letter} is not closed"))?;
            let inner: String = letters[at + 1..at + 1 + length].iter().collect();
            if inner.is_empty() {
                return Err(format!("there is nothing between {letter} and {letter}"));
            }
            tokens.push(if letter == '`' { Token::Name(inner) } else { Token::Text(inner) });
            at += length + 2;
        }
        else if "+-*/^(),.".contains(letter) {
            tokens.push(Token::Sign(letter));
            at += 1;
        }
        else {
            return Err(format!("\"{letter}\" is nothing a formula reads: a name holding it is written between backquotes"));
        }
    }
    Ok(tokens)
}

const MAX_LENGTH: usize = 2000;

/// Deeper than anyone writes, and far from what the stack holds.
const MAX_DEPTH: usize = 60;

struct Reader {
    tokens: Vec<Token>,
    at: usize,
    depth: usize,
}

impl Reader {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn take(&mut self, signs: &str) -> Option<char> {
        match self.peek() {
            Some(Token::Sign(sign)) if signs.contains(*sign) => {
                let sign = *sign;
                self.at += 1;
                Some(sign)
            },
            _ => None,
        }
    }

    fn need(&mut self, sign: char) -> Result<(), String> {
        let found = self.peek().map_or("the end".to_owned(), Token::shown);
        self.take(&sign.to_string()).map(|_| ()).ok_or_else(|| format!("a \"{sign}\" is needed before {found}"))
    }

    fn sum(&mut self) -> Result<Expression, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("it is nested too deep".to_owned());
        }
        let mut made = self.product()?;
        while let Some(sign) = self.take("+-") {
            made = Expression::Binary(sign, Box::new(made), Box::new(self.product()?));
        }
        self.depth -= 1;
        Ok(made)
    }

    fn product(&mut self) -> Result<Expression, String> {
        let mut made = self.signed()?;
        while let Some(sign) = self.take("*/") {
            made = Expression::Binary(sign, Box::new(made), Box::new(self.signed()?));
        }
        Ok(made)
    }

    fn signed(&mut self) -> Result<Expression, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("it is nested too deep".to_owned());
        }
        let made = if self.take("-").is_some() {
            Expression::Negated(Box::new(self.signed()?))
        }
        else {
            let base = self.value()?;
            match self.take("^") {
                Some(sign) => Expression::Binary(sign, Box::new(base), Box::new(self.signed()?)),
                None => base,
            }
        };
        self.depth -= 1;
        Ok(made)
    }

    fn value(&mut self) -> Result<Expression, String> {
        if self.take("(").is_some() {
            let made = self.sum()?;
            self.need(')')?;
            return Ok(made);
        }
        let token = self.peek().cloned().ok_or("it ends where a value is needed")?;
        self.at += 1;
        match token {
            Token::Number(number) => Ok(Expression::Number(number)),
            Token::Name(name) if self.take("(").is_some() => self.call(&name),
            Token::Name(name) => {
                let mut path = vec![name];
                while self.take(".").is_some() {
                    match self.peek().cloned() {
                        Some(Token::Name(name)) => path.push(name),
                        _ => return Err(format!("a column is needed after {}.", path.join("."))),
                    }
                    self.at += 1;
                }
                Ok(Expression::Name(path))
            },
            Token::Text(text) => Err(format!("\"{text}\" is a text, which is only taken as the .csv file a function is given first")),
            Token::Sign(sign) => Err(format!("a value is needed before \"{sign}\"")),
        }
    }

    /// A function, from after the parenthesis that opens it.
    fn call(&mut self, name: &str) -> Result<Expression, String> {
        let (_, function) = FUNCTIONS.iter().find(|(known, _)| *known == name).ok_or_else(|| {
            let known: Vec<_> = FUNCTIONS.iter().map(|(name, _)| *name).collect();
            format!("there is no function {name}: use one of {}", known.join(", "))
        })?;
        if let Some(Token::Text(link)) = self.peek().cloned() {
            self.at += 1;
            if matches!(function, Function::Round | Function::Abs) {
                return Err(format!("{name} is of a number, not of the rows of a table"));
            }
            let of = if self.take(",").is_some() { Some(Box::new(self.sum()?)) } else { None };
            self.need(')')?;
            return match (function, &of) {
                (Function::Count, None) => Ok(Expression::Rows(*function, link, None)),
                (Function::Count, Some(_)) => Err("count takes the .csv file alone".to_owned()),
                (_, None) => Err(format!("{name} needs what to take of each row, after the .csv file")),
                (_, Some(_)) => Ok(Expression::Rows(*function, link, of)),
            };
        }
        let mut of = vec![self.sum()?];
        while self.take(",").is_some() {
            of.push(self.sum()?);
        }
        self.need(')')?;
        let taken = match function {
            Function::Abs => of.len() == 1,
            Function::Round => of.len() == 1 || matches!(of[..], [_, Expression::Number(_)]),
            Function::Min | Function::Max => of.len() > 1,
            Function::Sum | Function::Count | Function::Average => false,
        };
        if taken {
            return Ok(Expression::Call(*function, of));
        }
        Err(match function {
            Function::Abs => "abs takes one number".to_owned(),
            Function::Round => "round takes a number, and how many decimals to leave".to_owned(),
            _ => format!("{name} needs the .csv file of the rows it is of, in quotes, first"),
        })
    }
}

/// A number as a cell shows it, to ten digits: what is left of 0.1 + 0.2 beyond them is of the
/// reckoning, not of what was recorded. A greater one keeps every digit before its point, as a sum
/// of whole numbers is known to the last. `numberText` in `frontend/src/tables.ts` is its twin.
pub fn number_text(number: f64) -> String {
    let rounded: f64 = if (1e9..1e21).contains(&number.abs()) { number.round() } else { format!("{number:.9e}").parse().unwrap_or(number) };
    // No minus before a zero.
    (if rounded == 0.0 { 0.0 } else { rounded }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(expression: &Expression) -> String {
        match expression {
            Expression::Number(number) => number.to_string(),
            Expression::Name(path) => path.join("."),
            Expression::Negated(of) => format!("(-{})", shown(of)),
            Expression::Binary(sign, one, other) => format!("({}{sign}{})", shown(one), shown(other)),
            Expression::Call(function, of) => format!("{function:?}[{}]", of.iter().map(shown).collect::<Vec<_>>().join(",")),
            Expression::Rows(function, link, of) => format!("{function:?}<{link}>[{}]", of.as_deref().map_or(String::new(), shown)),
        }
    }

    #[test]
    fn a_formula_reads_as_arithmetic_does() {
        let read = |text: &str| shown(&Expression::parse(text).unwrap());
        assert_eq!(read("=a + b * c - 1"), "((a+(b*c))-1)");
        assert_eq!(read("=a / b / c"), "((a/b)/c)");
        assert_eq!(read("=-a ^ 2 ^ -b"), "(-(a^(2^(-b))))");
        assert_eq!(read("= (1 + 片側ずつ) * 重量"), "((1+片側ずつ)*重量)");
        assert_eq!(read("=食品.`たんぱく質[g]`.`C/P` / 1.75"), "(食品.たんぱく質[g].C/P/1.75)");
        assert_eq!(read("=round(max(a, 2, b), 1)"), "Round[Max[a,2,b],1]");
        assert_eq!(read("=sum(\"a b.csv\", x * y) + count('c.csv')"), "(Sum<a b.csv>[(x*y)]+Count<c.csv>[])");
        // A column may be named as a function is.
        assert_eq!(read("=max * 2"), "(max*2)");
    }

    #[test]
    fn a_formula_that_does_not_read_says_why() {
        for (text, why) in [
            ("a", "it does not begin with ="),
            ("=", "it ends where a value is needed"),
            ("=a +", "it ends where a value is needed"),
            ("=a b", "b is not expected where it is"),
            ("=(a", "a \")\" is needed before the end"),
            ("=a % b", "\"%\" is nothing a formula reads: a name holding it is written between backquotes"),
            ("=1/3g", "a name beginning with a digit, as after 3, is written between backquotes"),
            ("=`a", "the ` is not closed"),
            ("=a.", "a column is needed after a."),
            ("=\"x\"", "\"x\" is a text, which is only taken as the .csv file a function is given first"),
            ("=mean(a)", "there is no function mean: use one of sum, count, min, max, average, round, abs"),
            ("=sum(a, b)", "sum needs the .csv file of the rows it is of, in quotes, first"),
            ("=sum(\"a.csv\")", "sum needs what to take of each row, after the .csv file"),
            ("=count(\"a.csv\", b)", "count takes the .csv file alone"),
            ("=min(a)", "min needs the .csv file of the rows it is of, in quotes, first"),
            ("=round(a, b)", "round takes a number, and how many decimals to leave"),
        ] {
            assert_eq!(Expression::parse(text).unwrap_err(), why, "{text}");
        }
        assert!(Expression::parse(&format!("={}", "(".repeat(10_000))).is_err());
        assert!(Expression::parse(&format!("={}1", "-".repeat(10_000))).is_err());
    }

    #[test]
    fn a_number_is_shown_without_what_the_reckoning_left() {
        let shown = |number: f64| number_text(number);
        assert_eq!([shown(0.1 + 0.2), shown(1.0), shown(-0.0), shown(2.0 / 3.0), shown(1234567.5)], ["0.3", "1", "0", "0.6666666667", "1234567.5"]);
        assert_eq!([shown(123456789012.0), shown(-1234567890.5), shown(4901234567894.25)], ["123456789012", "-1234567891", "4901234567894"]);
    }
}
