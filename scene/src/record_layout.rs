/// Rust's layout for a published scene record.
#[doc(hidden)]
pub struct RecordLayout {
    pub name: &'static str,
    pub stride: usize,
    pub align: usize,
    pub fields: &'static [FieldLayout],
    pub padding: &'static [(&'static str, usize, usize)],
}

/// Rust's offset and width for a declared field.
#[doc(hidden)]
pub struct FieldLayout {
    pub name: &'static str,
    pub offset: usize,
    pub width: usize,
}
