use crate::{refusal, session_refusal};
use exact_game_host::{Record, RecordAnswer, Refusal, MAX_RECORD_BYTES};
use exact_game_session::{
    core::{
        data::{Reader, Shape},
        Publication, Publish,
    },
    PublicationReader, Session,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::{self, Write},
};

/// A publication's name and canonical shape, from the game's declaration.
pub struct Field(&'static str, Shape);

impl Field {
    pub fn of<T: exact_game_session::core::Data>(publication: Publication<T>) -> Self {
        let (name, shape) = publication.shape();
        Self(name, shape)
    }
}

type Values = BTreeMap<String, String>;

#[derive(Default)]
pub(super) struct Publications {
    fields: BTreeMap<&'static str, Shape>,
    /// Declared fields whose shape has no plain form (LLP 1183.011 §2).
    formless: BTreeSet<&'static str>,
    reader: PublicationReader,
    accepted: Values,
    /// Current values the whole record's bound refused, tried again when the
    /// accepted record shrinks.
    waiting: BTreeMap<&'static str, String>,
    bytes: usize,
    record: Record<()>,
    dirty: bool,
    restoring: bool,
}

impl Publications {
    pub(super) fn new(fields: impl IntoIterator<Item = Field>) -> Self {
        let mut new = Self::default();
        for Field(name, shape) in fields {
            if formed(&shape) {
                new.fields.insert(name, shape);
            } else {
                new.formless.insert(name);
            }
        }
        new
    }

    pub(super) fn whole(&mut self) {
        self.record.whole();
    }

    pub(super) fn record(
        &mut self,
        session: &mut Session,
        out: &mut String,
    ) -> Result<RecordAnswer, Refusal> {
        let mut refused = Vec::new();
        if self.restoring && session.arrived() {
            let before = self.accepted.len();
            session
                .read(|sim| {
                    self.accepted
                        .retain(|name, _| sim.looks().has_publication(name))
                })
                .map_err(session_refusal)?;
            self.dirty |= self.accepted.len() != before;
            self.bytes = record_bytes(&self.accepted);
            self.restoring = false;
        }
        let mut changes = BTreeMap::new();
        if !self.fields.is_empty() || !self.formless.is_empty() {
            let Self {
                fields,
                formless,
                reader,
                waiting,
                ..
            } = self;
            session
                .take_publications(reader, &mut |change| {
                    let name = change.name();
                    if formless.contains(name) {
                        if change.value().is_some() {
                            refused.push(Refusal(format!(
                                "{name} has no plain form; publish a record of named plain fields"
                            )));
                        }
                        return;
                    }
                    let Some(shape) = fields.get(name) else {
                        return;
                    };
                    let text = match change.value().map(|value| text(name, shape, value)) {
                        None => None,
                        Some(Ok(text)) => Some(text),
                        Some(Err(why)) => {
                            // A refused value is not current: nothing of it waits.
                            waiting.remove(name);
                            refused.push(why);
                            return;
                        }
                    };
                    changes.insert(name, text);
                })
                .map_err(session_refusal)?;
        }
        // Withdrawals and updates that do not grow come first, so what grows
        // meets the bound after all the room this poll frees.
        let shrinking_from = self.bytes;
        let mut growing = Vec::new();
        for (name, text) in changes {
            self.waiting.remove(name);
            let old = self.accepted.get(name).map(String::len);
            match text {
                None => self.withdraw(name),
                Some(text) if old.is_some_and(|old| text.len() <= old) => {
                    self.accept(name, text);
                }
                Some(text) => growing.push((name, text, true)),
            }
        }
        if self.bytes < shrinking_from {
            let waiting = std::mem::take(&mut self.waiting);
            growing.extend(waiting.into_iter().map(|(name, text)| (name, text, false)));
            growing.sort_unstable_by_key(|(name, ..)| *name);
        }
        for (name, text, changed) in growing {
            let old = self.accepted.get(name).map_or(0, |old| entry(name, old));
            if self.bytes - old + entry(name, &text) < MAX_RECORD_BYTES {
                self.accept(name, text);
                continue;
            }
            if changed {
                refused.push(Refusal(format!(
                    "{name} exceeds the whole record bound; shorten its value"
                )));
            }
            self.waiting.insert(name, text);
        }
        if std::mem::take(&mut self.dirty) {
            self.record.whole();
        }
        let sequence = self
            .record
            .write((), "publications", out, |out| object(&self.accepted, out))?;
        Ok(RecordAnswer { sequence, refused })
    }

    fn accept(&mut self, name: &str, text: String) {
        let old = self.accepted.get(name);
        if old == Some(&text) {
            return;
        }
        self.bytes = self.bytes - old.map_or(0, |old| entry(name, old)) + entry(name, &text);
        self.accepted.insert(name.to_owned(), text);
        self.dirty = true;
    }

    fn withdraw(&mut self, name: &str) {
        if let Some(old) = self.accepted.remove(name) {
            self.bytes -= entry(name, &old);
            self.dirty = true;
        }
    }

    pub(super) fn snapshot(&self) -> Result<Vec<u8>, Refusal> {
        let mut text = Limited::default();
        object(&self.accepted, &mut text)
            .map_err(|_| refusal("shorten the saved publication record"))?;
        Ok(text.0.into_bytes())
    }

    pub(super) fn read_snapshot(&self, bytes: &[u8]) -> Result<Values, Refusal> {
        let bad = || refusal("invalid saved publication record; keep it aside");
        if bytes.len() > MAX_RECORD_BYTES {
            return Err(bad());
        }
        let values: BTreeMap<String, Box<serde_json::value::RawValue>> =
            serde_json::from_slice(bytes).map_err(|_| bad())?;
        let values: Values = values
            .into_iter()
            .filter(|(name, _)| self.fields.contains_key(name.as_str()))
            .map(|(name, value)| (name, value.get().to_owned()))
            .collect();
        let mut text = Limited::default();
        object(&values, &mut text).map_err(|_| bad())?;
        Ok(values)
    }

    pub(super) fn restore(&mut self, values: Values) {
        self.waiting.clear();
        self.bytes = record_bytes(&values);
        self.restoring = !values.is_empty();
        self.accepted = values;
        self.whole();
    }
}

// A member's bytes with its colon and comma; the final comma is replaced by
// the closing brace, and the caller accounts for the opening one.
fn entry(name: &str, value: &str) -> usize {
    let mut key = String::new();
    quoted(name, &mut key).unwrap();
    key.len() + 2 + value.len()
}

fn record_bytes(values: &Values) -> usize {
    values.iter().map(|(name, value)| entry(name, value)).sum()
}

/// A value's plain text, or its refusal by name.
fn text(name: &str, shape: &Shape, value: &Publish) -> Result<String, Refusal> {
    if let Some(why) = value.refusal() {
        return Err(Refusal(format!(
            "{name}.{} exceeds its plain value bound; shorten or correct the value",
            why.0
        )));
    }
    let mut text = Limited::default();
    let mut data = Reader::new(value.bytes());
    plain(shape, &mut data, &mut text)
        .and_then(|()| data.finish().map_err(|_| fmt::Error))
        .map_err(|_| {
            Refusal(format!(
                "{name} cannot be represented as bounded JSON; shorten or correct the value"
            ))
        })?;
    Ok(text.0)
}

/// Whether a shape has a plain form: a record of named fields, a fieldless
/// enum, and what holds only those (LLP 1183.011 §2, as the page's writer reads it).
fn formed(shape: &Shape) -> bool {
    match shape {
        Shape::Seq(item, _) | Shape::Array(item, _) | Shape::Option(item) => formed(item),
        Shape::Record(record) => {
            let numbered = |name: &str| name.bytes().all(|b| b.is_ascii_digit());
            !record.fields.is_empty()
                && !record.fields.iter().all(|field| numbered(field.name))
                && record.fields.iter().all(|field| formed(&field.shape))
        }
        Shape::Enum(e) => e.variants.iter().all(|variant| variant.fields.is_empty()),
        _ => true,
    }
}

#[derive(Default)]
struct Limited(String);

impl Write for Limited {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        if value.len() > MAX_RECORD_BYTES - self.0.len() {
            return Err(fmt::Error);
        }
        self.0.push_str(value);
        Ok(())
    }
}

fn object(values: &Values, out: &mut impl Write) -> fmt::Result {
    out.write_char('{')?;
    for (index, (name, value)) in values.iter().enumerate() {
        if index != 0 {
            out.write_char(',')?;
        }
        quoted(name, out)?;
        out.write_char(':')?;
        out.write_str(value)?;
    }
    out.write_char('}')
}

fn quoted(text: &str, out: &mut impl Write) -> fmt::Result {
    out.write_char('"')?;
    let mut start = 0;
    for (at, ch) in text.char_indices() {
        match ch {
            '"' | '\\' => {
                out.write_str(&text[start..at])?;
                write!(out, "\\{ch}")?;
            }
            '\0'..='\u{1f}' => {
                out.write_str(&text[start..at])?;
                write!(out, "\\u{:04x}", u32::from(ch))?;
            }
            _ => continue,
        }
        start = at + ch.len_utf8();
    }
    out.write_str(&text[start..])?;
    out.write_char('"')
}

fn plain(shape: &Shape, read: &mut Reader<'_>, out: &mut impl Write) -> fmt::Result {
    use Shape::*;
    let bad = |_| fmt::Error;
    macro_rules! number {
        ($method:ident) => {
            write!(out, "{}", read.$method().map_err(bad)?)
        };
    }
    match shape {
        Bool => number!(bool),
        U8 => number!(u8),
        U16 => number!(u16),
        U32 => number!(u32),
        U64 => number!(u64),
        I8 => number!(i8),
        I16 => number!(i16),
        I32 => number!(i32),
        I64 => number!(i64),
        F32 => finite(f64::from(read.f32().map_err(bad)?), out),
        F64 => finite(read.f64().map_err(bad)?, out),
        Str(_) => quoted(read.str().map_err(bad)?, out),
        Seq(item, _) => items(item, read.u32().map_err(bad)?, read, out),
        Array(item, count) => items(item, *count, read, out),
        Option(item) if read.bool().map_err(bad)? => plain(item, read, out),
        Option(_) => out.write_str("null"),
        Record(record) => {
            out.write_char('{')?;
            for (at, field) in record.fields.iter().enumerate() {
                if at != 0 {
                    out.write_char(',')?;
                }
                quoted(field.name, out)?;
                out.write_char(':')?;
                plain(&field.shape, read, out)?;
            }
            out.write_char('}')
        }
        Enum(e) => {
            let tag = read.u32().map_err(bad)?;
            let variant = e
                .variants
                .iter()
                .find(|row| row.tag == tag)
                .ok_or(fmt::Error)?;
            if !variant.fields.is_empty() {
                return Err(fmt::Error);
            }
            quoted(variant.name, out)
        }
    }
}

fn finite(value: f64, out: &mut impl Write) -> fmt::Result {
    if !value.is_finite() {
        return Err(fmt::Error);
    }
    write!(out, "{value}")
}

fn items(shape: &Shape, count: u32, read: &mut Reader<'_>, out: &mut impl Write) -> fmt::Result {
    out.write_char('[')?;
    for index in 0..count {
        if index != 0 {
            out.write_char(',')?;
        }
        plain(shape, read, out)?;
    }
    out.write_char(']')
}
