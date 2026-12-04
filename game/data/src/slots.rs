//! The one untyped driver behind every derived type: a static table of its fields
//! plans a decode, steps over a value and builds its shape, and the derive emits
//! only a thin typed shell.

use crate::codec::{CodecFault, DecodeError, Reader, WireField, Writer};
use crate::shape::{Field, Planned, Retired, Shape, Variant};
use crate::Data;

/// What a step or a plan returns.
type Done = Result<(), DecodeError>;
/// Steps over one encoded value.
pub type Step = fn(&mut Reader) -> Done;

/// One declared field of a derived type: its tag, its name, its shape, how to step
/// over its encoding, and a record's field's default's encoder where it has one.
pub struct Slot {
    pub tag: u32,
    pub name: &'static str,
    pub shape: fn() -> Shape,
    pub skip: Step,
    pub default: Option<fn(&mut Writer)>,
}

/// One declared variant of a derived enum: its precomputed id, tag, name,
/// fields, retired tags, and whether its decoder emits a `Cursor` shell (LLP 1183.017 S2).
pub struct Alt {
    pub id: u64,
    pub tag: u32,
    pub name: &'static str,
    pub slots: &'static [Slot],
    pub retired: &'static [u32],
    pub planned: bool,
}

/// Steps over one value of `T` ([`Data::skip`]), refusing what its structure refuses.
pub fn skip<T: Data>(r: &mut Reader) -> Done {
    if r.fault() == CodecFault::DecodeToSkip {
        return T::decode(r).map(drop);
    }
    T::skip(r)
}

/// The fields of a shape, in declaration order.
pub fn fields(slots: &[Slot]) -> Vec<Field> {
    let field = |s: &Slot| Field {
        tag: s.tag,
        name: s.name,
        shape: (s.shape)(),
        default: s.default,
    };
    slots.iter().map(field).collect()
}

/// The variants of a shape, in declaration order.
pub fn variants(alts: &[Alt]) -> Vec<Variant> {
    let variant = |a: &Alt| Variant {
        tag: a.tag,
        name: a.name,
        fields: fields(a.slots),
        retired: Retired(a.retired.to_vec()),
        planned: Planned(a.planned),
    };
    alts.iter().map(variant).collect()
}

/// Steps over a saved record's fields in the order it saved them, skipping retired
/// fields by their saved shape, refusing any unlisted removed field, and then
/// refusing any absent field without a default. `at`, unless empty, hears each
/// declared field's offset.
fn walk(r: &mut Reader, ty: u64, saved: &[WireField], slots: &[Slot], at: &mut [usize]) -> Done {
    for wf in saved {
        if let Some(skip_shape) = &wf.skip {
            skip_shape.skip(r)?;
            continue;
        }
        let i = slots.iter().position(|s| s.tag == wf.tag);
        let i = i.ok_or(DecodeError::UnknownField { ty, tag: wf.tag })?;
        if let Some(at) = at.get_mut(i) {
            *at = r.position();
        }
        (slots[i].skip)(r)?;
    }
    match slots.iter().find(|s| {
        s.default.is_none() && saved.iter().all(|wf| wf.skip.is_some() || wf.tag != s.tag)
    }) {
        Some(s) => Err(DecodeError::MissingField { ty, tag: s.tag }),
        None => Ok(()),
    }
}

/// Steps over a sequence's items or an option's value, each by `step`, after the
/// count or the flag `n` reads.
pub(crate) fn items(
    r: &mut Reader,
    n: fn(&mut Reader) -> Result<usize, DecodeError>,
    step: Step,
) -> Done {
    let n = n(r)?;
    repeat(r, n, step)
}

/// Steps over `n` values, each by `step`.
pub fn repeat(r: &mut Reader, n: usize, step: Step) -> Done {
    (0..n).try_for_each(|_| step(r))
}

/// Steps over one record of `ty` without building it or allocating: by the fields a
/// save holds it with, or else by its table.
pub fn step(r: &mut Reader, ty: u64, slots: &[Slot]) -> Done {
    match r.saved_fields(ty) {
        Some(saved) => walk(r, ty, &saved, slots, &mut []),
        None => slots.iter().try_for_each(|s| (s.skip)(r)),
    }
}

/// Steps over one value of the enum `ty`: its variant's tag, then that variant's
/// fields using its precomputed `alt.id` wire plan if evolved (LLP 1183.017 S2).
pub fn step_variant(r: &mut Reader, ty: u64, alts: &[Alt]) -> Done {
    let tag = r.u32()?;
    let alt = alts.iter().find(|a| a.tag == tag);
    let alt = alt.ok_or(DecodeError::UnknownVariant { ty, tag })?;
    step(r, alt.id, alt.slots)
}

/// Where a plan found no field.
const NONE: usize = usize::MAX;

/// A saved record's plan: each declared field's offset, and the record's end.
struct Plan {
    at: Box<[usize]>,
    end: usize,
    ty: u64,
    slots: &'static [Slot],
}

/// Reads one record's fields in declaration order. Bytes of the current
/// declaration are read in place; a record a save holds with other fields is
/// planned first: each saved field is found and stepped over, a field it no
/// longer declares is refused, and an absent field takes its default or is refused.
#[derive(Default)]
pub struct Cursor {
    plan: Option<Plan>,
    next: usize,
}

impl Cursor {
    /// Plans the record when a save holds it with other fields than `slots`.
    #[inline(never)]
    pub fn plan(&mut self, r: &mut Reader, ty: u64, slots: &'static [Slot]) -> Done {
        if !r.evolves() {
            return Ok(());
        }
        let Some(saved) = r.saved_fields(ty) else {
            return Ok(());
        };
        let mut at = vec![NONE; slots.len()].into_boxed_slice();
        walk(r, ty, &saved, slots, &mut at)?;
        let end = r.position();
        self.plan = Some(Plan { at, end, ty, slots });
        Ok(())
    }

    /// Puts the reader at the next field of a plan; false when the record lacks it.
    #[inline(never)]
    fn seek(&mut self, r: &mut Reader) -> bool {
        let Some(plan) = self.plan.as_ref() else {
            return true;
        };
        self.next += 1;
        let found = plan.at[self.next - 1];
        if found != NONE && r.fault() != CodecFault::SavedOrder {
            r.seek(found);
        }
        found != NONE
    }

    #[inline(never)]
    fn require(&mut self, r: &mut Reader) -> Done {
        if !self.seek(r) && r.fault() != CodecFault::IgnoreMissing {
            let plan = self.plan.as_ref().expect("only a plan lacks a field");
            let tag = plan.slots[self.next - 1].tag;
            return Err(DecodeError::MissingField { ty: plan.ty, tag });
        }
        Ok(())
    }

    /// The next field, refused as missing when a planned record lacks it.
    #[inline]
    pub fn field<T: Data>(&mut self, r: &mut Reader) -> Result<T, DecodeError> {
        self.require(r)?;
        T::decode(r)
    }

    /// The next field, or its default when a saved record lacks it.
    #[inline]
    pub fn or_default<T: Data + Default>(&mut self, r: &mut Reader) -> Result<T, DecodeError> {
        if self.seek(r) {
            T::decode(r)
        } else {
            if r.fault() == CodecFault::RawDefault {
                return Ok(T::default());
            }
            crate::decode(&self.default_bytes())
        }
    }

    #[inline(never)]
    fn default_bytes(&self) -> Vec<u8> {
        let plan = self.plan.as_ref().expect("only a plan lacks a field");
        let mut w = Writer::new();
        (plan.slots[self.next - 1]
            .default
            .expect("a defaulted field"))(&mut w);
        w.into_bytes()
    }

    /// Leaves the reader after the record's saved bytes.
    #[inline(never)]
    pub fn finish(&self, r: &mut Reader) {
        if let Some(plan) = self.plan.as_ref() {
            if r.fault() != CodecFault::NoFinish {
                r.seek(plan.end);
            }
        }
    }
}
