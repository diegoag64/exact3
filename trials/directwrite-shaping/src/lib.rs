//! Hostless DirectWrite shaping qualification trial.
//!
//! Qualifies `IDWriteTextAnalyzer`, `IDWriteFontFallback`, explicit
//! `IDWriteFontFace5` variation-axis instancing, and `IDWriteInMemoryFontFileLoader`
//! against `LLP 1172.004` E6, E13, and step 16 ahead of any painted Windows host
//! (`LLP 1172.023.006` D7). Carries no GPU, swap-chain, or window code.

#![deny(missing_docs)]

pub mod contract;
pub mod corpus;
#[cfg(windows)]
pub mod dwrite;
pub mod qualify;
