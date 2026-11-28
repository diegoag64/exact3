//! A game's artifact closure from the requests its producers recorded at build time.
use crate::bake_metal;
use exact_gpu_device::VertexLayout;
use exact_gpu_manifest::{
    MetalMathMode, MetalTarget, encode_metal_manifest, sha256, vertex_layouts_digest,
};
use std::collections::{BTreeMap, btree_map::Entry};

/// The ledger names empty games explicitly. Requests can share a source and layout.
pub type GameShaderLedger<'a> = BTreeMap<&'a str, Vec<ShaderRequest<'a>>>;
pub struct ShaderRequest<'a> {
    pub source_sha256: [u8; 32],
    pub wgsl: &'a str,
    pub vertices: &'a [VertexLayout],
}
pub enum GameTarget {
    Metal(MetalTarget, MetalMathMode),
    #[cfg(feature = "vulkan")]
    Vulkan(crate::SpirvValidator),
}

struct Module<'a> {
    wgsl: &'a str,
    layouts: BTreeMap<[u8; 32], &'a [VertexLayout]>,
}

struct Plan<'a>(BTreeMap<[u8; 32], Module<'a>>);

impl<'a> Plan<'a> {
    fn metal(&self) -> impl Iterator<Item = (&'a str, &'a [VertexLayout])> + '_ {
        self.0
            .values()
            .flat_map(|m| m.layouts.values().map(|layout| (m.wgsl, *layout)))
    }
    #[cfg(any(feature = "vulkan", test))]
    fn vulkan(&self) -> impl Iterator<Item = (&'a str, Vec<&'a [VertexLayout]>)> + '_ {
        self.0
            .values()
            .map(|m| (m.wgsl, m.layouts.values().copied().collect()))
    }
}

fn select<'a>(ledger: &GameShaderLedger<'a>, game: &str) -> Result<Plan<'a>, String> {
    let requests = ledger.get(game).ok_or_else(|| {
        format!("unknown shader census game {game}; fix: register the game before baking")
    })?;
    let mut modules = BTreeMap::new();
    for r in requests {
        let m = match modules.entry(r.source_sha256) {
            Entry::Vacant(e) => {
                if sha256(r.wgsl.as_bytes()) != r.source_sha256 {
                    return Err(format!(
                        "{game}: stale source digest; fix: refresh the shader census"
                    ));
                }
                e.insert(Module {
                    wgsl: r.wgsl,
                    layouts: BTreeMap::new(),
                })
            }
            Entry::Occupied(e) => {
                if !std::ptr::eq(e.get().wgsl, r.wgsl) && e.get().wgsl != r.wgsl {
                    return Err(format!(
                        "{game}: conflicting source for census digest; fix: refresh the shader census"
                    ));
                }
                e.into_mut()
            }
        };
        m.layouts
            .entry(vertex_layouts_digest(r.vertices))
            .or_insert(r.vertices);
    }
    Ok(Plan(modules))
}

/// Returns a complete platform-native manifest or a refusal before publishing any bytes.
pub fn bake_game(
    ledger: &GameShaderLedger<'_>,
    game: &str,
    target: &GameTarget,
) -> Result<Vec<u8>, String> {
    let modules = select(ledger, game)?;
    match target {
        GameTarget::Metal(platform, mode) => {
            let mut entries = modules
                .metal()
                .map(|(source, layout)| bake_metal(source, layout, *platform, *mode))
                .collect::<Result<Vec<_>, _>>()?;
            entries.sort_by_key(|e| (e.key, e.vertex_layouts_hash));
            encode_metal_manifest(&entries)
        }
        #[cfg(feature = "vulkan")]
        GameTarget::Vulkan(validator) => {
            let mut entries = modules
                .vulkan()
                .map(|(source, layouts)| crate::bake_vulkan(source, &layouts, validator))
                .collect::<Result<Vec<_>, _>>()?;
            entries.sort_by_key(|e| e.reflection.key);
            exact_gpu_manifest::encode_vulkan_manifest(&entries)
        }
    }
}

#[cfg(test)]
#[path = "game_tests.rs"]
mod tests;
