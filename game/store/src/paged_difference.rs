//! Canonical diagnostics over retained paged values.
#![allow(unexpected_cfgs)]
use crate::PagedVec;
use exact_game_data::{Data, Reader};
/// The path and canonical values of a differing paged field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PagedDifference {
    pub field: Vec<u32>,
    /// Native and development values are text. Delivery values are `@` followed by
    /// lowercase hex of canonical bytes: `Option<T>` for a vector, or the key then
    /// `Option<V>` for a map. The enclosing resource and field supply their shapes.
    pub a: String,
    pub b: String,
}
impl PagedDifference {
    /// Compares a vector field, retaining its enclosing field tags.
    pub fn vector<T: Data + Copy>(
        a: &PagedVec<T>,
        b: &PagedVec<T>,
        mut field: Vec<u32>,
    ) -> Option<Self> {
        let i = a.first_difference(b)?;
        field.push(i);
        Some(Self {
            field,
            a: value(a.get(i)),
            b: value(b.get(i)),
        })
    }

    /// Reports a map entry, keeping each side's stored key and optional value.
    pub fn keyed<K: Data, V: Data>(
        field: Vec<u32>,
        a: (&K, Option<&V>),
        b: (&K, Option<&V>),
    ) -> Self {
        let side = |(key, value): (&K, Option<&V>)| {
            #[cfg(not(any(
                exact_delivery_refusals,
                all(target_arch = "wasm32", not(debug_assertions))
            )))]
            {
                format!("key {}: {}", paged_text(Some(key)), paged_text(value))
            }
            #[cfg(any(
                exact_delivery_refusals,
                all(target_arch = "wasm32", not(debug_assertions))
            ))]
            {
                let mut writer = exact_game_data::Writer::new();
                key.encode(&mut writer);
                optional(value, &mut writer);
                receipt(&writer)
            }
        };
        Self {
            field,
            a: side(a),
            b: side(b),
        }
    }
}

fn value<T: Data>(value: Option<&T>) -> String {
    #[cfg(not(any(
        exact_delivery_refusals,
        all(target_arch = "wasm32", not(debug_assertions))
    )))]
    {
        paged_text(value)
    }
    #[cfg(any(
        exact_delivery_refusals,
        all(target_arch = "wasm32", not(debug_assertions))
    ))]
    {
        let mut writer = exact_game_data::Writer::new();
        optional(value, &mut writer);
        receipt(&writer)
    }
}

#[cfg(any(
    exact_delivery_refusals,
    all(target_arch = "wasm32", not(debug_assertions))
))]
fn optional<T: Data>(value: Option<&T>, writer: &mut exact_game_data::Writer) {
    value.is_some().encode(writer);
    if let Some(value) = value {
        value.encode(writer);
    }
}

#[cfg(any(
    exact_delivery_refusals,
    all(target_arch = "wasm32", not(debug_assertions))
))]
fn receipt(writer: &exact_game_data::Writer) -> String {
    let mut out = String::from("@");
    for byte in writer.as_bytes() {
        out.push(b"0123456789abcdef"[(byte >> 4) as usize] as char);
        out.push(b"0123456789abcdef"[(byte & 15) as usize] as char);
    }
    out
}

/// Renders a value for a host that asks for text, refusing an invalid declared shape.
pub fn paged_text<T: Data>(value: Option<&T>) -> String {
    let Some(value) = value else {
        return "absent".into();
    };
    let bytes = exact_game_data::encode(value);
    let mut text = String::new();
    T::shape()
        .render(&mut Reader::new(&bytes), &mut text)
        .expect("a value has its declared shape");
    text
}
