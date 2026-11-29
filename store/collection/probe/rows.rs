use exact_collection_api::{
    Anchor, Apart, Collection, Cut, Demand, Descriptor, Field, Holding, Identity, Located,
    Position, Projection, Row, Scalar, Source, Span, Value, APART,
};
use std::{ops::Range, str::FromStr};

pub(super) const COLLECTION: u32 = 1;
pub(super) const SOURCE: u32 = 1;
pub(super) const SMALL: usize = 100;
pub(super) const LARGE: usize = 16_384;

const fn field(number: u32, scalar: Scalar, apart: Option<Apart>) -> Field {
    Field {
        number,
        scalar,
        nullable: false,
        apart,
    }
}

// One collection: an id key and order, a version number and a body.
macro_rules! schema {
    ($body:expr) => {
        Descriptor {
            sources: &[Source {
                id: SOURCE,
                collections: &[COLLECTION],
            }],
            collections: &[Collection {
                id: COLLECTION,
                holding: Holding::Windowed,
                shape: 1,
                version: 1,
                fields: &[
                    field(1, Scalar::Text, None),
                    field(2, Scalar::Unsigned, None),
                    field(3, Scalar::Bytes, $body),
                ],
                primary: &[1],
                order: &[Projection {
                    field: 1,
                    descending: false,
                }],
                prefix_len: 0,
            }],
        }
    };
}

static INLINE: Descriptor<'static> = schema!(None);
static APART_BODY: Descriptor<'static> = schema!(APART);

/// Whether the body field is stored in the record or apart under its own key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    Inline,
    Apart,
}

impl Layout {
    pub const ALL: [Self; 2] = [Self::Inline, Self::Apart];

    pub fn name(self) -> &'static str {
        match self {
            Self::Inline => "inline",
            Self::Apart => "apart",
        }
    }

    pub fn schema(self) -> &'static Descriptor<'static> {
        match self {
            Self::Inline => &INLINE,
            Self::Apart => &APART_BODY,
        }
    }
}

impl FromStr for Layout {
    type Err = &'static str;

    fn from_str(word: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|layout| layout.name() == word)
            .ok_or("use layout inline or apart")
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Shape {
    Small,
    Large,
    Mixed,
}

impl Shape {
    pub fn name(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Large => "large",
            Self::Mixed => "mixed",
        }
    }

    fn body_size(self, id: usize) -> usize {
        match self {
            Self::Small => SMALL,
            Self::Large => LARGE,
            Self::Mixed if id % 2 == 0 => SMALL,
            Self::Mixed => LARGE,
        }
    }

    pub fn chunk(self, pages: bool) -> usize {
        match (self, pages) {
            (Self::Small, _) => 1_000,
            (Self::Large, _) => 200,
            (Self::Mixed, false) => 350,
            (Self::Mixed, true) => 480,
        }
    }
}

impl FromStr for Shape {
    type Err = &'static str;

    fn from_str(word: &str) -> Result<Self, Self::Err> {
        match word {
            "small" => Ok(Self::Small),
            "large" => Ok(Self::Large),
            "mixed" => Ok(Self::Mixed),
            _ => Err("use shape small, large or mixed"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edit {
    Field,
    Body,
    Resize,
    Same,
}

impl Edit {
    pub const ALL: [Self; 4] = [Self::Field, Self::Body, Self::Resize, Self::Same];

    pub fn name(self) -> &'static str {
        match self {
            Self::Field => "field",
            Self::Body => "body",
            Self::Resize => "resize",
            Self::Same => "same",
        }
    }
}

impl FromStr for Edit {
    type Err = &'static str;

    fn from_str(word: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|edit| edit.name() == word)
            .ok_or("use edit field, body, resize or same")
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Version {
    number: u64,
    body: u32,
    extra: usize,
}

impl Version {
    pub fn edit(&mut self, kind: Edit, id: usize) {
        match kind {
            Edit::Field => self.number += 1,
            Edit::Body | Edit::Resize => {
                self.body += 1;
                if kind == Edit::Resize {
                    self.extra = if self.extra == 0 { id % 16 + 1 } else { 0 };
                }
            }
            Edit::Same => {}
        }
    }

    pub fn row(self, shape: Shape, id: usize) -> Row {
        let plain = (id % 251) as u8;
        let mut body = vec![plain; shape.body_size(id) + self.extra];
        if self.body != 0 {
            // Alternate disjoint, nonzero masks so each replacement changes every byte.
            let group = (self.body % 2) as u8 * 127;
            for (offset, byte) in body.iter_mut().enumerate() {
                let pattern = (id as u32)
                    .wrapping_add(self.body.rotate_right((offset % 4) as u32 * 8))
                    .wrapping_add(offset as u32);
                *byte ^= group + 1 + (pattern % 127) as u8;
            }
        }
        Row {
            shape: 1,
            version: 1,
            fields: vec![text(id), Value::Unsigned(self.number), Value::Bytes(body)],
        }
    }
}

fn text(id: usize) -> Value {
    Value::Text(format!("{id:08}"))
}

pub(super) fn key(id: usize) -> [Value; 1] {
    [text(id)]
}

fn position(id: usize) -> Position {
    Position {
        order: key(id).into(),
        key: key(id).into(),
    }
}

pub(super) fn span(ids: Range<usize>, rows: usize) -> Span {
    let lo = if ids.start == 0 {
        Cut::Low
    } else {
        Cut::Before(position(ids.start))
    };
    let hi = if ids.end == rows {
        Cut::High
    } else {
        Cut::Before(position(ids.end))
    };
    Span {
        prefix: vec![],
        lo,
        hi,
    }
}

pub(super) fn demand(first: usize, width: usize) -> Demand {
    Demand {
        collection: COLLECTION,
        prefix: vec![],
        anchor: Anchor::At(Located {
            identity: Identity {
                collection: COLLECTION,
                key: key(first).into(),
            },
            position: position(first),
        }),
        before: 0,
        after: (width - 1).try_into().unwrap(),
        velocity_rows_per_second: 0.0,
    }
}
