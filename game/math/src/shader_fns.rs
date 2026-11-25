//! Functions written once for the CPU and the shader (LLP 1183.003 T5).
//!
//! [`shader_fns!`](crate::shader_fns) takes functions written in the part of Rust
//! that is also WGSL, and gives each as Rust to run and the whole as WGSL text to
//! include. The Rust is the meaning; the text is the same tokens.
//!
//! What a definition may use is what both languages read alike:
//!
//! - `fn name(a: u32, b: f32) -> f32 { ... }` with scalar types (`u32`, `i32`,
//!   `f32`, `bool`), and no tuples, references or generics;
//! - `let` (never `let mut`), `if`, `else` and `return`, operators, literals
//!   that carry their type (`1u32`, `1i32`, `1.0f32`), and calls of the definition's own
//!   functions, of the functions of a module it `use`s, and of `f32(x: u32)`,
//!   `u32(x: f32)`, and `min`, `max` and `select` on `f32`;
//! - parentheses around each operand of `&`, `|`, `<<` and `>>` that is not a name,
//!   a literal or a call, as WGSL asks.
//!
//! A literal carries its type because WGSL evaluates an untyped one, and an
//! expression of untyped ones, at a wider precision than Rust gives it: Rust
//! types `(16777216.0 + 1.0) - 16777216.0` as `f32` and gives 0; WGSL gives 1.
//! The text writes each literal with its suffix in WGSL's form (`1u`, `1i`,
//! `1.0f`), so both halves evaluate every expression in one type, and a literal
//! without a suffix, or with a `_`, fails to compile.
//!
//! No arithmetic in a definition may wrap. WGSL wraps where Rust's checked
//! arithmetic panics, so the Rust refuses what the shader would get wrong.
//! A name WGSL reserves (`target`, `filter`, `type`) or a construct outside this
//! set compiles as Rust and is refused when the text is validated.

/// `f32(x)`: the nearest `f32` to an unsigned integer, as WGSL's conversion.
#[inline]
pub fn f32(x: u32) -> f32 {
    x as f32
}

/// `u32(x)`: a non-negative `f32` rounded toward zero, as WGSL's conversion. A
/// definition converts only values in range.
#[inline]
pub fn u32(x: f32) -> u32 {
    x as u32
}

/// `t` when `c`, else `f`, as WGSL's `select`: both are evaluated.
#[inline]
pub fn select(f: f32, t: f32, c: bool) -> f32 {
    if c {
        t
    } else {
        f
    }
}

/// The lesser of two numbers.
#[inline]
pub fn min(a: f32, b: f32) -> f32 {
    a.min(b)
}

/// The greater of two numbers.
#[inline]
pub fn max(a: f32, b: f32) -> f32 {
    a.max(b)
}

/// Whether `byte` continues a name or a number.
const fn word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// The number literal that starts at `at`: where it ends, and where its type's
/// `32` begins. Refuses a literal that does not carry its type.
const fn literal(text: &[u8], at: usize) -> (usize, usize) {
    let hex = text.len() > at + 1 && text[at] == b'0' && (text[at + 1] | 0x20) == b'x';
    let mut end = at;
    while end < text.len() {
        let byte = text[end];
        if byte == b'_' {
            panic!("a literal in a shader definition has no `_`: WGSL reads none");
        }
        let exponent = !hex && (text[end - 1] | 0x20) == b'e';
        if !(word(byte) || byte == b'.' || (exponent && (byte == b'+' || byte == b'-'))) {
            break;
        }
        end += 1;
    }
    let suffixed = end - at > 3 && text[end - 2] == b'3' && text[end - 1] == b'2';
    let kind = if suffixed { text[end - 3] } else { 0 };
    if !(kind == b'u' || kind == b'i' || (kind == b'f' && !hex)) {
        panic!(
            "a literal in a shader definition carries its type (`1u32`, `1i32`, `1.0f32`): \
             WGSL evaluates an untyped one at another precision"
        );
    }
    (end, end - 2)
}

/// Whether a number literal starts at `at`.
const fn starts(text: &[u8], at: usize) -> bool {
    text[at].is_ascii_digit() && (at == 0 || !word(text[at - 1]))
}

/// The length of Rust tokens' text with each literal's type in WGSL's form.
#[doc(hidden)]
pub const fn typed_length(text: &str) -> usize {
    let text = text.as_bytes();
    let (mut at, mut length) = (0, text.len());
    while at < text.len() {
        if starts(text, at) {
            at = literal(text, at).0;
            length -= 2;
        } else {
            at += 1;
        }
    }
    length
}

/// Rust tokens' text with each literal's type in WGSL's form: `1u32` is `1u`,
/// `1i32` is `1i` and `1.0f32` is `1.0f`.
#[doc(hidden)]
pub const fn typed<const N: usize>(text: &str) -> [u8; N] {
    let text = text.as_bytes();
    let mut out = [0; N];
    let (mut at, mut to) = (0, 0);
    while at < text.len() {
        let (end, kept) = match starts(text, at) {
            true => literal(text, at),
            false => (at + 1, at + 1),
        };
        while at < kept {
            out[to] = text[at];
            (at, to) = (at + 1, to + 1);
        }
        at = end;
    }
    out
}

/// The total length of texts, for [`shader_text!`](crate::shader_text).
#[doc(hidden)]
pub const fn length(parts: &[&str]) -> usize {
    let (mut at, mut total) = (0, 0);
    while at < parts.len() {
        total += parts[at].len();
        at += 1;
    }
    total
}

/// Texts one after another, for [`shader_text!`](crate::shader_text).
#[doc(hidden)]
pub const fn joined<const N: usize>(parts: &[&str]) -> [u8; N] {
    let mut out = [0; N];
    let (mut part, mut at) = (0, 0);
    while part < parts.len() {
        let bytes = parts[part].as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            out[at] = bytes[i];
            at += 1;
            i += 1;
        }
        part += 1;
    }
    out
}

/// Defines functions once, for the CPU and the shader, in the module it is
/// written in: each function as Rust, and `TEXT`, every function as WGSL.
///
/// ```
/// mod ramp {
///     exact_game_math::shader_fns! {
///         /// A point's height on a ramp.
///         fn ramp_height(rise: f32, x: f32) -> f32 {
///             if x <= 0.0f32 {
///                 return 0.0f32;
///             }
///             return rise * min(x, 1.0f32);
///         }
///     }
/// }
/// assert_eq!(ramp::ramp_height(2.0, 0.25), 0.5);
/// assert!(ramp::TEXT.starts_with("fn ramp_height"));
/// assert!(ramp::TEXT.contains("min(x, 1.0f)"));
/// ```
///
/// A definition is a module of its own: it brings `f32`, `u32`, `min` and `max`
/// into its module. A `use a::b;` line brings the functions of another
/// definition into the Rust; its text is that definition's to include
/// ([`shader_text!`](crate::shader_text)).
#[macro_export]
macro_rules! shader_fns {
    (
        $(use $($used:ident)::+;)*
        $(
            $(#[$fn_meta:meta])*
            fn $f:ident($($arg:ident: $ty:ident),* $(,)?) -> $ret:ident { $($body:tt)* }
        )*
    ) => {
        #[allow(unused_imports)]
        use $crate::shader_fns::{f32, max, min, select, u32};
        $(#[allow(unused_imports)] use $($used)::+::*;)*
        $(
            $(#[$fn_meta])*
            #[inline]
            #[allow(clippy::needless_return, clippy::too_many_arguments, unused_parens, dead_code)]
            pub fn $f($($arg: $ty),*) -> $ret { $($body)* }
        )*
        /// These functions as WGSL: the same tokens as the Rust, each literal's
        /// type in WGSL's form.
        pub const TEXT: &str = {
            const RUST: &str = concat!(
                $(stringify!(fn $f($($arg: $ty),*) -> $ret { $($body)* }), "\n",)*
            );
            const BYTES: [u8; $crate::shader_fns::typed_length(RUST)] =
                $crate::shader_fns::typed(RUST);
            match ::core::str::from_utf8(&BYTES) {
                Ok(text) => text,
                Err(_) => panic!("shader text is UTF-8"),
            }
        };
    };
}

/// Definitions' texts as one constant, in the order given: a shader includes
/// each definition's text once, after the texts it uses.
#[macro_export]
macro_rules! shader_text {
    ($($part:expr),+ $(,)?) => {{
        const PARTS: &[&str] = &[$($part),+];
        const BYTES: [u8; $crate::shader_fns::length(PARTS)] = $crate::shader_fns::joined(PARTS);
        match ::core::str::from_utf8(&BYTES) {
            Ok(text) => text,
            Err(_) => panic!("shader text is UTF-8"),
        }
    }};
}
