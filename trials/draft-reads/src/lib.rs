//! A census of reads that follow a write inside one Contract action
//! (LLP 1177.014). See `README.md`.

pub mod analysis;
pub mod embedded;
pub mod population;
pub mod rewrite;
pub mod scan;
pub mod workarounds;
