//! Shared CSS and HTML projection for the JavaScript target (LLP 1177 §2).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(any(test, feature = "reference-host"))]
pub mod batch;
#[cfg(test)]
mod batch_tests;
mod browser;
pub mod colors;
pub mod css;
#[cfg(any(test, feature = "reference-host"))]
pub mod host;
#[cfg(not(any(test, feature = "reference-host")))]
#[path = "projection.rs"]
pub mod host;
mod json;
pub mod link;
pub mod motion;
mod projection_layers;
mod text_box_css;

pub use host::document;
#[cfg(any(test, feature = "reference-host"))]
pub use host::{DragHooks, Host, HostError, HostLinks};
pub use link::{link, AnimationsLink, Linked};
