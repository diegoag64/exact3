use crate::{capsule::error, Error};
use exact_game_core::{InputEvent, InputKind};
use exact_game_data::{Data, Reader, Shape, Writer};
use std::collections::{BTreeMap, VecDeque};

type Names = BTreeMap<(u64, u32), String>;
fn name(s: &str) -> &str {
    match s {
        "Pressed" => "press",
        "Released" => "release",
        "Arguments" => "args",
        "Message" => "messages",
        _ => s,
    }
}
pub(crate) fn names(shape: &Shape, w: &mut Writer) {
    match shape {
        Shape::Enum(e) => {
            w.u64(e.id);
            w.len(e.variants.len());
            for v in &e.variants {
                w.u32(v.tag);
                w.str(name(v.name));
            }
            for v in &e.variants {
                for f in &v.fields {
                    names(&f.shape, w);
                }
            }
        }
        Shape::Record(r) => {
            for f in &r.fields {
                names(&f.shape, w);
            }
        }
        Shape::Seq(s, _) | Shape::Array(s, _) | Shape::Option(s) => names(s, w),
        _ => {}
    }
}
// Frame names are projections of the declared event names; admission is Sim::input.
pub(crate) fn category(e: &InputEvent) -> u16 {
    let Shape::Enum(shape) = InputKind::shape() else {
        unreachable!("input enum")
    };
    let bytes = exact_game_data::encode(&e.kind);
    let tag = Reader::new(&bytes).u32().expect("event tag");
    match name(
        shape
            .variants
            .iter()
            .find(|v| v.tag == tag)
            .expect("declared variant")
            .name,
    ) {
        "args" => 21,
        "messages" => 22,
        _ => 256 + u16::from(e.player.0),
    }
}
fn contract(bytes: &[u8]) -> Result<(Shape, Names), Error> {
    let mut r = Reader::new(bytes);
    let Shape::Record(root) = Shape::decode(&mut r).map_err(error)? else {
        return Err(error("input shape needs a record"));
    };
    let kind = root
        .fields
        .into_iter()
        .find(|f| f.tag == 2)
        .ok_or_else(|| error("missing input kind shape"))?
        .shape;
    let mut names = Names::new();
    while !r.is_empty() {
        let id = r.u64().map_err(error)?;
        for _ in 0..r.count().map_err(error)? {
            let tag = r.u32().map_err(error)?;
            let text = r.str().map_err(error)?.to_owned();
            if names.get(&(id, tag)).is_some_and(|old| old != &text) {
                return Err(error("conflicting input name"));
            }
            names.insert((id, tag), text);
        }
    }
    Ok((kind, names))
}
fn word(words: &mut VecDeque<String>) -> Result<String, Error> {
    words
        .pop_front()
        .ok_or_else(|| error("missing event field"))
}
fn value(
    s: &Shape,
    names: &Names,
    r: &mut Reader<'_>,
    w: &mut Writer,
    words: &mut VecDeque<String>,
    from_text: bool,
) -> Result<(), Error> {
    macro_rules! atom {
        ($method:ident) => {
            if from_text {
                w.$method(
                    word(words)?
                        .parse()
                        .map_err(|_| error("invalid event number"))?,
                );
            } else {
                words.push_back(r.$method().map_err(error)?.to_string());
            }
        };
    }
    macro_rules! atoms {
        ($($variant:ident: $method:ident),*; $($rest:tt)*) => {
            match s { $(Shape::$variant => { atom!($method); },)* $($rest)* }
        };
    }
    atoms!(Bool: bool, U8: u8, U16: u16, U32: u32, U64: u64,
        I8: i8, I16: i16, I32: i32, I64: i64, F32: f32, F64: f64;
        Shape::Str(_) => {
            if from_text {
                w.str(&super::text::unname(&word(words)?)?);
            } else {
                words.push_back(super::text::name(r.str().map_err(error)?));
            }
        }
        Shape::Seq(item, _) if **item == Shape::U8 => {
            if from_text {
                w.bytes(&super::text::unhex(
                    word(words)?
                        .strip_prefix("0x")
                        .ok_or_else(|| error("payload needs 0x"))?,
                )?);
            } else {
                words.push_back(format!("0x{}", super::text::hex(r.bytes().map_err(error)?)));
            }
        }
        Shape::Array(item, _) | Shape::Seq(item, _) => {
            let n = if let Shape::Array(_, n) = s {
                *n as usize
            } else if from_text {
                let n = word(words)?
                    .parse()
                    .map_err(|_| error("invalid event count"))?;
                w.len(n);
                n
            } else {
                let n = r.count().map_err(error)?;
                words.push_back(n.to_string());
                n
            };
            for _ in 0..n {
                value(item, names, r, w, words, from_text)?;
            }
        }
        Shape::Option(item) => {
            let some = if from_text {
                let b = match word(words)?.as_str() {
                    "some" => true,
                    "none" => false,
                    _ => return Err(error("option needs some or none")),
                };
                w.bool(b);
                b
            } else {
                let b = r.bool().map_err(error)?;
                words.push_back(if b { "some" } else { "none" }.into());
                b
            };
            if some {
                value(item, names, r, w, words, from_text)?;
            }
        }
        Shape::Record(record) => {
            for f in &record.fields {
                value(&f.shape, names, r, w, words, from_text)?;
            }
        }
        Shape::Enum(e) => {
            let tag = if from_text {
                let text = word(words)?;
                let tag = e
                    .variants
                    .iter()
                    .find(|v| names.get(&(e.id, v.tag)) == Some(&text))
                    .ok_or_else(|| error(format!("unknown event name {text}")))?
                    .tag;
                w.u32(tag);
                tag
            } else {
                let tag = r.u32().map_err(error)?;
                words.push_back(
                    names
                        .get(&(e.id, tag))
                        .ok_or_else(|| error("missing event name in input shapes"))?
                        .clone(),
                );
                tag
            };
            let variant = e
                .variants
                .iter()
                .find(|v| v.tag == tag)
                .ok_or_else(|| error("unknown event tag"))?;
            for f in &variant.fields {
                value(&f.shape, names, r, w, words, from_text)?;
            }
        }
    );
    Ok(())
}
pub(crate) fn render(e: &InputEvent, shapes: &[u8]) -> Result<String, Error> {
    let (shape, names) = contract(shapes)?;
    let bytes = exact_game_data::encode(&e.kind);
    let mut words = VecDeque::new();
    value(
        &shape,
        &names,
        &mut Reader::new(&bytes),
        &mut Writer::new(),
        &mut words,
        false,
    )?;
    Ok(format!(
        "@{}:{} {}",
        e.at.0,
        e.player.0,
        words.into_iter().collect::<Vec<_>>().join(" ")
    ))
}
pub(crate) fn read(text: &str, shapes: &[u8]) -> Result<InputEvent, Error> {
    let (shape, names) = contract(shapes)?;
    let mut words: VecDeque<_> = text.split_whitespace().map(str::to_owned).collect();
    let stamp = word(&mut words)?;
    let (at, player) = stamp
        .strip_prefix('@')
        .and_then(|s| s.split_once(':'))
        .ok_or_else(|| error("event needs @target:player"))?;
    let mut w = Writer::new();
    value(
        &shape,
        &names,
        &mut Reader::new(&[]),
        &mut w,
        &mut words,
        true,
    )?;
    if !words.is_empty() {
        return Err(error("extra event fields"));
    }
    Ok(InputEvent {
        at: exact_game_core::Tick(at.parse().map_err(error)?),
        player: exact_game_core::Player(player.parse().map_err(error)?),
        kind: exact_game_data::decode(w.as_bytes()).map_err(error)?,
    })
}
