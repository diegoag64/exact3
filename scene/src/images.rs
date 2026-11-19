//! Image-capable tables, selected only by image hosts; the algorithms are shared with core.
#[cfg(not(exact_typography))]
include!(concat!(env!("OUT_DIR"), "/scene-images.rs"));
#[cfg(exact_typography)]
include!(concat!(env!("OUT_DIR"), "/scene-images-typography.rs"));
pub const TYPOGRAPHY_C_HEADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/Scene-images-typography.h"));
pub const TYPOGRAPHY_SWIFT: &str =
    include_str!(concat!(env!("OUT_DIR"), "/Scene-images-typography.swift"));
pub const C_HEADER: &str = include_str!(concat!(env!("OUT_DIR"), "/Scene-images.h"));
pub const SWIFT: &str = include_str!(concat!(env!("OUT_DIR"), "/Scene-images.swift"));
pub const ACCESSIBILITY_SWIFT: &str =
    include_str!(concat!(env!("OUT_DIR"), "/SceneAccessibility-images.swift"));
use std::collections::BTreeMap;
#[path = "access.rs"]
pub mod access;
#[cfg(any(not(exact_vectors), exact_vector_images))]
#[path = "image.rs"]
mod image;
mod native_paint {
    include!(concat!(env!("OUT_DIR"), "/paint-images.rs"));
}
#[path = "producer.rs"]
mod producer;
#[path = "read.rs"]
mod read;
#[path = "receipts.rs"]
mod receipts;
#[path = "sides.rs"]
mod sides;
#[path = "snapshot.rs"]
mod snapshot;
#[path = "walk.rs"]
mod walk;
pub use producer::Producer;
pub use snapshot::Snapshot;
pub use walk::{walk, Access, Facts};
use walk::{walk_into, Sink};
include!(concat!(env!("OUT_DIR"), "/body-images.rs"));
mod paint {
    pub(crate) use super::native_paint::order;
    pub(crate) fn record<S: super::Sink>(
        kernel: &exact_kernel::Kernel,
        node: &exact_kernel::NodeRef<'_>,
        sink: &mut S,
        colour: bool,
    ) -> super::Refusal {
        super::native_paint::record(kernel, node, sink, colour)?;
        #[cfg(any(not(exact_vectors), exact_vector_images))]
        {
            super::image::record(node, sink)
        }
        #[cfg(all(exact_vectors, not(exact_vector_images)))]
        {
            if node.node_type == exact_kernel::NodeType::Image {
                Err("image needs the combined image and vector catalogue; rebuild the app".into())
            } else {
                Ok(())
            }
        }
    }
}

pub const VECTORS_C_HEADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/Scene-images-vectors.h"));
pub const VECTORS_SWIFT: &str =
    include_str!(concat!(env!("OUT_DIR"), "/Scene-images-vectors.swift"));

pub const VECTORS_TYPOGRAPHY_C_HEADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/Scene-images-vectors-typography.h"));
pub const VECTORS_TYPOGRAPHY_SWIFT: &str =
    include_str!(concat!(env!("OUT_DIR"), "/Scene-images-vectors-typography.swift"));
pub const VECTORS_NATIVE_C_HEADER: &str =
    include_str!(concat!(env!("OUT_DIR"), "/Scene-images-vectors-native.h"));
pub const VECTORS_NATIVE_SWIFT: &str =
    include_str!(concat!(env!("OUT_DIR"), "/Scene-images-vectors-native.swift"));

pub const VECTORS_ADMISSION_HEADERS: (&str, &str) = (
    include_str!(concat!(env!("OUT_DIR"), "/Scene-images-vectors-admission.h")),
    include_str!(concat!(env!("OUT_DIR"), "/Scene-images-vectors-admission.swift")),
);

#[cfg(exact_native)]
#[path = "presented_stack.rs"]
mod presented_stack;
#[cfg(exact_native)]
pub use presented_stack::PresentedStack;
