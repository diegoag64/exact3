//! The pinned SPIR-V writer splats its signed scope constant into the coordinate
//! type when it clamps a vector textureLoad. SPIR-V requires the scalar type
//! of every constituent to match the vector's component type.
use spirv::Op;
use std::collections::BTreeSet;

pub(super) fn match_coordinate_type(words: &mut Vec<u32>) {
    let (mut signed, mut unsigned) = (None, None);
    let mut vectors = BTreeSet::new();
    let mut signed_ones = BTreeSet::new();
    let mut unsigned_one = None;
    let mut insert = None;
    let fresh = words[3];
    let mut at = 5;
    // Only accepts the immediate output of the pinned writer, before validation.
    while at < words.len() {
        let size = (words[at] >> 16) as usize;
        let op = Op::from_u32(words[at] & 0xffff);
        let args = &mut words[at + 1..at + size];
        match (op, args) {
            (Some(Op::TypeInt), [id, 32, 1]) => signed = Some(*id),
            (Some(Op::TypeInt), [id, 32, 0]) => unsigned = Some(*id),
            (Some(Op::TypeVector), [vector, ty, _]) if Some(*ty) == unsigned => {
                vectors.insert(*vector);
            }
            (Some(Op::Constant), [ty, id, 1]) if Some(*ty) == signed => {
                signed_ones.insert(*id);
            }
            (Some(Op::Constant), [ty, id, 1]) if Some(*ty) == unsigned => unsigned_one = Some(*id),
            (Some(Op::ConstantComposite), [ty, _, components @ ..])
                if vectors.contains(ty) && components.iter().all(|c| signed_ones.contains(c)) =>
            {
                let one = *unsigned_one.get_or_insert_with(|| {
                    insert = Some(at);
                    // The header's bound is the first unused id.
                    fresh
                });
                components.fill(one);
            }
            _ => (),
        }
        at += size;
    }
    if let Some(at) = insert {
        words[3] += 1;
        words.splice(
            at..at,
            [4 << 16 | Op::Constant as u32, unsigned.unwrap(), fresh, 1],
        );
    }
}

#[cfg(test)]
#[path = "coordinate_one_tests.rs"]
mod tests;
