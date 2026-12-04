//! Contract-derived packed binary slab (`TypedSlab` v1) for flat record tables
//! across Rust WebAssembly and JavaScript (`LLP 1208` D6).
//!
//! Layout (little-endian, 8-byte aligned):
//! - Header (32 bytes): `magic ("TSL1")`, `flags`, `row_count`, `row_stride`,
//!   `field_count`, `string_pool_offset`, `total_bytes`, `schema_hash`.
//! - Row table (`row_count * row_stride` bytes): `Number` (`f64`, 8-byte aligned),
//!   `String` (`(u32 off, u32 len)`, 4-byte aligned), `Bool` (`u8`), then an
//!   optional-field presence bitset (`ceil(opt_count / 8)` bytes), padded to 8 bytes.
//! - String pool (`string_pool_offset..total_bytes`): contiguous UTF-8 bytes.
//!   When `FLAG_STR_OFFS_UTF16` is set (Rust -> Web), string `(off, len)` pairs are
//!   UTF-16 code-unit indices into the decoded pool so JS runs one `TextDecoder.decode`
//!   call per slab and slices each string in O(1). When clear (Web -> Rust / native),
//!   pairs are UTF-8 byte indices.

use crate::Shape;
use exact_plan::{str_value, Value};
use std::rc::Rc;

/// Little-endian magic bytes `"TSL1"`.
pub const SLAB_MAGIC: u32 = 0x5453_4C31;
/// Header byte size (8-byte aligned).
pub const SLAB_HEADER_BYTES: usize = 32;
/// Flag bit indicating string `(offset, len)` pairs are UTF-16 code-unit indices
/// into the decoded UTF-8 string pool (emitted for Rust -> Web single-batch decode).
pub const FLAG_STR_OFFS_UTF16: u32 = 1 << 0;

/// Unit used for string `(offset, len)` pairs in a slab's row table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StringOffsetUnit {
    /// UTF-8 byte offsets and lengths into the raw string pool (JS -> Rust / native).
    Utf8Bytes,
    /// UTF-16 code-unit offsets and lengths into `TextDecoder.decode(pool)` (Rust -> Web).
    Utf16CodeUnits,
}

/// Column type supported in a flat `TypedSlab` v1 record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnKind {
    Number,
    Bool,
    String,
    Unit,
    OptNumber,
    OptBool,
    OptString,
}

impl ColumnKind {
    const fn tag(self) -> u8 {
        match self {
            ColumnKind::Number => 1,
            ColumnKind::Bool => 2,
            ColumnKind::String => 3,
            ColumnKind::Unit => 4,
            ColumnKind::OptNumber => 5,
            ColumnKind::OptBool => 6,
            ColumnKind::OptString => 7,
        }
    }

    const fn is_optional(self) -> bool {
        matches!(
            self,
            ColumnKind::OptNumber | ColumnKind::OptBool | ColumnKind::OptString
        )
    }
}

/// One compiled column inside a [`SlabLayout`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlabColumn {
    /// Declared Contract field name.
    pub name: String,
    /// Column storage kind.
    pub kind: ColumnKind,
    /// Byte offset within each row (`0` for `Unit`).
    pub byte_offset: usize,
    /// Bit index in the row's optional-field presence bitset (`None` for required fields).
    pub opt_bit: Option<usize>,
}

/// Deterministic compiled row layout for a flat Contract `Shape::Record`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlabLayout {
    columns: Vec<SlabColumn>,
    row_stride: usize,
    presence_offset: usize,
    opt_count: usize,
    schema_hash: u32,
}

impl SlabLayout {
    /// Compile a flat `Shape::Record` into a deterministic `TypedSlab` v1 layout.
    /// Returns `Err` for non-record shapes or records containing nested lists/records.
    pub fn compile(shape: &Shape) -> Result<Self, String> {
        let Shape::Record(fields) = shape else {
            return Err("TypedSlab requires a flat record shape".into());
        };
        let mut columns = Vec::with_capacity(fields.len());
        let mut opt_count = 0usize;

        for (name, field_shape) in fields {
            let kind = match field_shape {
                Shape::Number => ColumnKind::Number,
                Shape::Bool => ColumnKind::Bool,
                Shape::String => ColumnKind::String,
                Shape::Unit => ColumnKind::Unit,
                Shape::Option(inner) => match inner.as_ref() {
                    Shape::Number => ColumnKind::OptNumber,
                    Shape::Bool => ColumnKind::OptBool,
                    Shape::String => ColumnKind::OptString,
                    _ => {
                        return Err(format!(
                            "field `{name}` uses nested option type not supported in flat TypedSlab"
                        ));
                    }
                },
                _ => {
                    return Err(format!(
                        "field `{name}` uses nested type not supported in flat TypedSlab"
                    ));
                }
            };
            let opt_bit = if kind.is_optional() {
                let bit = opt_count;
                opt_count += 1;
                Some(bit)
            } else {
                None
            };
            columns.push(SlabColumn {
                name: name.clone(),
                kind,
                byte_offset: 0,
                opt_bit,
            });
        }

        // Deterministic alignment passes (matching host/web-js/typed-slab.js):
        // 1. 8-byte f64 columns, 2. 8-byte (u32 off, u32 len) string columns,
        // 3. 1-byte bool columns, 4. optional presence bitset, padded to 8 bytes.
        let mut cursor = 0usize;
        for col in &mut columns {
            if matches!(col.kind, ColumnKind::Number | ColumnKind::OptNumber) {
                col.byte_offset = cursor;
                cursor += 8;
            }
        }
        for col in &mut columns {
            if matches!(col.kind, ColumnKind::String | ColumnKind::OptString) {
                col.byte_offset = cursor;
                cursor += 8;
            }
        }
        for col in &mut columns {
            if matches!(col.kind, ColumnKind::Bool | ColumnKind::OptBool) {
                col.byte_offset = cursor;
                cursor += 1;
            }
        }
        let presence_offset = cursor;
        cursor += opt_count.div_ceil(8);
        let row_stride = (cursor + 7) & !7;
        let schema_hash = compute_schema_hash(&columns);

        Ok(Self {
            columns,
            row_stride,
            presence_offset,
            opt_count,
            schema_hash,
        })
    }

    /// Compiled columns in declared Contract field order.
    pub fn columns(&self) -> &[SlabColumn] {
        &self.columns
    }

    /// Fixed byte stride per row (always a multiple of 8).
    pub fn row_stride(&self) -> usize {
        self.row_stride
    }

    /// Byte offset of the optional-field presence bitset within each row.
    pub fn presence_offset(&self) -> usize {
        self.presence_offset
    }

    /// Number of optional columns in this layout.
    pub fn opt_count(&self) -> usize {
        self.opt_count
    }

    /// Deterministic FNV-1a 32-bit digest of the declared field names and column kinds.
    pub fn schema_hash(&self) -> u32 {
        self.schema_hash
    }
}

fn compute_schema_hash(columns: &[SlabColumn]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    let mix = |h: &mut u32, bytes: &[u8]| {
        for &b in bytes {
            *h = (*h ^ u32::from(b)).wrapping_mul(0x0100_0193);
        }
    };
    mix(&mut h, &(columns.len() as u32).to_le_bytes());
    for col in columns {
        mix(&mut h, &[col.kind.tag()]);
        mix(&mut h, &(col.name.len() as u32).to_le_bytes());
        mix(&mut h, col.name.as_bytes());
    }
    h
}

#[inline]
fn utf16_len_fast(s: &str) -> u32 {
    if s.is_ascii() {
        s.len() as u32
    } else {
        s.encode_utf16().count() as u32
    }
}

/// Encode a slice of `Value::Record` rows into a newly allocated `TypedSlab` v1 buffer.
pub fn encode_rows(
    rows: &[Value],
    layout: &SlabLayout,
    unit: StringOffsetUnit,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    encode_rows_into(rows, layout, unit, &mut out)?;
    Ok(out)
}

/// Encode a slice of `Value::Record` rows into a reusable `Vec<u8>` buffer (`out` is cleared).
pub fn encode_rows_into(
    rows: &[Value],
    layout: &SlabLayout,
    unit: StringOffsetUnit,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    let row_count = u32::try_from(rows.len()).map_err(|_| "row count exceeds u32")?;
    let field_count = u32::try_from(layout.columns.len()).map_err(|_| "field count exceeds u32")?;
    let row_table_bytes = rows
        .len()
        .checked_mul(layout.row_stride)
        .ok_or("row table byte size overflow")?;
    let string_pool_offset = SLAB_HEADER_BYTES
        .checked_add(row_table_bytes)
        .ok_or("string pool offset overflow")?;
    let string_pool_offset_u32 =
        u32::try_from(string_pool_offset).map_err(|_| "string pool offset exceeds u32")?;

    // Validate rows and measure total string pool size before writing so we allocate once.
    let mut string_pool_bytes = 0usize;
    for (row_idx, row) in rows.iter().enumerate() {
        let Value::Record(fields) = row else {
            return Err(format!("row {row_idx}: expected a record"));
        };
        if fields.len() != layout.columns.len() {
            return Err(format!(
                "row {row_idx}: record has {} fields, layout declares {}",
                fields.len(),
                layout.columns.len()
            ));
        }
        for (val, col) in fields.iter().zip(layout.columns.iter()) {
            match (col.kind, val) {
                (ColumnKind::Number, Value::Number(n)) => {
                    if !n.is_finite() {
                        return Err(format!(
                            "row {row_idx} field `{}`: non-finite number",
                            col.name
                        ));
                    }
                }
                (ColumnKind::Bool, Value::Bool(_)) | (ColumnKind::Unit, Value::Unit) => {}
                (ColumnKind::String, s @ str_value!()) => {
                    string_pool_bytes = string_pool_bytes
                        .checked_add(s.as_str().unwrap_or_default().len())
                        .ok_or("string pool size overflow")?;
                }
                (ColumnKind::OptNumber, Value::Option(None))
                | (ColumnKind::OptBool, Value::Option(None))
                | (ColumnKind::OptString, Value::Option(None)) => {}
                (ColumnKind::OptNumber, Value::Option(Some(inner))) => match inner.as_ref() {
                    Value::Number(n) if n.is_finite() => {}
                    Value::Number(_) => {
                        return Err(format!(
                            "row {row_idx} field `{}`: non-finite number",
                            col.name
                        ));
                    }
                    _ => {
                        return Err(format!(
                            "row {row_idx} field `{}`: expected option<number>",
                            col.name
                        ));
                    }
                },
                (ColumnKind::OptBool, Value::Option(Some(inner))) => {
                    if !matches!(inner.as_ref(), Value::Bool(_)) {
                        return Err(format!(
                            "row {row_idx} field `{}`: expected option<bool>",
                            col.name
                        ));
                    }
                }
                (ColumnKind::OptString, Value::Option(Some(inner))) => match inner.as_ref() {
                    s @ str_value!() => {
                        string_pool_bytes = string_pool_bytes
                            .checked_add(s.as_str().unwrap_or_default().len())
                            .ok_or("string pool size overflow")?;
                    }
                    _ => {
                        return Err(format!(
                            "row {row_idx} field `{}`: expected option<string>",
                            col.name
                        ));
                    }
                },
                _ => {
                    return Err(format!(
                        "row {row_idx} field `{}`: value does not match declared column kind",
                        col.name
                    ));
                }
            }
        }
    }

    let total_bytes = string_pool_offset
        .checked_add(string_pool_bytes)
        .ok_or("total slab size overflow")?;
    let total_bytes_u32 =
        u32::try_from(total_bytes).map_err(|_| "total slab byte size exceeds u32")?;

    out.clear();
    out.resize(total_bytes, 0);

    let flags = match unit {
        StringOffsetUnit::Utf8Bytes => 0u32,
        StringOffsetUnit::Utf16CodeUnits => FLAG_STR_OFFS_UTF16,
    };
    out[0..4].copy_from_slice(&SLAB_MAGIC.to_le_bytes());
    out[4..8].copy_from_slice(&flags.to_le_bytes());
    out[8..12].copy_from_slice(&row_count.to_le_bytes());
    out[12..16].copy_from_slice(&(layout.row_stride as u32).to_le_bytes());
    out[16..20].copy_from_slice(&field_count.to_le_bytes());
    out[20..24].copy_from_slice(&string_pool_offset_u32.to_le_bytes());
    out[24..28].copy_from_slice(&total_bytes_u32.to_le_bytes());
    out[28..32].copy_from_slice(&layout.schema_hash.to_le_bytes());

    let mut byte_cursor = string_pool_offset;
    let mut str_cursor: u32 = 0;

    for (row_idx, row) in rows.iter().enumerate() {
        let Value::Record(fields) = row else {
            unreachable!("validated above");
        };
        let row_base = SLAB_HEADER_BYTES + row_idx * layout.row_stride;
        for (val, col) in fields.iter().zip(layout.columns.iter()) {
            let cell = row_base + col.byte_offset;
            match (col.kind, val) {
                (ColumnKind::Number, Value::Number(n)) => {
                    out[cell..cell + 8].copy_from_slice(&n.to_le_bytes());
                }
                (ColumnKind::Bool, Value::Bool(b)) => {
                    out[cell] = u8::from(*b);
                }
                (ColumnKind::Unit, Value::Unit) => {}
                (ColumnKind::String, s @ str_value!()) => {
                    write_pool_str(
                        s.as_str().unwrap_or_default(),
                        unit,
                        out,
                        cell,
                        &mut byte_cursor,
                        &mut str_cursor,
                    )?;
                }
                (
                    ColumnKind::OptNumber | ColumnKind::OptBool | ColumnKind::OptString,
                    Value::Option(None),
                ) => {}
                (ColumnKind::OptNumber, Value::Option(Some(inner))) => {
                    if let Value::Number(n) = inner.as_ref() {
                        set_present(out, row_base + layout.presence_offset, col.opt_bit.unwrap());
                        out[cell..cell + 8].copy_from_slice(&n.to_le_bytes());
                    }
                }
                (ColumnKind::OptBool, Value::Option(Some(inner))) => {
                    if let Value::Bool(b) = inner.as_ref() {
                        set_present(out, row_base + layout.presence_offset, col.opt_bit.unwrap());
                        out[cell] = u8::from(*b);
                    }
                }
                (ColumnKind::OptString, Value::Option(Some(inner))) => {
                    if let s @ str_value!() = inner.as_ref() {
                        set_present(out, row_base + layout.presence_offset, col.opt_bit.unwrap());
                        write_pool_str(
                            s.as_str().unwrap_or_default(),
                            unit,
                            out,
                            cell,
                            &mut byte_cursor,
                            &mut str_cursor,
                        )?;
                    }
                }
                _ => unreachable!("validated above"),
            }
        }
    }

    Ok(())
}

#[inline]
fn set_present(buf: &mut [u8], bitset_base: usize, bit: usize) {
    buf[bitset_base + (bit >> 3)] |= 1u8 << (bit & 7);
}

#[inline]
fn is_present_raw(buf: &[u8], bitset_base: usize, bit: usize) -> bool {
    (buf[bitset_base + (bit >> 3)] & (1u8 << (bit & 7))) != 0
}

#[inline]
fn write_pool_str(
    s: &str,
    unit: StringOffsetUnit,
    out: &mut [u8],
    cell: usize,
    byte_cursor: &mut usize,
    str_cursor: &mut u32,
) -> Result<(), String> {
    let bytes = s.as_bytes();
    let off = *str_cursor;
    let len = match unit {
        StringOffsetUnit::Utf8Bytes => u32::try_from(bytes.len()).map_err(|_| "string too long")?,
        StringOffsetUnit::Utf16CodeUnits => utf16_len_fast(s),
    };
    *str_cursor = str_cursor
        .checked_add(len)
        .ok_or("string pool index overflow")?;
    out[cell..cell + 4].copy_from_slice(&off.to_le_bytes());
    out[cell + 4..cell + 8].copy_from_slice(&len.to_le_bytes());
    out[*byte_cursor..*byte_cursor + bytes.len()].copy_from_slice(bytes);
    *byte_cursor += bytes.len();
    Ok(())
}

/// Validated zero-copy reader over a `TypedSlab` v1 byte slice.
pub struct SlabView<'a> {
    bytes: &'a [u8],
    layout: &'a SlabLayout,
    row_count: usize,
    pool_str: &'a str,
    utf16_offsets: bool,
    /// Only populated when `utf16_offsets && !pool_str.is_ascii()`: maps UTF-16 code-unit
    /// index `u` -> UTF-8 byte offset (`usize::MAX` for the trailing half of a surrogate pair).
    utf16_to_byte: Option<Vec<usize>>,
}

impl<'a> SlabView<'a> {
    /// Validate header, alignment, schema hash, bounds, and UTF-8 string pool in one pass.
    pub fn open(bytes: &'a [u8], layout: &'a SlabLayout) -> Result<Self, String> {
        if bytes.len() < SLAB_HEADER_BYTES {
            return Err("truncated TypedSlab header".into());
        }
        let magic = read_u32(bytes, 0);
        if magic != SLAB_MAGIC {
            return Err(format!("invalid TypedSlab magic 0x{magic:08x}"));
        }
        let flags = read_u32(bytes, 4);
        if (flags & !FLAG_STR_OFFS_UTF16) != 0 {
            return Err(format!("unsupported TypedSlab flags 0x{flags:08x}"));
        }
        let row_count = read_u32(bytes, 8) as usize;
        let row_stride = read_u32(bytes, 12) as usize;
        let field_count = read_u32(bytes, 16) as usize;
        let pool_offset = read_u32(bytes, 20) as usize;
        let total_bytes = read_u32(bytes, 24) as usize;
        let schema_hash = read_u32(bytes, 28);

        if schema_hash != layout.schema_hash {
            return Err(format!(
                "TypedSlab schema hash mismatch: got 0x{schema_hash:08x}, expected 0x{:08x}",
                layout.schema_hash
            ));
        }
        if field_count != layout.columns.len() {
            return Err(format!(
                "TypedSlab field count mismatch: got {field_count}, expected {}",
                layout.columns.len()
            ));
        }
        if row_stride != layout.row_stride || (row_stride & 7) != 0 {
            return Err(format!(
                "TypedSlab row stride mismatch: got {row_stride}, expected {}",
                layout.row_stride
            ));
        }
        let expected_pool_offset = row_count
            .checked_mul(row_stride)
            .and_then(|n| n.checked_add(SLAB_HEADER_BYTES))
            .ok_or("TypedSlab row table overflow")?;
        if pool_offset != expected_pool_offset {
            return Err("TypedSlab string pool offset does not match header dimensions".into());
        }
        if total_bytes < pool_offset || total_bytes != bytes.len() {
            return Err(format!(
                "TypedSlab length mismatch: header declares {total_bytes} bytes, buffer has {}",
                bytes.len()
            ));
        }
        let pool_str = std::str::from_utf8(&bytes[pool_offset..total_bytes])
            .map_err(|e| format!("invalid UTF-8 in TypedSlab string pool: {e}"))?;
        let utf16_offsets = (flags & FLAG_STR_OFFS_UTF16) != 0;
        let utf16_to_byte = if utf16_offsets && !pool_str.is_ascii() {
            Some(build_utf16_index(pool_str))
        } else {
            None
        };

        Ok(Self {
            bytes,
            layout,
            row_count,
            pool_str,
            utf16_offsets,
            utf16_to_byte,
        })
    }

    /// Number of rows in the slab.
    #[inline]
    pub fn len(&self) -> usize {
        self.row_count
    }

    /// Returns `true` if the slab has zero rows.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.row_count == 0
    }

    /// Returns `true` if the slab stores UTF-16 code-unit string offsets.
    #[inline]
    pub fn uses_utf16_offsets(&self) -> bool {
        self.utf16_offsets
    }

    /// Read a `Number` or `Option<Number>` column at `(row, col_index)` without allocating.
    pub fn f64_at(&self, row: usize, col_index: usize) -> Result<Option<f64>, String> {
        let (row_base, col) = self.cell_meta(row, col_index)?;
        match col.kind {
            ColumnKind::Number => {}
            ColumnKind::OptNumber => {
                if !is_present_raw(
                    self.bytes,
                    row_base + self.layout.presence_offset,
                    col.opt_bit.unwrap(),
                ) {
                    return Ok(None);
                }
            }
            _ => return Err(format!("column `{}` is not a number", col.name)),
        }
        let n = read_f64(self.bytes, row_base + col.byte_offset);
        if !n.is_finite() {
            return Err(format!("row {row} field `{}`: non-finite number", col.name));
        }
        Ok(Some(n))
    }

    /// Read a `Bool` or `Option<Bool>` column at `(row, col_index)` without allocating.
    pub fn bool_at(&self, row: usize, col_index: usize) -> Result<Option<bool>, String> {
        let (row_base, col) = self.cell_meta(row, col_index)?;
        match col.kind {
            ColumnKind::Bool => {}
            ColumnKind::OptBool => {
                if !is_present_raw(
                    self.bytes,
                    row_base + self.layout.presence_offset,
                    col.opt_bit.unwrap(),
                ) {
                    return Ok(None);
                }
            }
            _ => return Err(format!("column `{}` is not a bool", col.name)),
        }
        match self.bytes[row_base + col.byte_offset] {
            0 => Ok(Some(false)),
            1 => Ok(Some(true)),
            other => Err(format!(
                "row {row} field `{}`: invalid bool tag {other}",
                col.name
            )),
        }
    }

    /// Borrow a `String` or `Option<String>` column at `(row, col_index)` zero-copy.
    pub fn str_at(&self, row: usize, col_index: usize) -> Result<Option<&'a str>, String> {
        let (row_base, col) = self.cell_meta(row, col_index)?;
        match col.kind {
            ColumnKind::String => {}
            ColumnKind::OptString => {
                if !is_present_raw(
                    self.bytes,
                    row_base + self.layout.presence_offset,
                    col.opt_bit.unwrap(),
                ) {
                    return Ok(None);
                }
            }
            _ => return Err(format!("column `{}` is not a string", col.name)),
        }
        let cell = row_base + col.byte_offset;
        let off = read_u32(self.bytes, cell) as usize;
        let len = read_u32(self.bytes, cell + 4) as usize;
        let end = off
            .checked_add(len)
            .ok_or_else(|| format!("row {row} field `{}`: string slice overflow", col.name))?;
        let (byte_start, byte_end) = if let Some(map) = &self.utf16_to_byte {
            let s = *map.get(off).ok_or_else(|| {
                format!(
                    "row {row} field `{}`: UTF-16 offset {off} out of bounds",
                    col.name
                )
            })?;
            let e = *map.get(end).ok_or_else(|| {
                format!(
                    "row {row} field `{}`: UTF-16 end {end} out of bounds",
                    col.name
                )
            })?;
            if s == usize::MAX || e == usize::MAX || s > e {
                return Err(format!(
                    "row {row} field `{}`: UTF-16 slice splits surrogate pair",
                    col.name
                ));
            }
            (s, e)
        } else {
            if end > self.pool_str.len()
                || !self.pool_str.is_char_boundary(off)
                || !self.pool_str.is_char_boundary(end)
            {
                return Err(format!(
                    "row {row} field `{}`: string slice [{off}..{end}] out of bounds or mid-codepoint",
                    col.name
                ));
            }
            (off, end)
        };
        Ok(Some(&self.pool_str[byte_start..byte_end]))
    }

    #[inline]
    fn cell_meta(&self, row: usize, col_index: usize) -> Result<(usize, &'a SlabColumn), String> {
        if row >= self.row_count {
            return Err(format!(
                "row index {row} out of bounds (len {})",
                self.row_count
            ));
        }
        let col = self
            .layout
            .columns
            .get(col_index)
            .ok_or_else(|| format!("column index {col_index} out of bounds"))?;
        Ok((SLAB_HEADER_BYTES + row * self.layout.row_stride, col))
    }

    /// Materialize every row into `exact_plan::Value::Record`s, validating every cell.
    pub fn decode_all(&self) -> Result<Vec<Value>, String> {
        let mut out = Vec::with_capacity(self.row_count);
        for row in 0..self.row_count {
            let mut fields = Vec::with_capacity(self.layout.columns.len());
            for (col_idx, col) in self.layout.columns.iter().enumerate() {
                let val = match col.kind {
                    ColumnKind::Number => Value::Number(self.f64_at(row, col_idx)?.unwrap()),
                    ColumnKind::Bool => Value::Bool(self.bool_at(row, col_idx)?.unwrap()),
                    ColumnKind::String => Value::str(self.str_at(row, col_idx)?.unwrap()),
                    ColumnKind::Unit => Value::Unit,
                    ColumnKind::OptNumber => match self.f64_at(row, col_idx)? {
                        Some(n) => Value::Option(Some(Rc::new(Value::Number(n)))),
                        None => Value::Option(None),
                    },
                    ColumnKind::OptBool => match self.bool_at(row, col_idx)? {
                        Some(b) => Value::Option(Some(Rc::new(Value::Bool(b)))),
                        None => Value::Option(None),
                    },
                    ColumnKind::OptString => match self.str_at(row, col_idx)? {
                        Some(s) => Value::Option(Some(Rc::new(Value::str(s)))),
                        None => Value::Option(None),
                    },
                };
                fields.push(val);
            }
            out.push(Value::record(fields));
        }
        Ok(out)
    }
}

/// Validate and decode a `TypedSlab` v1 byte slice into `exact_plan::Value::Record`s.
pub fn decode_rows(bytes: &[u8], layout: &SlabLayout) -> Result<Vec<Value>, String> {
    SlabView::open(bytes, layout)?.decode_all()
}

fn build_utf16_index(s: &str) -> Vec<usize> {
    let mut map = Vec::with_capacity(s.len() + 1);
    for (byte_idx, ch) in s.char_indices() {
        map.push(byte_idx);
        if ch.len_utf16() == 2 {
            map.push(usize::MAX);
        }
    }
    map.push(s.len());
    map
}

#[inline]
fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

#[inline]
fn read_f64(bytes: &[u8], offset: usize) -> f64 {
    f64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}
