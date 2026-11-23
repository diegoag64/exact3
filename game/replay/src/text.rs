use crate::{
    capsule::{error, FrameData},
    codec::{parts, Part, MAGIC},
    Capsule, Error,
};
use exact_game_core::Identity;
#[cfg(test)]
use exact_game_core::InputEvent;
use exact_game_data::{self as data, Writer};

const NAMES: [&str; 13] = [
    "identity",
    "schema",
    "input-shapes",
    "rate",
    "seed",
    "chance",
    "arguments",
    "start",
    "through",
    "hash-every",
    "checkpoint-every",
    "starting-save",
    "chain-version",
];
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
pub(crate) fn unhex(s: &str) -> Result<Vec<u8>, Error> {
    if !s.len().is_multiple_of(2) {
        return Err(error("hex payload has a half byte"));
    }
    s.as_bytes()
        .chunks_exact(2)
        .map(|p| {
            std::str::from_utf8(p)
                .map_err(error)
                .and_then(|s| u8::from_str_radix(s, 16).map_err(error))
        })
        .collect()
}
pub(crate) fn name(s: &str) -> String {
    if s.is_empty() {
        return "%".into();
    }
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"_-./".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02x}")
            }
        })
        .collect()
}
pub(crate) fn unname(s: &str) -> Result<String, Error> {
    if s == "%" {
        return Ok(String::new());
    }
    let mut out = vec![];
    let mut i = 0;
    while i < s.len() {
        if s.as_bytes()[i] == b'%' {
            let end = i + 3;
            out.extend(unhex(
                s.get(i + 1..end)
                    .ok_or_else(|| error("incomplete name escape"))?,
            )?);
            i = end;
        } else {
            out.push(s.as_bytes()[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(error)
}
fn parse<T: std::str::FromStr>(s: Option<&str>) -> Result<T, Error> {
    s.ok_or_else(|| error("missing text field"))?
        .parse()
        .map_err(|_| error("invalid text number"))
}
impl Capsule {
    /// One line per tagged part. Events have names; only opaque payloads use hex.
    pub fn to_text(&self) -> String {
        let input_shapes = &self.header.input_shapes;
        #[cfg(test)]
        let current = {
            use exact_game_data::Data;
            let shape = InputEvent::shape();
            let mut w = Writer::new();
            shape.encode(&mut w);
            crate::events::names(&shape, &mut w);
            w.into_bytes()
        };
        #[cfg(test)]
        let input_shapes = if crate::fault!(self, IgnoreNames) {
            &current
        } else {
            input_shapes
        };
        let mut lines = vec!["exact3-capsule-4".to_string()];
        let mut tick = 0;
        for p in parts(&self.encode()).expect("encoded capsule") {
            let b = &p.bytes;
            let scalar = || data::decode::<u64>(b).expect("u64 part").to_string();
            let line = match p.tag {
                1 => {
                    let id = data::decode::<Identity>(b).expect("identity part");
                    format!("identity {} {}", id.logic, id.content)
                }
                2 | 3 | 7 | 12 => format!("{} {}", NAMES[p.tag as usize - 1], hex(b)),
                4 => format!("rate {}", data::decode::<u32>(b).expect("rate part")),
                5 | 6 | 8..=11 | 13 => format!("{} {}", NAMES[p.tag as usize - 1], scalar()),
                20 => {
                    tick = data::decode::<u64>(b).expect("tick part");
                    format!("{tick} tick")
                }
                21 | 22 | 256..=511 => {
                    let who = if p.tag == 21 {
                        "args".into()
                    } else if p.tag == 22 {
                        "messages".into()
                    } else {
                        format!("p{}", p.tag - 256)
                    };
                    let FrameData(ordinal, events) =
                        data::decode::<FrameData>(b).expect("events part");
                    format!(
                        "{tick} {who} #{ordinal} {}",
                        events
                            .iter()
                            .map(|e| crate::events::render(e, input_shapes).expect("input shape"))
                            .collect::<Vec<_>>()
                            .join(" ; ")
                    )
                }
                23..=25 => format!(
                    "{tick} {} {}",
                    ["hash", "emitted", "chain"][(p.tag - 23) as usize],
                    scalar()
                ),
                30 => format!("checkpoint {}", hex(b)),
                255 => format!("end {}", scalar()),
                _ => format!("optional {} {}", p.tag, hex(b)),
            };
            lines.push(line);
        }
        lines.join("\n") + "\n"
    }
    pub fn from_text(text: &str) -> Result<Self, Error> {
        let mut lines = text.lines();
        if lines.next() != Some("exact3-capsule-4") {
            return Err(error("unknown capsule text version"));
        }
        let mut w = Writer::new();
        w.raw(MAGIC);
        let mut current = None;
        let mut shapes = vec![];
        for line in lines {
            let (key, rest) = line.split_once(' ').unwrap_or((line, ""));
            let (tag, required, bytes) = if let Ok(tick) = key.parse::<u64>() {
                let (kind, body) = rest.split_once(' ').unwrap_or((rest, ""));
                if kind != "tick" && current != Some(tick) {
                    return Err(error("text frame needs its tick line first"));
                }
                match kind {
                    "tick" if body.is_empty() => {
                        current = Some(tick);
                        (20, true, data::encode(&tick))
                    }
                    "hash" | "emitted" | "chain" => (
                        match kind {
                            "hash" => 23,
                            "emitted" => 24,
                            _ => 25,
                        },
                        true,
                        data::encode(&parse::<u64>(Some(body))?),
                    ),
                    _ => {
                        let tag = if kind == "args" {
                            21
                        } else if kind == "messages" {
                            22
                        } else {
                            256 + u16::from(parse::<u8>(kind.strip_prefix('p'))?)
                        };
                        let (order, body) = body.split_once(' ').unwrap_or((body, ""));
                        let ordinal = parse::<u64>(order.strip_prefix('#'))?;
                        let events = if body.is_empty() {
                            vec![]
                        } else {
                            body.split(" ; ")
                                .map(|s| crate::events::read(s, &shapes))
                                .collect::<Result<Vec<_>, _>>()?
                        };
                        (tag, true, data::encode(&FrameData(ordinal, events)))
                    }
                }
            } else {
                let tag = NAMES.iter().position(|n| *n == key).map(|i| i as u16 + 1);
                match tag {
                    Some(1) => {
                        let mut v = rest.split_whitespace();
                        let id = Identity {
                            logic: parse(v.next())?,
                            content: parse(v.next())?,
                        };
                        if v.next().is_some() {
                            return Err(error("extra identity field"));
                        }
                        (1, true, data::encode(&id))
                    }
                    Some(tag @ (2 | 3 | 7 | 12)) => (tag, true, unhex(rest)?),
                    Some(4) => (4, true, data::encode(&parse::<u32>(Some(rest))?)),
                    Some(tag) => (tag, true, data::encode(&parse::<u64>(Some(rest))?)),
                    None if key == "checkpoint" => (30, false, unhex(rest)?),
                    None if key == "end" => (255, true, data::encode(&parse::<u64>(Some(rest))?)),
                    None if key == "optional" => {
                        let (tag, bytes) = rest
                            .split_once(' ')
                            .ok_or_else(|| error("missing optional payload"))?;
                        (parse(Some(tag))?, false, unhex(bytes)?)
                    }
                    _ => return Err(error("unknown text part")),
                }
            };
            if tag == 3 {
                shapes = bytes.clone();
            }
            Part {
                tag,
                required,
                bytes,
            }
            .write(&mut w);
        }
        Self::decode(w.as_bytes())
    }
}
