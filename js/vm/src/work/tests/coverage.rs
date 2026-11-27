use super::{Case, Group, Op, Operation};

pub(super) const OPCODES: &[(Op, Case)] = &[
    (Op::Eq, Case::StringEqual),
    (Op::StrictEq, Case::StringEqual),
    (Op::GetProp, Case::ShapeLookup),
    (Op::GetSuper, Case::ShapeLookup),
    (Op::HasProperty, Case::ShapeLookup),
    (Op::GetElem, Case::ElementIndex),
    (Op::DeleteProp, Case::DictionaryDelete),
    (Op::DeleteElem, Case::DictionaryDelete),
];

pub(super) const BUILTINS: &[(Group, Operation, Case)] = &[
    (Group::StaticObject, Operation::Is, Case::StringEqual),
    (Group::StaticObject, Operation::Keys, Case::EnumerateKeys),
    (Group::StaticObject, Operation::Values, Case::EnumerateKeys),
    (Group::StaticObject, Operation::Entries, Case::EnumerateKeys),
    (
        Group::StaticObject,
        Operation::GetOwnPropertyNames,
        Case::EnumerateKeys,
    ),
    (
        Group::StaticObject,
        Operation::GetOwnPropertySymbols,
        Case::EnumerateKeys,
    ),
    (Group::Reflect, Operation::OwnKeys, Case::EnumerateKeys),
];

// Existing gaps are fixed at the current registry sizes. Increasing a table
// requires a fixture. The test also rejects fixtures absent from either table.
// Every named built-in identity and every operator also runs at two sizes in
// js/conformance/tests/fuel_sweep.rs, which refuses fuel that does not grow
// with time spent.
// ToNumeric, Increment, Decrement, BitNot and BigIntLiteral are counted per
// case, at two sizes, in js/builtins/bigint/tests/semantics.rs.
const _: () = assert!(
    Op::ALL.len() - OPCODES.len() <= 99,
    "add a counted fixture for the new opcode"
);
const _: () = assert!(
    exact_js_builtins_core::REGISTERED_BUILTINS - BUILTINS.len() <= 362,
    "add a counted fixture for the new built-in"
);
