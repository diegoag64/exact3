#![forbid(unsafe_code)]
//! Deterministic internationalisation for a realm's selected locale data.
mod collator;
mod date;
mod date_pattern;
mod decimal;
mod digits;
mod list;
mod locale;
mod number;
mod number_output;
mod plural;
mod relative;
mod restore;
mod segmenter;
mod tag;
mod zone;

use exact_js_vm::JsValue as V;
use exact_js_vm::{
    BuiltinResult as Run, IntlClass, IntlContext as Cx, IntlMember, IntlPrimitive, IntlProvider,
};
use exact_js_vm_api::Failure;

include!(concat!(env!("OUT_DIR"), "/data.rs"));

/// A zone's rules in the slice's encoding, for a host supplying the session zone from the
/// build's own slice.
pub fn zone_rules(name: &str) -> Option<Vec<u8>> {
    zone::rules(name)
}

pub struct Internationalisation {
    locales: &'static [LocaleData],
    id: [u8; 32],
}

struct LocaleData {
    name: &'static str,
    overrides: Option<&'static Table>,
}

struct Table {
    text: &'static str,
    offsets: &'static [u32],
}

impl Table {
    fn rows(&self) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
        self.offsets.windows(2).filter_map(|pair| {
            let row = &self.text[pair[0] as usize..pair[1] as usize];
            row[..row.len() - 1].split_once('\t')
        })
    }

    fn lookup(&self, key: &str) -> Option<&'static str> {
        let mut low = 0;
        let mut high = self.offsets.len() - 1;
        while low < high {
            let mid = low + (high - low) / 2;
            let row = &self.text[self.offsets[mid] as usize..self.offsets[mid + 1] as usize];
            let (name, value) = row[..row.len() - 1].split_once('\t')?;
            match key.cmp(name) {
                std::cmp::Ordering::Less => high = mid,
                std::cmp::Ordering::Equal => return Some(value),
                std::cmp::Ordering::Greater => low = mid + 1,
            }
        }
        None
    }
}

const ENGLISH_LOCALE: LocaleData = LocaleData {
    name: "en",
    overrides: None,
};
pub static EN: Internationalisation = Internationalisation {
    locales: &[ENGLISH_LOCALE],
    id: EN_ID,
};
pub static EN_AND_GB: Internationalisation = Internationalisation {
    locales: &[
        ENGLISH_LOCALE,
        LocaleData {
            name: "en-GB",
            overrides: Some(&BRITISH),
        },
    ],
    id: GB_ID,
};
static FUNCTIONS: &[IntlMember] = &[
    member(1, b"getCanonicalLocales", 1),
    member(2, b"supportedValuesOf", 1),
];
static CLASSES: &[IntlClass] = &[
    locale::CLASS,
    date::CLASS,
    relative::CLASS,
    number::CLASS,
    plural::CLASS,
    collator::CLASS,
    list::CLASS,
    segmenter::CLASS,
];

/// The charge for one value slot of a scratch buffer: fixed VM bytes, the same on every target,
/// so collection points and heap refusals do not depend on the host's pointer width.
const SLOT_BYTES: usize = 16;

/// Charges a loop as it runs, in batches, so no loop works past the VM's interval between two
/// fuel checks; the total charged is the steps taken.
struct Meter(usize);

impl Meter {
    const BATCH: usize = 256;

    fn new() -> Self {
        Self(0)
    }

    fn step(&mut self, cx: &mut Cx<'_>, steps: usize) -> Run<()> {
        cx.step(steps);
        self.0 += steps;
        if self.0 >= Self::BATCH {
            cx.pay(std::mem::take(&mut self.0))?;
        }
        Ok(())
    }

    fn done(self, cx: &mut Cx<'_>) -> Run<()> {
        cx.pay(self.0)
    }
}

fn range(option: &str) -> Failure {
    Failure::Thrown(format!("RangeError: Intl {option}").into())
}

fn type_error(operation: &str) -> Failure {
    Failure::Thrown(format!("TypeError: Intl {operation}").into())
}

fn arg(args: &[V], index: usize) -> V {
    args.get(index).copied().unwrap_or(V::UNDEFINED)
}

const fn member(id: u16, name: &'static [u8], length: i32) -> IntlMember {
    IntlMember {
        id,
        name,
        length,
        getter: false,
    }
}

const fn getter(id: u16, name: &'static [u8]) -> IntlMember {
    IntlMember {
        id,
        name,
        length: 0,
        getter: true,
    }
}

include!("../data/schedule8.rs");

impl IntlProvider for Internationalisation {
    fn data_id(&self) -> [u8; 32] {
        // Each row pairs a complete data-and-algorithm digest with its
        // compatible identity for programs on the earlier schedules.
        COMPATIBLE
            .iter()
            .find(|(current, _)| *current == self.id)
            .map_or(self.id, |(_, old)| *old)
    }

    fn image_id(&self, schedule: u32) -> [u8; 32] {
        if schedule < exact_js_vm_api::bytecode::AUTHORING_SCHEDULE {
            self.data_id()
        } else {
            self.id
        }
    }

    fn functions(&self) -> &'static [IntlMember] {
        FUNCTIONS
    }

    fn classes(&self) -> &'static [IntlClass] {
        CLASSES
    }

    fn call(&self, cx: &mut Cx<'_>, id: u16, receiver: V, args: &[V], construct: bool) -> Run<V> {
        match id {
            1 => {
                let canonical = locale::canonical_list(cx, arg(args, 0))?;
                locale::strings(cx, canonical.iter().map(|(full, _)| full.as_str()))
            }
            2 => {
                let key = cx.string(arg(args, 0))?;
                match key.as_str() {
                    "calendar" => locale::strings(cx, ["gregory"].into_iter()),
                    // The root order is the slice's only collation, and `default` is not a type.
                    "collation" => locale::strings(cx, [].into_iter()),
                    "currency" => {
                        cx.pay(ENGLISH.offsets.len())?;
                        let mut codes: Vec<&str> = ENGLISH
                            .rows()
                            .filter_map(|(key, _)| key.strip_prefix("money:"))
                            .filter_map(|rest| rest.split(':').next())
                            .collect();
                        codes.dedup();
                        locale::strings(cx, codes.into_iter())
                    }
                    "numberingSystem" => locale::strings(cx, ["latn"].into_iter()),
                    "timeZone" => locale::strings(
                        cx,
                        ZONES.iter().filter_map(|(key, name, ..)| {
                            key.eq_ignore_ascii_case(name).then_some(*name)
                        }),
                    ),
                    "unit" => locale::strings(cx, number::SANCTIONED.iter().copied()),
                    _ => Err(range("supportedValuesOf key")),
                }
            }
            locale::ID..=locale::LAST => locale::call(cx, id, receiver, args, construct),
            date::ID..=date::LAST => date::call(self, cx, id, receiver, args),
            relative::ID..=relative::LAST => {
                relative::call(self, cx, id, receiver, args, construct)
            }
            number::ID..=number::LAST => number::call(self, cx, id, receiver, args),
            plural::ID..=plural::LAST => plural::call(self, cx, id, receiver, args, construct),
            collator::ID..=collator::LAST => collator::call(self, cx, id, receiver, args),
            list::ID..=list::LAST => list::call(self, cx, id, receiver, args, construct),
            segmenter::ID..=segmenter::LAST => {
                segmenter::call(self, cx, id, receiver, args, construct)
            }
            _ => Err(type_error("unknown method")),
        }
    }

    fn admit(&self, inputs: &exact_js_vm_api::SessionInputs) -> Result<(), String> {
        if inputs.time_zone_rules.is_empty() {
            return zone::known(&inputs.time_zone).then_some(()).ok_or_else(|| {
                format!(
                    "session time zone {} arrived without rules and is outside the build's slice",
                    inputs.time_zone
                )
            });
        }
        zone::check_rules(&inputs.time_zone_rules)
            .map_err(|why| format!("session time zone {} rules: {why}", inputs.time_zone))
    }

    fn validate(
        &self,
        state: &mut dyn exact_js_vm::IntlState,
        class: u16,
        value: V,
    ) -> Result<(), String> {
        self.validate_state(state, class, value)
    }

    fn primitive(
        &self,
        cx: &mut Cx<'_>,
        operation: IntlPrimitive,
        receiver: V,
        args: &[V],
    ) -> Run<V> {
        let defaults = match operation {
            IntlPrimitive::DateTime => "any",
            IntlPrimitive::Date => "date",
            IntlPrimitive::Time => "time",
            IntlPrimitive::Number => return number::primitive(self, cx, receiver, args),
            IntlPrimitive::Compare => return collator::primitive(self, cx, receiver, args),
            IntlPrimitive::CaseLocales => {
                // TransformCase: the requested locales are canonicalized, and the slice holds
                // no language with its own case rules, so the root mappings apply.
                locale::canonical_list(cx, arg(args, 0))?;
                return Ok(V::UNDEFINED);
            }
        };
        let time = receiver
            .as_number()
            .ok_or_else(|| type_error("DateTimeFormat receiver"))?;
        date::primitive(self, cx, time, args, defaults)
    }
}

fn read_text(cx: &mut Cx<'_>, object: V, key: &[u8]) -> Run<String> {
    let value = cx.get(object, key)?;
    cx.string(value)
}

fn parts(cx: &mut Cx<'_>, parts: Vec<(&str, String)>) -> Run<V> {
    let mut values = Vec::with_capacity(parts.len());
    cx.reserve(parts.len().saturating_mul(crate::SLOT_BYTES))?;
    for (kind, value) in parts {
        let kind = cx.text(kind)?;
        let value = cx.text(&value)?;
        values.push(cx.record(&[(b"type", kind), (b"value", value)])?);
    }
    cx.array(&values)
}

impl LocaleData {
    fn text(&self, key: &str) -> Option<&'static str> {
        self.overrides
            .and_then(|table| table.lookup(key))
            .or_else(|| ENGLISH.lookup(key))
    }
}
