//! The presentation reader of canonical rows baked by the scene tool.
use crate::{authoring::LookRow, data, GlobalOut, Out, ViewTick};

/// Canonical rows owned by a game's authored listing, never by the shared core.
#[derive(Clone, Copy)]
pub struct LookBake {
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    pub(crate) description: u64,
    pub(crate) rows: &'static [(u64, u64, &'static [u8])],
}
impl LookBake {
    /// Carries the tool's checked constants without exposing them to a tick.
    #[doc(hidden)]
    pub const fn new(description: u64, rows: &'static [(u64, u64, &'static [u8])]) -> Self {
        let _ = description;
        Self {
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            description,
            rows,
        }
    }
    /// The description this opaque provider was baked from.
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    pub fn description(self) -> u64 {
        self.description
    }
}
/// Checks the listing's bake against this game's description before it presents.
pub fn look_bake<G: crate::Game, A: crate::authoring::Authored>(
) -> Result<Option<LookBake>, data::refusal::Fragment> {
    let bake = A::bake();
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    if let Some(bake) = bake {
        let expected = crate::authoring::describe::<G, A>()
            .unwrap_or_else(|error| panic!("{error}"))
            .digest();
        if bake.description != expected {
            return Err(crate::present::scopes::description(
                bake.description,
                expected,
            ));
        }
    }
    Ok(bake)
}
pub(crate) fn bytes(bake: Option<LookBake>, id: (u64, u64)) -> Option<&'static [u8]> {
    let rows = bake?.rows;
    rows.binary_search_by_key(&id, |r| (r.0, r.1))
        .ok()
        .map(|i| rows[i].2)
}
pub(crate) fn baked<T: LookRow>(bake: Option<LookBake>, key: &str) -> T {
    declared::<T>(key);
    let id = (data::fnv1a(T::NAME.as_bytes()), data::fnv1a(key.as_bytes()));
    bytes(bake, id)
        .and_then(|bytes| data::decode(bytes).ok())
        .unwrap_or_else(|| crate::present::scopes::missing(T::NAME, key.into()))
}
pub(crate) fn declared<T: LookRow>(key: &str) {
    if !T::KEYS.contains(&key) {
        crate::present::scopes::missing(T::NAME, key.into());
    }
}
fn read<T: LookRow>(
    key: &str,
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))] rows: Option<&crate::LookRows>,
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))] bake: Option<LookBake>,
) -> T {
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    {
        crate::LookRows::get(rows, bake, key)
    }
    #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
    {
        baked(T::BAKE, key)
    }
}
impl GlobalOut<'_> {
    /// Reads a baked row or its development override; refuses a missing key.
    pub fn look_row<T: LookRow>(&self, key: &str) -> T {
        #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
        self.recorder.record(crate::read::Dependency::Look(
            data::fnv1a(T::NAME.as_bytes()),
            data::fnv1a(key.as_bytes()),
        ));
        read(
            key,
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            self.look_rows,
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            self.bake,
        )
    }
}
impl Out<'_> {
    /// Reads a baked row or its development override; refuses a missing key.
    pub fn look_row<T: LookRow>(&self, key: &str) -> T {
        self.global.look_row(key)
    }
}
impl ViewTick<'_> {
    /// Reads the presentation row without retaining a dependency.
    pub fn look_row<T: LookRow>(&self, key: &str) -> T {
        read(
            key,
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            self.look_rows,
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            self.bake,
        )
    }
}
