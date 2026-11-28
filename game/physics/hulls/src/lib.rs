//! A prism and the hull of a point cloud, each an ordinary sealed
//! `ConvexHull3D` of the spatial rigid-body tier (LLP 1188, Added hulls).
#![forbid(unsafe_code)]
mod hulls;
pub use hulls::{AddedHulls, PRISM_SIDES};
