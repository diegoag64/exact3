//! Opt-in deterministic meshlet/QEM-LOD baking, `EXCM1` codec, reverse-Z full-pass
//! NPOT Hi-Z compute pyramid, and GPU-driven indirect culling (LLP 1183.029).
//!
//! Games that do not opt into clustered geometry do not depend on this crate and
//! link zero bytes of cluster code (LLP 1183 D0, D10).

#![forbid(unsafe_code)]

mod builder;
mod codec;
mod cull;
mod hiz;

pub use builder::{build_clustered_mesh, BuildOptions, MAX_CLUSTER_TRIS, MAX_CLUSTER_VERTS};
pub use codec::{
    decode_excm1, encode_excm1, ClusterDesc, ClusterError, ClusterVertex, ClusteredMesh, LodRange,
    EXCM1_MAGIC, EXCM1_VERSION, MAX_EXCM1_BYTES, MAX_LOD_LEVELS,
};
pub use cull::{
    cpu_cull_reference, extract_frustum_planes, CullBindings, CullCamera, CullItem, CullMode,
    CullPass, CullPipelineHandles, DrawIndexedIndirectArgs, CULL_ENTRY, CULL_SHADER,
    CULL_WORKGROUP_SIZE,
};
pub use hiz::{
    cpu_build_hiz, hiz_mip_count, hiz_mip_size, HizDownsampleHandles, HizPyramidPass,
    HizPyramidResources, HIZ_COPY_ENTRY, HIZ_COPY_SHADER, HIZ_DOWNSAMPLE_ENTRY,
    HIZ_DOWNSAMPLE_SHADER, HIZ_WORKGROUP_SIZE,
};
