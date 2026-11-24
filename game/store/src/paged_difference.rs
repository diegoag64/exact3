//! Canonical diagnostics over retained paged values.
use crate::PagedVec;
use exact_game_data::{Data, Reader};
/// The path and canonical values of a differing paged field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PagedDifference {
    pub field: Vec<u32>,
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
            a: paged_text(a.get(i)),
            b: paged_text(b.get(i)),
        })
    }
}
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
