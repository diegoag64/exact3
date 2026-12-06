//! Native terminal host over `CoreEngine`, `exact-scene`, and `TerminalCompanion`
//! (LLP 1211).
//!
//! Linked only by terminal binaries and verification tests; adds zero bytes to
//! non-terminal web, iOS, and Android builds (P9).

/// Width of one terminal character cell in CSS pixels (`1ch`).
pub const COLUMN: f32 = 8.0;
/// Height of one terminal character cell in CSS pixels (`1lh`).
pub const ROW: f32 = 16.0;

pub mod color;
pub mod grid;
pub mod host;
pub mod image;
pub mod inline;
pub mod keys;
pub mod measure;
pub mod paint;
pub mod pointer;
pub mod term;
pub mod vt;

pub use color::ColorDepth;
pub use grid::{CellRect, Grid, Rgb, Style};
pub use host::{After, CallHandler, FixtureHttp, Host, HttpHandler, Mode};
pub use keys::{Decoder, Key, MouseEvent, MouseKind, TermInput};
pub use measure::{columns, wrap_text, CellPlatform};
pub use paint::{paint, PaintContext, Painted};
pub use vt::Vt;
