//! K2's grammar (LLP 1183.004) over the tokens of [`crate::lex`]: parts, entities,
//! components, includes, table rows and values. A line the grammar refuses is
//! reported and passed over, so one fault does not hide the rest of a file.

use crate::lex::{Tok, Token};
use crate::{Fault, Pos, Seed, Seeds, ENTITY_NESTING, KEY_SEGMENTS, REFERENCE_KEYS};
use crate::{TYPE_SEGMENTS, VALUE_NESTING};

/// A word or a name, where it was written.
#[derive(Clone, Debug)]
pub struct Name {
    pub text: String,
    pub at: Pos,
}

#[derive(Debug)]
pub enum Kind {
    Scene,
    /// A prefab, with its parameter record's type if it names one.
    Prefab(Option<Name>),
    /// A table, with its row type.
    Table(Name),
    Looks(Name),
}

#[derive(Debug)]
pub struct Part {
    pub kind: Kind,
    pub name: Name,
    pub items: Vec<Item>,
    pub rows: Vec<(Name, Value)>,
}

#[derive(Debug)]
pub enum Item {
    Entity(Entity),
    Use(Use),
}

#[derive(Debug)]
pub struct Entity {
    pub key: Option<Name>,
    pub at: Pos,
    pub components: Vec<(Name, Option<Value>)>,
    pub children: Vec<Item>,
}

#[derive(Debug)]
pub struct Use {
    pub name: Name,
    pub key: Name,
    pub record: Option<Value>,
}

#[derive(Clone, Debug)]
pub struct Value {
    pub at: Pos,
    /// Its bytes in the file, from the first to past the last.
    pub span: (usize, usize),
    pub v: V,
}

/// A value as written; what it means is read from the shape it fills.
#[derive(Clone, Debug)]
pub enum V {
    /// A number, a duration, `true`, `none`, or a variant with no payload.
    Word(String),
    /// `-` and a word.
    Neg(String),
    Str(String),
    /// `@path`, or `@` alone.
    Ref(Option<String>),
    Param(String),
    Color(String),
    Tuple(Vec<Value>),
    List(Vec<Value>),
    Record(Vec<(Name, Value)>),
    /// A word and its payload: `some(…)`, `turn(…)`, `Box { … }`.
    Call(String, Box<Value>),
}

/// An identifier, K2's `ident`: a letter or `_`, then letters, digits and `_`.
pub(crate) fn is_ident(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A key, K2's `key`: segments of an identifier or digits, joined by `.`, at
/// most [`KEY_SEGMENTS`] of them.
pub(crate) fn is_key(text: &str, seeds: Seeds) -> bool {
    let segment = |s: &str| is_ident(s) || (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()));
    let within = text.split('.').nth(KEY_SEGMENTS as usize).is_none();
    text.split('.').all(segment) && (within || seeds.has(Seed::SegmentsUnbounded))
}

/// What a refusal of a key says to write.
pub(crate) fn key_fix() -> String {
    format!("write at most {KEY_SEGMENTS} segments of letters, digits and `_`, joined by `.`")
}

/// Whether `text` is one value of K2's grammar and nothing more: no comment
/// after it, no second value, nothing the lexer refuses.
pub(crate) fn alone(text: &str) -> bool {
    parsed_value(text).is_some()
}

pub(crate) fn parsed_value(text: &str) -> Option<Value> {
    let mut faults = Vec::new();
    let tokens = crate::lex::lex(text, &mut faults, Seeds::default());
    let mut p = Parser {
        tokens,
        i: 0,
        faults: &mut faults,
        part: String::new(),
        seeds: Seeds::default(),
        nest: 0,
        entities: 0,
        joined: 0,
    };
    let value = p.value().ok()?;
    (value.span == (0, text.len()) && faults.is_empty()).then_some(value)
}

/// The parts of one file's tokens, and the bytes written joining names' segments.
pub fn parse(tokens: Vec<Token>, faults: &mut Vec<(Pos, Fault)>, seeds: Seeds) -> (Vec<Part>, u64) {
    let mut p = Parser {
        tokens,
        i: 0,
        faults,
        part: String::new(),
        seeds,
        nest: 0,
        entities: 0,
        joined: 0,
    };
    let mut parts = Vec::new();
    while !p.is(&Tok::End) {
        match p.part() {
            Ok(Some(part)) => parts.push(part),
            Ok(None) => {}
            Err(()) => p.recover(),
        }
    }
    (parts, p.joined)
}

type Got<T> = Result<T, ()>;

struct Parser<'f> {
    tokens: Vec<Token>,
    i: usize,
    faults: &'f mut Vec<(Pos, Fault)>,
    /// The part being read, which a fault in it names.
    part: String,
    seeds: Seeds,
    /// The brackets open around the value being read.
    nest: u32,
    /// The entities open around the line being read.
    entities: u32,
    joined: u64,
}

fn shown(tok: &Tok) -> String {
    match tok {
        Tok::Word(w) => format!("`{w}`"),
        Tok::Str(_) => "a string".into(),
        Tok::Punct(c) => format!("`{c}`"),
        Tok::Nl => "the end of the line".into(),
        Tok::Indent => "an indented line".into(),
        Tok::Dedent | Tok::End => "the end of the block".into(),
    }
}

impl Parser<'_> {
    fn tok(&self) -> &Tok {
        &self.tokens[self.i].tok
    }

    fn at(&self) -> Pos {
        self.tokens[self.i].at
    }

    fn is(&self, tok: &Tok) -> bool {
        self.tok() == tok
    }

    fn next(&mut self) -> Token {
        let t = self.tokens[self.i].clone();
        self.i += (t.tok != Tok::End) as usize;
        t
    }

    fn fail<T>(&mut self, fix: &str) -> Got<T> {
        let found = shown(self.tok());
        let fault = Fault::syntax(&found, fix).at(self.part.clone());
        self.faults.push((self.at(), fault));
        Err(())
    }

    /// Passes over the rest of a refused line and any block under it.
    fn recover(&mut self) {
        while !matches!(self.tok(), Tok::Nl | Tok::End | Tok::Dedent | Tok::Indent) {
            self.next();
        }
        if self.is(&Tok::Nl) {
            self.next();
        }
        if self.is(&Tok::Indent) {
            self.skip_block();
        } else if self.is(&Tok::Dedent) && self.i > 0 && self.tokens[self.i - 1].tok != Tok::Nl {
            self.next();
        }
    }

    fn skip_block(&mut self) {
        let mut depth = 0;
        loop {
            match self.next().tok {
                Tok::Indent => depth += 1,
                Tok::Dedent => depth -= 1,
                Tok::End => return,
                _ => {}
            }
            if depth == 0 {
                return;
            }
        }
    }

    fn punct(&mut self, c: char, fix: &str) -> Got<()> {
        if self.is(&Tok::Punct(c)) {
            self.next();
            return Ok(());
        }
        self.fail(fix)
    }

    fn word(&mut self, fix: &str) -> Got<Name> {
        let at = self.at();
        match self.tok().clone() {
            Tok::Word(text) => {
                self.next();
                Ok(Name { text, at })
            }
            _ => self.fail(fix),
        }
    }

    /// A word that is K2's `ident`, or with `key`, its `key`.
    fn ident(&mut self, fix: &str, key: bool) -> Got<Name> {
        let unchecked = self.seeds.has(Seed::NamesUnchecked);
        match self.tok() {
            Tok::Word(w) if is_ident(w) || (key && is_key(w, self.seeds)) || unchecked => {
                self.word(fix)
            }
            _ => self.fail(fix),
        }
    }

    fn line_end(&mut self) -> Got<()> {
        if matches!(self.tok(), Tok::Nl | Tok::End) {
            self.next();
            return Ok(());
        }
        self.fail("end the line here")
    }

    /// Appends `sep` and `next` to a name being joined; under the seed, writes the
    /// whole name again.
    fn join(&mut self, name: &mut String, sep: &str, next: &str) {
        if self.seeds.has(Seed::SegmentsUnbounded) {
            *name = format!("{name}{sep}{next}");
            self.joined += name.len() as u64;
            return;
        }
        self.joined += (sep.len() + next.len()) as u64;
        name.push_str(sep);
        name.push_str(next);
    }

    /// Whether a name already of `n` segments may have another: if not, it is
    /// refused at the segment past its ceiling, `most`.
    fn within(&mut self, n: u32, most: u32, id: &'static str, what: [&str; 2]) -> Got<()> {
        if n < most || self.seeds.has(Seed::SegmentsUnbounded) {
            return Ok(());
        }
        let [what, unit] = what;
        let message = format!("{what} more than {most} {unit}, the ceiling of its {unit}");
        let fault = Fault::new(id, message, format!("write at most {most} {unit}"));
        let fault = fault.expected(format!("at most {most} {unit}"));
        self.faults.push((self.at(), fault.at(self.part.clone())));
        Err(())
    }

    /// A type: a word, or words joined by `::`.
    fn ty(&mut self) -> Got<Name> {
        let mut name = self.ident("write a type's name", false)?;
        let mut n = 1;
        while self.is(&Tok::Punct(':')) && self.tokens[self.i + 1].tok == Tok::Punct(':') {
            self.i += 2;
            self.within(
                n,
                TYPE_SEGMENTS,
                "K-syntax",
                ["the type's path has", "segments"],
            )?;
            let next = self.ident("write the type after `::`", false)?;
            self.join(&mut name.text, "::", &next.text);
            n += 1;
        }
        Ok(name)
    }

    fn part(&mut self) -> Got<Option<Part>> {
        if matches!(self.tok(), Tok::Nl | Tok::Dedent) {
            self.next();
            return Ok(None);
        }
        let head = self.word("begin a part with `scene`, `prefab`, `table`, `looks` or `tiles`")?;
        let kind = match head.text.as_str() {
            "scene" => Kind::Scene,
            "prefab" => Kind::Prefab(None),
            "table" | "looks" => {
                let of = self.word("write `table of` and a row type")?;
                if of.text != "of" {
                    self.i -= 1;
                    return self.fail("write `table of` and a row type");
                }
                let ty = self.ty()?;
                if head.text == "looks" {
                    Kind::Looks(ty)
                } else {
                    Kind::Table(ty)
                }
            }
            "tiles" => {
                self.faults.push((head.at, Fault::reserved()));
                self.i -= 1;
                return Err(());
            }
            _ => {
                self.i -= 1;
                return self
                    .fail("begin a part with `scene`, `prefab`, `table`, `looks` or `tiles`");
            }
        };
        let (kind, name) = match kind {
            Kind::Table(ty) => (Kind::Table(ty.clone()), ty),
            Kind::Looks(ty) => (Kind::Looks(ty.clone()), ty),
            Kind::Prefab(_) => {
                let name = self.ident("name the prefab", false)?;
                let mut params = None;
                if self.is(&Tok::Punct('(')) {
                    self.next();
                    params = Some(self.ty()?);
                    self.punct(')', "close the parameter type with `)`")?;
                }
                (Kind::Prefab(params), name)
            }
            Kind::Scene => (Kind::Scene, self.ident("name the scene", false)?),
        };
        self.part = match &kind {
            Kind::Scene => format!("scene {}", name.text),
            Kind::Prefab(_) => format!("prefab {}", name.text),
            Kind::Table(ty) => format!("table of {}", ty.text),
            Kind::Looks(ty) => format!("looks of {}", ty.text),
        };
        self.line_end()?;
        let mut part = Part {
            kind,
            name,
            items: Vec::new(),
            rows: Vec::new(),
        };
        if !self.is(&Tok::Indent) {
            return Ok(Some(part));
        }
        self.next();
        while !matches!(self.tok(), Tok::Dedent | Tok::End) {
            let line = match part.kind {
                Kind::Table(_) | Kind::Looks(_) => self.row().map(|row| part.rows.push(row)),
                _ => self.item().map(|item| part.items.push(item)),
            };
            if line.is_err() {
                self.recover();
            }
        }
        self.next();
        Ok(Some(part))
    }

    fn row(&mut self) -> Got<(Name, Value)> {
        let key = self.word("write the row's key")?;
        let value = self.value()?;
        self.line_end()?;
        Ok((key, value))
    }

    /// A line of a scene, a prefab or an entity: an entity with its block, an
    /// include, or (under an entity) a component.
    fn item(&mut self) -> Got<Item> {
        let at = self.at();
        let head = self.ty()?;
        match head.text.as_str() {
            "entity" => {
                let unchecked = self.seeds.has(Seed::EntityNestingUnchecked);
                if self.entities >= ENTITY_NESTING && !unchecked {
                    let message = format!(
                        "the entity nests deeper than {ENTITY_NESTING}, the ceiling of an entity's nesting"
                    );
                    let fix = "nest it shallower, or attach it from Rust";
                    let fault = Fault::new("K-syntax", message, fix.into());
                    let fault = fault.expected(format!("at most {ENTITY_NESTING} nested entities"));
                    self.faults.push((at, fault.at(self.part.clone())));
                    return Err(());
                }
                let key = match self.tok() {
                    Tok::Word(_) => Some(self.word("")?),
                    _ => None,
                };
                self.line_end()?;
                let mut e = Entity {
                    key,
                    at,
                    components: Vec::new(),
                    children: Vec::new(),
                };
                if self.is(&Tok::Indent) {
                    self.next();
                    self.entities += 1;
                    while !matches!(self.tok(), Tok::Dedent | Tok::End) {
                        match self.member() {
                            Ok(Member::Item(item)) => e.children.push(item),
                            Ok(Member::Component(c)) => e.components.push(c),
                            Ok(Member::Nothing) => {}
                            Err(()) => self.recover(),
                        }
                    }
                    self.entities -= 1;
                    self.next();
                }
                Ok(Item::Entity(e))
            }
            "use" => {
                let name = self.ident("name the prefab or scene to include", false)?;
                let key = self.word("give the include a key")?;
                let record = match self.tok() {
                    Tok::Punct('{') => Some(self.value()?),
                    _ => None,
                };
                self.line_end()?;
                Ok(Item::Use(Use { name, key, record }))
            }
            _ => {
                self.faults.push((
                    at,
                    Fault::syntax(
                        &format!("`{}`", head.text),
                        "write a component under an `entity`",
                    )
                    .at(self.part.clone()),
                ));
                Err(())
            }
        }
    }

    fn member(&mut self) -> Got<Member> {
        match self.tok() {
            Tok::Nl => {
                self.next();
                return Ok(Member::Nothing);
            }
            Tok::Word(w) if w == "entity" || w == "use" => return Ok(Member::Item(self.item()?)),
            _ => {}
        }
        let ty = self.ty()?;
        let value = match self.tok() {
            Tok::Nl | Tok::End => None,
            _ => Some(self.value()?),
        };
        self.line_end()?;
        Ok(Member::Component((ty, value)))
    }

    fn value(&mut self) -> Got<Value> {
        let (at, before, from) = (self.at(), self.i, self.tokens[self.i].span.0);
        let v = match self.next().tok {
            Tok::Word(w) => match self.tok() {
                Tok::Punct('(' | '{') => V::Call(w, Box::new(self.value()?)),
                _ => V::Word(w),
            },
            Tok::Str(s) => V::Str(s),
            Tok::Punct('-') => V::Neg(self.word("write a number after `-`")?.text),
            Tok::Punct('$') => {
                V::Param(self.ident("name a parameter field after `$`", false)?.text)
            }
            Tok::Punct('#') => V::Color(self.word("write a colour's hex digits after `#`")?.text),
            Tok::Punct('@') => match self.tok() {
                Tok::Word(_) => {
                    let mut path = self.ident(&key_fix(), true)?.text;
                    let mut n = 1;
                    while self.is(&Tok::Punct('/')) {
                        self.next();
                        self.within(n, REFERENCE_KEYS, "K-ref", ["the reference names", "keys"])?;
                        let key = self.ident(&key_fix(), true)?;
                        self.join(&mut path, "/", &key.text);
                        n += 1;
                    }
                    V::Ref(Some(path))
                }
                _ => V::Ref(None),
            },
            Tok::Punct(open @ ('(' | '[' | '{')) => {
                let unchecked = self.seeds.has(Seed::ValueNestingUnchecked);
                if self.nest >= VALUE_NESTING && !unchecked {
                    let message = format!(
                        "the value nests deeper than {VALUE_NESTING} brackets, the ceiling of a value's nesting"
                    );
                    let fix = "write it shallower: no shape a description holds is deeper";
                    let fault = Fault::new("K-syntax", message, fix.into());
                    let fault = fault.expected(format!("at most {VALUE_NESTING} nested brackets"));
                    self.faults.push((at, fault.at(self.part.clone())));
                    return Err(());
                }
                self.nest += 1;
                let inner = self.bracketed(open);
                self.nest -= 1;
                inner?
            }
            _ => {
                self.i = before;
                return self.fail("write a value");
            }
        };
        let to = self.tokens[self.i - 1].span.1 - self.seeds.has(Seed::SpanShort) as usize;
        Ok(Value {
            at,
            span: (from, to),
            v,
        })
    }

    /// What a bracket holds, its opening bracket read: values by position, a
    /// list, or a record.
    fn bracketed(&mut self, open: char) -> Got<V> {
        match open {
            '(' => Ok(V::Tuple(self.items(')')?)),
            '[' => Ok(V::List(self.items(']')?)),
            _ => {
                let mut fields = Vec::new();
                while !self.is(&Tok::Punct('}')) {
                    let name =
                        self.ident("write a field's name, or close the record with `}`", false)?;
                    self.punct(':', "write `:` after a field's name")?;
                    fields.push((name, self.value()?));
                    if !self.is(&Tok::Punct('}')) {
                        self.punct(',', "separate fields with `,`")?;
                    }
                }
                self.next();
                Ok(V::Record(fields))
            }
        }
    }

    /// Values up to `close`, separated by commas, with one after the last allowed.
    fn items(&mut self, close: char) -> Got<Vec<Value>> {
        let mut out = Vec::new();
        while !self.is(&Tok::Punct(close)) {
            out.push(self.value()?);
            if !self.is(&Tok::Punct(close)) {
                self.punct(
                    ',',
                    &format!("separate values with `,`, or close with `{close}`"),
                )?;
            }
        }
        self.next();
        Ok(out)
    }
}

enum Member {
    Item(Item),
    Component((Name, Option<Value>)),
    Nothing,
}
