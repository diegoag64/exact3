#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

mod checkpoint;
mod engine;
pub mod fixtures;
mod protocol;
mod record;

pub use engine::*;
pub use protocol::*;
pub use record::*;

#[cfg(test)]
extern crate self as exact_model;
#[cfg(test)]
#[path = "../../explore/src/search.rs"]
mod search;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_fix;

#[cfg(test)]
mod tests_round2;
