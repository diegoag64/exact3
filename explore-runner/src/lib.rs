#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

mod adapter;
mod subject;
pub use subject::{Delivery, Subject};
mod catalog;
mod runtime;
pub use adapter::*;
pub use catalog::*;
pub use runtime::{Carrier, HostPolicy, Prepared};

mod checked;
mod support;
pub use checked::*;
pub use support::*;

pub mod differential;
