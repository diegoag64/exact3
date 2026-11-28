//! One pass over a reply body that keeps only what the destination type selects.
//!
//! Every byte is read once. Values outside the pointer and the type's fields are
//! validated and dropped as they are read, so retained memory is the projection, one
//! number lexeme and a frame per open container. Each number lexeme is converted once,
//! by the parser the current engine uses, so ranges and rounding agree; a document
//! that parser refuses anywhere, selected or not, is refused here.
use exact_core::CoreFault::{self, DepthBudgetExceeded, MalformedRecord as Bad};
use exact_core_http::Tokens;
use exact_js_value::Shape;
use exact_plan::Value;

/// Containers the current engine's parser opens before it refuses a document.
const DEPTH: usize = 127;

/// Work one decode did, counted in development builds.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Counts {
    pub bytes: u64,
    pub numbers: u64,
    pub values: u64,
}

pub(crate) struct Selection<'a> {
    pub pointer: &'a [String],
    pub shape: &'a Shape,
    pub errors: bool,
    /// Seeds a second traversal inside the decode, which the byte law refuses.
    #[cfg(test)]
    pub repeat: bool,
}

struct Reader<'b> {
    json: Tokens<core::iter::Copied<core::slice::Iter<'b, u8>>>,
    limit: usize,
    lexeme: String,
    #[cfg(debug_assertions)]
    counts: Counts,
}

/// What a selected place held: its value, a kind or shape the type refuses, or nothing.
type Got = Option<Value>;

/// The selected value, `None` when the body is not a document, the pointer finds
/// nothing, the type refuses what it finds, or a GraphQL reply reports errors.
pub(crate) fn select(body: &[u8], selection: &Selection<'_>) -> (Option<Value>, Counts) {
    let mut counts = Counts::default();
    // A root that is both projected and checked for errors is read twice.
    let twice = selection.errors && selection.pointer.first().is_none_or(|t| t == "errors");
    let result = if twice {
        let projected = read(body, &mut counts, |reader| {
            reader.document(&Selection {
                pointer: selection.pointer,
                shape: selection.shape,
                errors: false,
                #[cfg(test)]
                repeat: false,
            })
        });
        let errors = read(body, &mut counts, |reader| reader.errors_only());
        projected.map(|value| value.filter(|_| errors == Ok(false)))
    } else {
        read(body, &mut counts, |reader| reader.document(selection))
    };
    #[cfg(test)]
    let result = if selection.repeat {
        read(body, &mut counts, |reader| reader.document(selection)).and(result)
    } else {
        result
    };
    (result.ok().flatten(), counts)
}

/// One traversal of the body, its work added to `counts` in development builds.
fn read<T>(body: &[u8], counts: &mut Counts, f: impl FnOnce(&mut Reader<'_>) -> T) -> T {
    let mut reader = Reader::new(body);
    let result = f(&mut reader);
    #[cfg(debug_assertions)]
    {
        counts.bytes += reader.json.bytes;
        counts.numbers += reader.counts.numbers;
        counts.values += reader.counts.values;
    }
    let _ = counts;
    result
}

impl<'b> Reader<'b> {
    fn new(body: &'b [u8]) -> Self {
        let limit = body.len().saturating_add(1);
        Reader {
            json: Tokens::new(body.iter().copied(), limit),
            limit,
            lexeme: String::new(),
            #[cfg(debug_assertions)]
            counts: Counts::default(),
        }
    }

    fn document(&mut self, selection: &Selection<'_>) -> Result<Option<Value>, CoreFault> {
        let (value, errors) = self.root(selection)?;
        self.end()?;
        Ok(value.filter(|_| !errors))
    }

    /// The root also answers whether a GraphQL reply carries a nonempty `errors` array,
    /// when its pointer begins with another member.
    fn root(&mut self, selection: &Selection<'_>) -> Result<(Got, bool), CoreFault> {
        if !selection.errors {
            return Ok((self.pointer(selection, 0, 0)?, false));
        }
        self.json.space();
        if self.json.peek() != Some(b'{') {
            self.skip(0)?;
            return Ok((None, false));
        }
        self.open(0)?;
        let names = [selection.pointer[0].as_str(), "errors"];
        let (mut value, mut errors) = (None, false);
        self.members(
            |reader, index| match index {
                Some(0) => {
                    value = reader.pointer(selection, 1, 1)?;
                    Ok(())
                }
                Some(_) => {
                    errors = reader.nonempty_array(1)?;
                    Ok(())
                }
                None => reader.skip(1),
            },
            &names,
        )?;
        Ok((value, errors))
    }

    /// Whether the root is an object whose last `errors` member is a nonempty array.
    fn errors_only(&mut self) -> Result<bool, CoreFault> {
        self.json.space();
        if self.json.peek() != Some(b'{') {
            self.skip(0)?;
        } else {
            self.open(0)?;
            let mut errors = false;
            self.members(
                |reader, index| match index {
                    Some(_) => {
                        errors = reader.nonempty_array(1)?;
                        Ok(())
                    }
                    None => reader.skip(1),
                },
                &["errors"],
            )?;
            self.end()?;
            return Ok(errors);
        }
        self.end()?;
        Ok(false)
    }

    fn end(&mut self) -> Result<(), CoreFault> {
        self.json.space();
        if self.json.peek().is_some() {
            return Err(Bad);
        }
        Ok(())
    }

    /// Descend the pointer from token `level`, then project the shape.
    fn pointer(
        &mut self,
        selection: &Selection<'_>,
        level: usize,
        depth: usize,
    ) -> Result<Got, CoreFault> {
        let Some(token) = selection.pointer.get(level) else {
            return self.project(selection.shape, depth);
        };
        self.json.space();
        match self.json.peek().ok_or(Bad)? {
            b'{' => {
                self.open(depth)?;
                let mut found = None;
                self.members(
                    |reader, index| {
                        if index.is_some() {
                            found = reader.pointer(selection, level + 1, depth + 1)?;
                            Ok(())
                        } else {
                            reader.skip(depth + 1)
                        }
                    },
                    &[token.as_str()],
                )?;
                Ok(found)
            }
            b'[' => {
                self.open(depth)?;
                let at = (token == "0" || !token.starts_with('0'))
                    .then(|| token.parse::<usize>().ok())
                    .flatten();
                let mut found = None;
                self.elements(|reader, i| {
                    if Some(i) == at {
                        found = reader.pointer(selection, level + 1, depth + 1)?;
                        Ok(())
                    } else {
                        reader.skip(depth + 1)
                    }
                })?;
                Ok(found)
            }
            _ => {
                self.skip(depth)?;
                Ok(None)
            }
        }
    }

    /// The value at the cursor as `shape` selects it, as the current engine projects it.
    fn project(&mut self, shape: &Shape, depth: usize) -> Result<Got, CoreFault> {
        self.json.space();
        let next = self.json.peek().ok_or(Bad)?;
        if let (Shape::Option(inner), false) = (shape, next == b'n') {
            return Ok(self.project(inner, depth)?.map(Value::some));
        }
        let value = match (shape, next) {
            (_, b'n') => {
                self.json.literal(b"null")?;
                match shape {
                    Shape::Option(_) => Some(Value::NONE),
                    Shape::Unit => Some(Value::Unit),
                    _ => None,
                }
            }
            (_, b't' | b'f') => {
                let truth = next == b't';
                self.json.literal(if truth { b"true" } else { b"false" })?;
                matches!(shape, Shape::Bool).then_some(Value::Bool(truth))
            }
            (Shape::String, b'"') => Some(Value::str(&self.json.string_bounded(self.limit)?)),
            (_, b'"') => {
                self.json.string(|_| Ok(()))?;
                None
            }
            (_, b'-' | b'0'..=b'9') => {
                let n = self.number()?;
                (matches!(shape, Shape::Number) && n.is_finite()).then_some(Value::Number(n))
            }
            (Shape::List(inner), b'[') => {
                self.open(depth)?;
                let mut items = Some(Vec::new());
                self.elements(|reader, _| {
                    if items.is_none() {
                        return reader.skip(depth + 1);
                    }
                    match reader.project(inner, depth + 1)? {
                        Some(v) => {
                            let list = items.as_mut().unwrap();
                            list.try_reserve(1)?;
                            list.push(v);
                        }
                        None => items = None,
                    }
                    Ok(())
                })?;
                items.map(Value::list)
            }
            (Shape::Record(fields), b'{') => {
                self.open(depth)?;
                let names: Vec<&str> = fields.iter().map(|(name, _)| name.as_str()).collect();
                let mut found: Vec<Option<Got>> = vec![None; fields.len()];
                self.members(
                    |reader, index| match index {
                        Some(i) => {
                            found[i] = Some(reader.project(&fields[i].1, depth + 1)?);
                            Ok(())
                        }
                        None => reader.skip(depth + 1),
                    },
                    &names,
                )?;
                let mut values = Vec::new();
                values.try_reserve(fields.len())?;
                for ((_, shape), found) in fields.iter().zip(found) {
                    match (found, shape) {
                        (Some(Some(v)), _) => values.push(v),
                        (None, Shape::Option(_)) => values.push(Value::NONE),
                        _ => return Ok(None),
                    }
                }
                Some(Value::record(values))
            }
            _ => {
                self.skip(depth)?;
                None
            }
        };
        #[cfg(debug_assertions)]
        {
            self.counts.values += u64::from(value.is_some());
        }
        Ok(value)
    }

    fn open(&mut self, depth: usize) -> Result<(), CoreFault> {
        if depth >= DEPTH {
            return Err(DepthBudgetExceeded);
        }
        self.json.next().map(drop)
    }

    /// Each member of an open object; `index` names which of `names` its key is.
    fn members(
        &mut self,
        mut member: impl FnMut(&mut Self, Option<usize>) -> Result<(), CoreFault>,
        names: &[&str],
    ) -> Result<(), CoreFault> {
        let longest = names.iter().map(|n| n.len()).max().unwrap_or(0);
        if self.json.take(b'}') {
            return Ok(());
        }
        loop {
            let index = self.json.name(names, longest)?;
            self.json.expect(b':')?;
            member(self, index)?;
            if self.json.take(b'}') {
                return Ok(());
            }
            self.json.expect(b',')?;
        }
    }

    fn elements(
        &mut self,
        mut element: impl FnMut(&mut Self, usize) -> Result<(), CoreFault>,
    ) -> Result<(), CoreFault> {
        if self.json.take(b']') {
            return Ok(());
        }
        for i in 0.. {
            element(self, i)?;
            if self.json.take(b']') {
                break;
            }
            self.json.expect(b',')?;
        }
        Ok(())
    }

    fn nonempty_array(&mut self, depth: usize) -> Result<bool, CoreFault> {
        self.json.space();
        if self.json.peek() != Some(b'[') {
            self.skip(depth)?;
            return Ok(false);
        }
        self.open(depth)?;
        let mut any = false;
        self.elements(|reader, _| {
            any = true;
            reader.skip(depth + 1)
        })?;
        Ok(any)
    }

    /// Validate and drop one value.
    fn skip(&mut self, depth: usize) -> Result<(), CoreFault> {
        self.json.space();
        match self.json.peek().ok_or(Bad)? {
            b'"' => self.json.string(|_| Ok(())),
            b'n' => self.json.literal(b"null"),
            b't' => self.json.literal(b"true"),
            b'f' => self.json.literal(b"false"),
            b'-' | b'0'..=b'9' => self.number().map(drop),
            b'[' => {
                self.open(depth)?;
                self.elements(|reader, _| reader.skip(depth + 1))
            }
            b'{' => {
                self.open(depth)?;
                self.members(|reader, _| reader.skip(depth + 1), &[])
            }
            _ => Err(Bad),
        }
    }

    /// One number lexeme, converted once by the current engine's parser.
    fn number(&mut self) -> Result<f64, CoreFault> {
        self.lexeme.clear();
        if self.json.peek() == Some(b'-') {
            self.push()?;
        }
        if self.json.peek() == Some(b'0') {
            self.push()?;
        } else {
            self.digits()?;
        }
        if self.json.peek() == Some(b'.') {
            self.push()?;
            self.digits()?;
        }
        if matches!(self.json.peek(), Some(b'e' | b'E')) {
            self.push()?;
            if matches!(self.json.peek(), Some(b'+' | b'-')) {
                self.push()?;
            }
            self.digits()?;
        }
        #[cfg(debug_assertions)]
        {
            self.counts.numbers += 1;
        }
        let number: serde_json::Number = self.lexeme.parse().map_err(|_| Bad)?;
        number.as_f64().ok_or(Bad)
    }

    fn push(&mut self) -> Result<(), CoreFault> {
        self.lexeme.try_reserve(1)?;
        self.lexeme.push(char::from(self.json.next()?));
        Ok(())
    }

    fn digits(&mut self) -> Result<(), CoreFault> {
        if !self.json.peek().is_some_and(|b| b.is_ascii_digit()) {
            return Err(Bad);
        }
        while self.json.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.push()?;
        }
        Ok(())
    }
}

#[cfg(all(test, debug_assertions))]
mod tests;
