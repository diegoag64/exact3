//! `#[derive(Data)]` and the `components!` list (LLP 1183 D3, D4), and `assets!`
//! (LLP 1183.006 B2).
//!
//! Each expands to paths under `::exact_game_core`, which a game's logic depends
//! on; `assets!` also to `::exact_game_asset`, which re-exports it.

#![forbid(unsafe_code)]

mod assets;
mod data;
mod list;

use proc_macro::TokenStream;

/// Derives the canonical encoding of a struct or an enum, and checks what it holds.
///
/// - Field tags are small stable integers: declaration order, or `#[data(tag = n)]`.
/// - `#[data(default)]` lets a field be absent from a save written before it existed.
/// - `#[data(name = "…")]` on the type sets the name its id is the hash of.
/// - `#[data(unit = "ticks")]` or `"srgb8"` on a field is its unit in the authoring
///   description (LLP 1183.004 K12), and nowhere in a save or a hash.
/// - A field is inline, `Shared<T>`, or a growing `Vec` or `String` marked
///   `#[data(owned)]`. Anything else is refused, with the field named.
/// - A type whose fields are all inline must be `Copy`: its pages are copied as bytes.
#[proc_macro_derive(Data, attributes(data))]
pub fn derive_data(input: TokenStream) -> TokenStream {
    data::derive(input.into())
        .unwrap_or_else(|e| e.to_compile_error())
        .into()
}

/// Declares a crate's components, in one list.
///
/// ```ignore
/// components! {
///     saved: [Body, Drifter],
///     derived: [Reach],
///     engine: [Contact],
///     looks: [Tint],
///     tracks: [Flash(alpha, scale)],
///     resources: [Wind],
///     cues: [CROSSED],
/// }
/// ```
///
/// `tracks:` names every track field and generates the latest finite `Look::until`.
/// Empty track lists and ends beyond the tick range return `None`.
/// Each type gets its `Component` identity (this crate's list, its place in it, its
/// class) and its class's marker trait, and the crate gets `fn list() -> &'static
/// List` for a game's registration. A saved component or a resource derives `Data`;
/// a derived component implements `Rebuild`; a cue is a `CueKind` constant. An
/// `engine:` component is derived and engine-owned: a game reads it, and only the
/// key of the capability that registers the list writes it, through
/// `exact_game_core::engine`. Each type's writer is declared once here
/// (`WrittenBy`), so its crate cannot make an engine-owned type writable.
#[proc_macro]
pub fn components(input: TokenStream) -> TokenStream {
    list::expand(input.into())
        .unwrap_or_else(|e| e.to_compile_error())
        .into()
}

/// Declares a game's assets: each a constant handle, the hash of its path, and
/// `ASSETS`, every declaration with its file and line. Used through
/// `exact_game_asset::assets!`, whose documentation shows its form.
#[proc_macro]
pub fn assets(input: TokenStream) -> TokenStream {
    assets::expand(input.into())
        .unwrap_or_else(|e| e.to_compile_error())
        .into()
}
