//! The scene: one retained description of what is shown, published as typed revisions
//! (LLP 1172.023.000). The table owns the records and their readers.
#![forbid(unsafe_code)]
use std::collections::BTreeMap;

#[cfg(not(exact_typography))]
include!(concat!(env!("OUT_DIR"), "/scene.rs"));
#[cfg(exact_typography)]
include!(concat!(env!("OUT_DIR"), "/scene-typography.rs"));
include!("headers.rs");
scene_headers!(TYPOGRAPHY_C_HEADER, TYPOGRAPHY_SWIFT, "-typography");
scene_headers!(C_HEADER, SWIFT, "");
/// The UIKit presentation of the accessibility roles and states, compiled into an app that
/// uses one.
pub const ACCESSIBILITY_SWIFT: &str =
    include_str!(concat!(env!("OUT_DIR"), "/SceneAccessibility.swift"));
pub mod access;
#[cfg(not(exact_scene_colours))]
mod paint;
mod producer;
mod read;
mod receipts;
mod sides;
mod snapshot;
pub mod text;
mod walk;
pub use producer::Producer;
pub use snapshot::Snapshot;
pub use walk::{walk, Access, Facts};
use walk::{walk_into, Sink};

include!("revision.rs");

#[cfg(test)]
mod tests;

#[cfg(any(exact_native, feature = "native_headers"))]
scene_headers!(NATIVE_C_HEADER, NATIVE_SWIFT, "-native");
#[cfg(any(exact_native, feature = "native_headers"))]
scene_headers!(NATIVE_IMAGES_C_HEADER, NATIVE_IMAGES_SWIFT, "-images-native");

#[cfg(feature = "native_headers")]
pub const ADMISSION_HEADERS: [(&str, &str); 2] =
    [scene_header_pair!("-admission"), scene_header_pair!("-images-admission")];

#[cfg(exact_native)]
mod presented_stack;
#[cfg(exact_native)]
pub use presented_stack::PresentedStack;

#[cfg(exact_scene_colours)]
#[path = "paint.rs"]
mod native_paint;
#[cfg(exact_scene_colours)]
#[path = "role_paint.rs"]
mod paint;
