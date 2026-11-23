//! The description of an encoded value: what a save's header holds for each type, and
//! what renders a value, or the first difference between two, from bytes alone.

use crate::codec::{DecodeError, Hasher, Reader, Wire, Writer};
use std::fmt::Write as _;

/// How a value is laid out in the canonical encoding.
///
/// A shape decoded from a save has no names; ids and tags are its identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    Bool,
    U8,
    U16,
    U32,
    U64,
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
    /// A length, then UTF-8.
    Str,
    /// A count, then that many items.
    Seq(Box<Shape>),
    /// Exactly this many items, with no count.
    Array(Box<Shape>, u32),
    /// A flag, then the value when the flag is set.
    Option(Box<Shape>),
    Record(Record),
    Enum(Enum),
}

/// A struct: its fields in the order they are written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub id: u64,
    pub name: &'static str,
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub tag: u32,
    pub name: &'static str,
    pub shape: Shape,
}

/// An enum: a `u32` variant tag, then that variant's fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Enum {
    pub id: u64,
    pub name: &'static str,
    pub variants: Vec<Variant>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variant {
    pub tag: u32,
    pub name: &'static str,
    pub fields: Vec<Field>,
}

/// The id under which one variant's fields are recorded, as a record's are.
pub fn variant_id(enum_id: u64, tag: u32) -> u64 {
    let mut h = Hasher::new();
    h.u64(enum_id);
    h.u64(tag as u64);
    h.finish()
}

const LEAVES: [Shape; 12] = [
    Shape::Bool,
    Shape::U8,
    Shape::U16,
    Shape::U32,
    Shape::U64,
    Shape::I8,
    Shape::I16,
    Shape::I32,
    Shape::I64,
    Shape::F32,
    Shape::F64,
    Shape::Str,
];

fn encode_fields(fields: &[Field], w: &mut Writer) {
    w.len(fields.len());
    for f in fields {
        w.u32(f.tag);
        f.shape.encode(w);
    }
}

fn decode_fields(r: &mut Reader) -> Result<Vec<Field>, DecodeError> {
    (0..r.count()?)
        .map(|_| {
            Ok(Field {
                tag: r.u32()?,
                name: "",
                shape: Shape::decode(r)?,
            })
        })
        .collect()
}

fn label(out: &mut String, name: &str, tag: u32) {
    if name.is_empty() {
        let _ = write!(out, "{tag}");
    } else {
        out.push_str(name);
    }
}

impl Shape {
    /// The shape as a save's header holds it: kinds, ids and tags, and no names.
    pub fn encode(&self, w: &mut Writer) {
        if let Some(kind) = LEAVES.iter().position(|leaf| leaf == self) {
            return w.u8(kind as u8);
        }
        match self {
            Shape::Seq(item) => {
                w.u8(12);
                item.encode(w);
            }
            Shape::Array(item, n) => {
                w.u8(13);
                w.u32(*n);
                item.encode(w);
            }
            Shape::Option(item) => {
                w.u8(14);
                item.encode(w);
            }
            Shape::Record(record) => {
                w.u8(15);
                w.u64(record.id);
                encode_fields(&record.fields, w);
            }
            Shape::Enum(e) => {
                w.u8(16);
                w.u64(e.id);
                w.len(e.variants.len());
                for v in &e.variants {
                    w.u32(v.tag);
                    encode_fields(&v.fields, w);
                }
            }
            _ => unreachable!("every leaf is in LEAVES"),
        }
    }

    pub fn decode(r: &mut Reader) -> Result<Shape, DecodeError> {
        let at = r.position();
        let kind = r.u8()? as usize;
        if let Some(leaf) = LEAVES.get(kind) {
            return Ok(leaf.clone());
        }
        Ok(match kind {
            12 => Shape::Seq(Box::new(Shape::decode(r)?)),
            13 => {
                let n = r.u32()?;
                Shape::Array(Box::new(Shape::decode(r)?), n)
            }
            14 => Shape::Option(Box::new(Shape::decode(r)?)),
            15 => Shape::Record(Record {
                id: r.u64()?,
                name: "",
                fields: decode_fields(r)?,
            }),
            16 => {
                let id = r.u64()?;
                let variants = (0..r.count()?)
                    .map(|_| {
                        Ok(Variant {
                            tag: r.u32()?,
                            name: "",
                            fields: decode_fields(r)?,
                        })
                    })
                    .collect::<Result<_, DecodeError>>()?;
                Shape::Enum(Enum {
                    id,
                    name: "",
                    variants,
                })
            }
            _ => {
                return Err(DecodeError::Invalid {
                    at,
                    what: "a shape",
                })
            }
        })
    }

    /// Checks that a value saved in this shape decodes as `current`, and adds to
    /// `wire` each record whose saved field tags differ from the ones declared now.
    ///
    /// A field added since is accepted here and settled when a row is decoded. A
    /// field removed, a field or variant of another shape, and a variant whose fields
    /// changed are refused: each needs a migration.
    pub fn evolved(&self, current: &Shape, ty: u64, wire: &mut Wire) -> Result<(), DecodeError> {
        let fields = |ty: u64, saved: &[Field], now: &[Field], wire: &mut Wire| {
            for f in saved {
                let found = now.iter().find(|n| n.tag == f.tag);
                let found = found.ok_or(DecodeError::UnknownField { ty, tag: f.tag })?;
                f.shape.evolved(&found.shape, ty, wire)?;
            }
            Ok(saved.iter().map(|f| f.tag).ne(now.iter().map(|f| f.tag)))
        };
        match (self, current) {
            (Shape::Seq(a), Shape::Seq(b)) | (Shape::Option(a), Shape::Option(b)) => {
                a.evolved(b, ty, wire)
            }
            (Shape::Array(a, n), Shape::Array(b, m)) if n == m => a.evolved(b, ty, wire),
            (Shape::Record(a), Shape::Record(b)) if a.id == b.id => {
                if fields(a.id, &a.fields, &b.fields, wire)? {
                    let tags: Vec<u32> = a.fields.iter().map(|f| f.tag).collect();
                    wire.record(a.id, &tags);
                }
                Ok(())
            }
            (Shape::Enum(a), Shape::Enum(b)) if a.id == b.id => {
                for v in &a.variants {
                    let found = b.variants.iter().find(|n| n.tag == v.tag);
                    let found = found.ok_or(DecodeError::UnknownVariant {
                        ty: a.id,
                        tag: v.tag,
                    })?;
                    if fields(variant_id(a.id, v.tag), &v.fields, &found.fields, wire)? {
                        return Err(DecodeError::Reshaped { ty: a.id });
                    }
                }
                Ok(())
            }
            (a, b) if a == b => Ok(()),
            _ => Err(DecodeError::Reshaped { ty }),
        }
    }

    fn leaf(&self, r: &mut Reader, out: &mut String) -> Result<bool, DecodeError> {
        let _ = match self {
            Shape::Bool => write!(out, "{}", r.bool()?),
            Shape::U8 => write!(out, "{}", r.u8()?),
            Shape::U16 => write!(out, "{}", r.u16()?),
            Shape::U32 => write!(out, "{}", r.u32()?),
            Shape::U64 => write!(out, "{}", r.u64()?),
            Shape::I8 => write!(out, "{}", r.i8()?),
            Shape::I16 => write!(out, "{}", r.i16()?),
            Shape::I32 => write!(out, "{}", r.i32()?),
            Shape::I64 => write!(out, "{}", r.i64()?),
            Shape::F32 => write!(out, "{:?}", r.f32()?),
            Shape::F64 => write!(out, "{:?}", r.f64()?),
            Shape::Str => write!(out, "{:?}", r.str()?),
            _ => return Ok(false),
        };
        Ok(true)
    }

    /// Advances over one value without rendering its names or values.
    #[rustfmt::skip]
    pub fn skip(&self, r: &mut Reader) -> Result<(), DecodeError> {
        match self {
            Shape::Bool => { r.bool()?; } Shape::U8 => { r.u8()?; } Shape::U16 => { r.u16()?; }
            Shape::U32 => { r.u32()?; } Shape::U64 => { r.u64()?; } Shape::I8 => { r.i8()?; }
            Shape::I16 => { r.i16()?; } Shape::I32 => { r.i32()?; } Shape::I64 => { r.i64()?; }
            Shape::F32 => { r.f32()?; } Shape::F64 => { r.f64()?; } Shape::Str => { r.str()?; }
            Shape::Seq(item) => for _ in 0..r.count()? { item.skip(r)?; }, Shape::Array(item, n) => for _ in 0..*n { item.skip(r)?; },
            Shape::Option(item) => if r.bool()? { item.skip(r)?; }, Shape::Record(record) => for field in &record.fields { field.shape.skip(r)?; },
            Shape::Enum(e) => for field in &Self::variant(e, r)?.fields { field.shape.skip(r)?; },
        } Ok(())
    }

    fn variant<'s>(e: &'s Enum, r: &mut Reader) -> Result<&'s Variant, DecodeError> {
        let tag = r.u32()?;
        let found = e.variants.iter().find(|v| v.tag == tag);
        found.ok_or(DecodeError::UnknownVariant { ty: e.id, tag })
    }

    /// Reads one value of this shape and writes it as text.
    pub fn render(&self, r: &mut Reader, out: &mut String) -> Result<(), DecodeError> {
        if self.leaf(r, out)? {
            return Ok(());
        }
        let fields = |fields: &[Field], r: &mut Reader, out: &mut String| {
            out.push('{');
            for (i, f) in fields.iter().enumerate() {
                out.push_str(if i == 0 { "" } else { ", " });
                label(out, f.name, f.tag);
                out.push_str(": ");
                f.shape.render(r, out)?;
            }
            out.push('}');
            Ok(())
        };
        match self {
            Shape::Seq(item) | Shape::Array(item, _) => {
                let n = if let Shape::Array(_, n) = self {
                    *n as usize
                } else {
                    r.count()?
                };
                out.push('[');
                for i in 0..n {
                    out.push_str(if i == 0 { "" } else { ", " });
                    item.render(r, out)?;
                }
                out.push(']');
                Ok(())
            }
            Shape::Option(item) => match r.bool()? {
                true => item.render(r, out),
                false => {
                    out.push_str("none");
                    Ok(())
                }
            },
            Shape::Record(record) => fields(&record.fields, r, out),
            Shape::Enum(e) => {
                let v = Self::variant(e, r)?;
                label(out, v.name, v.tag);
                if v.fields.is_empty() {
                    Ok(())
                } else {
                    fields(&v.fields, r, out)
                }
            }
            _ => unreachable!("leaves were rendered above"),
        }
    }

    /// Reads one value of this shape from each reader and reports the first place
    /// they differ: the field tags leading to it in `path`, and both values as text.
    pub fn first_difference(
        &self,
        a: &mut Reader,
        b: &mut Reader,
        path: &mut Vec<u32>,
    ) -> Result<Option<(String, String)>, DecodeError> {
        let differ = |x: String, y: String| Ok((x != y).then_some((x, y)));
        let within = |fields: &[Field], a: &mut Reader, b: &mut Reader, path: &mut Vec<u32>| {
            for f in fields {
                path.push(f.tag);
                if let Some(found) = f.shape.first_difference(a, b, path)? {
                    return Ok(Some(found));
                }
                path.pop();
            }
            Ok(None)
        };
        match self {
            Shape::Seq(item) | Shape::Array(item, _) => {
                let (n, m) = match self {
                    Shape::Array(_, n) => (*n as usize, *n as usize),
                    _ => (a.count()?, b.count()?),
                };
                if n != m {
                    return differ(format!("{n} items"), format!("{m} items"));
                }
                for i in 0..n {
                    path.push(i as u32);
                    if let Some(found) = item.first_difference(a, b, path)? {
                        return Ok(Some(found));
                    }
                    path.pop();
                }
                Ok(None)
            }
            Shape::Option(item) => match (a.bool()?, b.bool()?) {
                (true, true) => item.first_difference(a, b, path),
                (x, y) => {
                    let text = |set| if set { "some" } else { "none" }.to_string();
                    differ(text(x), text(y))
                }
            },
            Shape::Record(record) => within(&record.fields, a, b, path),
            Shape::Enum(e) => {
                let (va, vb) = (Self::variant(e, a)?, Self::variant(e, b)?);
                if va.tag != vb.tag {
                    let text = |v: &Variant| {
                        let mut s = String::new();
                        label(&mut s, v.name, v.tag);
                        s
                    };
                    return differ(text(va), text(vb));
                }
                within(&va.fields, a, b, path)
            }
            _ => {
                let (mut x, mut y) = (String::new(), String::new());
                self.leaf(a, &mut x)?;
                self.leaf(b, &mut y)?;
                differ(x, y)
            }
        }
    }

    /// The names of the fields a path of tags passes through, joined by dots.
    /// A tag with no named field (an index into a sequence) is written as a number.
    pub fn path_names(&self, path: &[u32]) -> String {
        let (mut shape, mut out) = (self, String::new());
        for (i, tag) in path.iter().enumerate() {
            out.push_str(if i == 0 { "" } else { "." });
            let fields = match shape {
                Shape::Record(record) => &record.fields[..],
                Shape::Seq(item) | Shape::Array(item, _) => {
                    shape = item;
                    &[]
                }
                _ => &[],
            };
            match fields.iter().find(|f| f.tag == *tag) {
                Some(f) => {
                    label(&mut out, f.name, f.tag);
                    shape = &f.shape;
                }
                None => {
                    let _ = write!(out, "{tag}");
                }
            }
        }
        out
    }
}
