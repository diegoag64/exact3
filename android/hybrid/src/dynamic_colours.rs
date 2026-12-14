//! Session-scoped Android Material You dynamic colour palette and `Table::ColourRoles`
//! resolution (`LLP 1095`, `LLP 1115.001`, `P9`, `P12`).
//!
//! Compiled only when `--cfg exact_dynamic_colours` is enabled (`has_colour_roles == 1`).

use crate::delta::rgba_to_argb;
use crate::Session;
use exact_scene::{ColourRole, ColourRoles, Revision, Snapshot};
#[cfg(all(exact_native, exact_scene_admission))]
use exact_scene::{ColourScope, Material, Paint, ScopeAccent, Table};
#[cfg(all(exact_native, exact_scene_admission))]
use std::collections::{BTreeMap, HashSet};

/// Twelve Material 3 roles required to resolve Exact's semantic colour vocabulary per scheme.
pub const DYNAMIC_ROLE_COUNT: usize = 12;

/// Total `i32` ARGB words transferred across JNI (12 light roles followed by 12 dark roles).
pub const DYNAMIC_PALETTE_WORDS: usize = DYNAMIC_ROLE_COUNT * 2;

/// Material 3 role indices matching `ExactDynamicPalette.kt` (light `0..12`, dark `12..24`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum MaterialRole {
    Primary = 0,
    OnPrimary = 1,
    SecondaryContainer = 2,
    Surface = 3,
    OnSurface = 4,
    OnSurfaceVariant = 5,
    SurfaceContainerLow = 6,
    SurfaceContainer = 7,
    SurfaceContainerHigh = 8,
    SurfaceContainerHighest = 9,
    OutlineVariant = 10,
    Error = 11,
}

#[inline]
pub(crate) const fn argb_to_rgba(argb: u32) -> u32 {
    (argb << 8) | (argb >> 24)
}

/// Session-owned dynamic colour state (`P12`: zero process-global state).
#[derive(Default)]
pub(crate) struct DynamicColourState {
    pub palette: Option<DynamicPalette>,
    /// Nodes whose `ColourRoles` row currently references `AccentColorText` mapped to their
    /// last-encoded ancestor chain (`[node, parent, ...]`), tracked only when authored
    /// `accent-color` scopes can exist (`all(exact_native, exact_scene_admission)`).
    #[cfg(all(exact_native, exact_scene_admission))]
    pub accent_text_nodes: BTreeMap<u32, Vec<u32>>,
}

impl Session {
    /// Update this session's Android Material You dynamic palette (24 ARGB `i32` words: 12 light,
    /// 12 dark). Fails closed on wrong length (`P13`); identical updates are a no-op (`P1`).
    pub fn set_dynamic_palette(&mut self, words: &[i32]) -> Result<bool, &'static str> {
        let next = DynamicPalette::from_words(words)
            .ok_or("dynamic-palette.length: expected 24 ARGB role words")?;
        if self.dynamic_colours.palette == Some(next) {
            return Ok(false);
        }
        self.dynamic_colours.palette = Some(next);
        if !self.roots.is_empty() {
            self.pending_theme_refresh = true;
        }
        Ok(true)
    }
}

/// Session-owned Material 3 dynamic palette (`P12`: zero process-global state).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DynamicPalette {
    light: [u32; DYNAMIC_ROLE_COUNT],
    dark: [u32; DYNAMIC_ROLE_COUNT],
}

impl DynamicPalette {
    /// Parse 24 ARGB `i32` words (12 light followed by 12 dark). Returns `None` on length mismatch.
    pub fn from_words(words: &[i32]) -> Option<Self> {
        if words.len() != DYNAMIC_PALETTE_WORDS {
            return None;
        }
        let mut light = [0u32; DYNAMIC_ROLE_COUNT];
        let mut dark = [0u32; DYNAMIC_ROLE_COUNT];
        for i in 0..DYNAMIC_ROLE_COUNT {
            light[i] = words[i] as u32;
            dark[i] = words[DYNAMIC_ROLE_COUNT + i] as u32;
        }
        Some(Self { light, dark })
    }

    #[inline]
    pub const fn role(&self, role: MaterialRole, dark: bool) -> u32 {
        let table = if dark { &self.dark } else { &self.light };
        table[role as usize]
    }
}

/// Mutable RGBA paint channels updated in place by [`apply_paint_roles`].
pub(crate) struct PaintChannels {
    pub bg: u32,
    pub borders: [u32; 4],
}

#[inline]
fn scale_argb_alpha(argb: u32, percent: u32) -> u32 {
    let a = (argb >> 24) & 0xFF;
    let scaled = ((a * percent + 50) / 100).min(255);
    (scaled << 24) | (argb & 0x00FF_FFFF)
}

/// Composite a possibly translucent `fg_argb` over an opaque `bg_argb` (sRGB source-over).
#[cfg(all(exact_native, exact_scene_admission))]
fn composite_over_opaque(fg_argb: u32, bg_argb: u32) -> u32 {
    let a = (fg_argb >> 24) & 0xFF;
    if a == 255 {
        return fg_argb;
    }
    let inv = 255 - a;
    let blend = |shift: u32| -> u32 {
        let f = (fg_argb >> shift) & 0xFF;
        let b = (bg_argb >> shift) & 0xFF;
        (f * a + b * inv + 127) / 255
    };
    0xFF00_0000 | (blend(16) << 16) | (blend(8) << 8) | blend(0)
}

/// WCAG 2.1 relative luminance for an opaque ARGB colour.
#[cfg(all(exact_native, exact_scene_admission))]
fn relative_luminance_argb(argb: u32) -> f32 {
    let linear = |v: u8| {
        let c = v as f32 / 255.0;
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let r = ((argb >> 16) & 0xFF) as u8;
    let g = ((argb >> 8) & 0xFF) as u8;
    let b = (argb & 0xFF) as u8;
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// Choose high-contrast foreground ink (`#FF000000` or `#FFFFFFFF`) for an already-composited
/// opaque effective surface ARGB colour.
#[cfg(all(exact_native, exact_scene_admission))]
fn contrast_ink_on_surface(effective_opaque_argb: u32) -> u32 {
    // Equal-contrast threshold against black and white: sqrt(1.05 * 0.05) - 0.05.
    if relative_luminance_argb(effective_opaque_argb) > 0.179_128_78 {
        0xFF00_0000
    } else {
        0xFFFF_FFFF
    }
}

/// Map an Exact `ColourRole` to its Material 3 role and alpha percentage (`LLP 1115.001`).
/// Non-red/non-blue system hues return `None` and fall back to `exact_schema::COLOR_ROLES`.
pub(crate) const fn material_mapping(role: ColourRole) -> Option<(MaterialRole, u32)> {
    use ColourRole as R;
    use MaterialRole as M;
    match role {
        R::Canvas | R::Background => Some((M::Surface, 100)),
        R::CanvasText | R::Label | R::FieldText | R::HighlightText => Some((M::OnSurface, 100)),
        R::SecondaryLabel | R::Placeholder => Some((M::OnSurfaceVariant, 100)),
        R::TertiaryLabel | R::GrayText => Some((M::OnSurface, 38)),
        R::QuaternaryLabel => Some((M::OnSurface, 12)),
        R::Separator | R::OpaqueSeparator => Some((M::OutlineVariant, 100)),
        R::AccentColor | R::LinkText | R::Link | R::ButtonText | R::SystemBlue | R::Symbol => {
            Some((M::Primary, 100))
        }
        R::AccentColorText => Some((M::OnPrimary, 100)),
        R::Field | R::Fill | R::SecondaryFill | R::TertiaryFill | R::QuaternaryFill => {
            Some((M::SurfaceContainerHighest, 100))
        }
        R::ButtonFace => Some((M::SecondaryContainer, 100)),
        R::SecondaryBackground | R::GroupedBackground => Some((M::SurfaceContainerLow, 100)),
        R::SecondaryGroupedBackground | R::TertiaryBackground => Some((M::SurfaceContainer, 100)),
        R::TertiaryGroupedBackground => Some((M::SurfaceContainerHigh, 100)),
        R::Highlight => Some((M::Primary, 40)),
        R::SystemRed => Some((M::Error, 100)),
        _ => None,
    }
}

/// Whether `role` tracks the nearest enclosing `accent-color` scope override.
#[inline]
pub(crate) const fn role_follows_accent(role: ColourRole) -> bool {
    matches!(
        role,
        ColourRole::AccentColor
            | ColourRole::AccentColorText
            | ColourRole::LinkText
            | ColourRole::Link
            | ColourRole::ButtonText
            | ColourRole::Highlight
            | ColourRole::Symbol
    )
}

/// Whether any active slot in `roles` tracks `accent-color` scope overrides (`P1` invalidation).
pub(crate) fn row_follows_accent(roles: &ColourRoles) -> bool {
    roles.roles().any(|(_, role)| role_follows_accent(role))
}

#[cfg(all(exact_native, exact_scene_admission))]
#[inline]
fn row_uses_accent_text(roles: &ColourRoles) -> bool {
    roles
        .roles()
        .any(|(_, role)| role == ColourRole::AccentColorText)
}

#[cfg(all(exact_native, exact_scene_admission))]
fn fill_ancestor_chain(snap: &Snapshot, tid: u32, out: &mut Vec<u32>) {
    out.clear();
    let mut cur = Some(tid);
    for _ in 0..crate::MAX_SCENE_DEPTH {
        let Some(id) = cur else { break };
        out.push(id);
        cur = snap.parent(id);
    }
}

/// Record `id` and its ancestor chain in `accent_text_nodes` during a whole snapshot encode.
#[cfg(all(exact_native, exact_scene_admission))]
pub(crate) fn record_whole_accent_text(
    snap: &Snapshot,
    id: u32,
    accent_text_nodes: &mut BTreeMap<u32, Vec<u32>>,
) {
    if snap
        .row::<ColourRoles>(id)
        .is_some_and(|(roles, _)| row_uses_accent_text(roles))
    {
        let mut chain = Vec::new();
        fill_ancestor_chain(snap, id, &mut chain);
        accent_text_nodes.insert(id, chain);
    }
}

/// Collect `ColourRoles` invalidations plus `AccentColorText` descendants whose ancestor backdrop
/// (`Paint`, `ColourRoles`, `Material`, `ColourScope`) or ancestor chain changed in `rev`
/// (`P1`: O(0) walk when no node uses `AccentColorText` or when no backdrop/topology changed).
#[cfg(all(exact_native, exact_scene_admission))]
pub(crate) fn collect_role_invalidations(
    snap: &Snapshot,
    rev: &Revision,
    scope_changed: &[u32],
    reparented_roots: &[u32],
    accent_text_nodes: &mut BTreeMap<u32, Vec<u32>>,
) -> Vec<u32> {
    let mut out = Vec::with_capacity(rev.colour_roles.len());
    let mut paint_changed: HashSet<u32> = HashSet::new();
    for r in &rev.removals {
        let id = r.key as u32;
        if r.table == Table::Node as u32 || r.table == Table::ColourRoles as u32 {
            accent_text_nodes.remove(&id);
        }
        if r.table == Table::Paint as u32
            || r.table == Table::ColourRoles as u32
            || r.table == Table::Material as u32
        {
            paint_changed.insert(id);
        }
    }
    for row in &rev.colour_roles {
        out.push(row.node);
        paint_changed.insert(row.node);
        if snap
            .row::<ColourRoles>(row.node)
            .is_some_and(|(roles, _)| row_uses_accent_text(roles))
        {
            let mut chain = Vec::new();
            fill_ancestor_chain(snap, row.node, &mut chain);
            accent_text_nodes.insert(row.node, chain);
        } else {
            accent_text_nodes.remove(&row.node);
        }
    }
    if accent_text_nodes.is_empty() {
        return out;
    }
    for row in &rev.paints {
        paint_changed.insert(row.node);
    }
    for row in &rev.materials {
        paint_changed.insert(row.node);
    }
    paint_changed.extend(scope_changed.iter().copied());
    if paint_changed.is_empty() && reparented_roots.is_empty() {
        return out;
    }
    for (&tid, prev_chain) in accent_text_nodes.iter_mut() {
        let mut hit = false;
        let mut idx = 0usize;
        let mut cur = Some(tid);
        for _ in 0..crate::MAX_SCENE_DEPTH {
            let Some(id) = cur else { break };
            if paint_changed.contains(&id) || prev_chain.get(idx) != Some(&id) {
                hit = true;
            }
            idx += 1;
            cur = snap.parent(id);
        }
        if idx != prev_chain.len() {
            hit = true;
        }
        if hit {
            fill_ancestor_chain(snap, tid, prev_chain);
            out.push(tid);
        }
    }
    out
}

/// Collect `ColourRoles` invalidations when authored `ColourScope` overrides are not compiled in
/// (`P1`: O(|rev.colour_roles|), zero ancestor tracking).
#[cfg(not(all(exact_native, exact_scene_admission)))]
pub(crate) fn collect_role_invalidations(rev: &Revision) -> Vec<u32> {
    rev.colour_roles.iter().map(|row| row.node).collect()
}

/// Resolve the nearest enclosing authored `accent-color` ARGB override (`None` on `auto`/absent).
pub(crate) fn effective_accent_argb(snap: &Snapshot, node: u32, dark: bool) -> Option<u32> {
    #[cfg(all(exact_native, exact_scene_admission))]
    {
        let mut cur = Some(node);
        for _ in 0..crate::MAX_SCENE_DEPTH {
            let Some(id) = cur else { break };
            if let Some((scope, _)) = snap.row::<ColourScope>(id) {
                if scope.accent == ScopeAccent::Rgba as u32 {
                    let rgba = if dark { scope.dark } else { scope.light };
                    return Some(rgba_to_argb(rgba));
                }
                if scope.accent == ScopeAccent::Auto as u32 {
                    return None;
                }
            }
            cur = snap.parent(id);
        }
        None
    }
    #[cfg(not(all(exact_native, exact_scene_admission)))]
    {
        let _ = (snap, node, dark);
        None
    }
}

fn neutral_role_argb(role: ColourRole, dark: bool) -> Option<u32> {
    let idx = (role as u32).checked_sub(1)?;
    let entry = exact_schema::metrics::role_of(u8::try_from(idx).ok()?)?;
    Some(rgba_to_argb(if dark {
        entry.neutral_dark
    } else {
        entry.neutral_light
    }))
}

/// Resolve the effective opaque painted surface behind `AccentColorText` at `node` when an
/// authored `accent-color` (`self_accent`) is translucent.
///
/// Walks `ColourRoles.background`, `Paint`, and `Material` fallback backgrounds up the ancestor
/// chain in exact paint order over the window's host surface (`host_dark`). Any painted
/// `ColourRole::AccentColor` layer stays in its true stack position; only when no ancestor paints
/// `self_accent` is `self_accent` composited on top.
#[cfg(all(exact_native, exact_scene_admission))]
fn resolve_effective_accent_surface_argb(
    snap: &Snapshot,
    node: u32,
    self_accent: u32,
    host_dark: bool,
    palette: Option<&DynamicPalette>,
) -> u32 {
    let mut layers: Vec<u32> = Vec::new();
    let mut saw_self_accent = false;
    let mut cur = Some(node);
    for _ in 0..crate::MAX_SCENE_DEPTH {
        let Some(id) = cur else { break };
        let anc_dark = crate::material::effective_dark(snap, id, host_dark, false);
        let mut argb = snap
            .row::<ColourRoles>(id)
            .and_then(|(roles, _)| match roles.background {
                ColourRole::None => None,
                bg_role => {
                    let accent = if role_follows_accent(bg_role) {
                        effective_accent_argb(snap, id, anc_dark)
                    } else {
                        None
                    };
                    if bg_role == ColourRole::AccentColor && accent == Some(self_accent) {
                        saw_self_accent = true;
                    }
                    resolve_role_argb(bg_role, anc_dark, palette, accent, None)
                }
            })
            .or_else(|| {
                snap.row::<Paint>(id).and_then(|(p, _)| {
                    let rgba = if anc_dark {
                        p.background_dark
                    } else {
                        p.background_light
                    };
                    (rgba & 0xFF != 0).then(|| rgba_to_argb(rgba))
                })
            });
        if argb.is_none() {
            if let Some((mat, _)) = snap.row::<Material>(id) {
                if let Some(rgba) = crate::material::material_background_rgba(mat, anc_dark) {
                    if rgba & 0xFF != 0 {
                        argb = Some(rgba_to_argb(rgba));
                    }
                }
            }
        }
        if let Some(color) = argb {
            layers.push(color);
            if (color >> 24) == 0xFF {
                break;
            }
        }
        cur = snap.parent(id);
    }
    let mut surface = palette
        .map(|pal| pal.role(MaterialRole::Surface, host_dark))
        .or_else(|| neutral_role_argb(ColourRole::Canvas, host_dark))
        .unwrap_or(if host_dark { 0xFF00_0000 } else { 0xFFFF_FFFF });
    for &layer in layers.iter().rev() {
        surface = composite_over_opaque(layer, surface);
    }
    if !saw_self_accent {
        surface = composite_over_opaque(self_accent, surface);
    }
    surface
}

fn resolve_role_argb(
    role: ColourRole,
    dark: bool,
    palette: Option<&DynamicPalette>,
    accent_argb: Option<u32>,
    effective_surface_argb: Option<u32>,
) -> Option<u32> {
    if role == ColourRole::None {
        return None;
    }
    #[cfg(all(exact_native, exact_scene_admission))]
    if let Some(accent) = accent_argb.filter(|_| role_follows_accent(role)) {
        return Some(match role {
            ColourRole::Highlight => scale_argb_alpha(accent, 40),
            ColourRole::AccentColorText => {
                let effective = effective_surface_argb.unwrap_or_else(|| {
                    let base = palette
                        .map(|pal| pal.role(MaterialRole::Surface, dark))
                        .or_else(|| neutral_role_argb(ColourRole::Canvas, dark))
                        .unwrap_or(if dark { 0xFF00_0000 } else { 0xFFFF_FFFF });
                    composite_over_opaque(accent, base)
                });
                contrast_ink_on_surface(effective)
            }
            _ => accent,
        });
    }
    #[cfg(not(all(exact_native, exact_scene_admission)))]
    let _ = (accent_argb, effective_surface_argb);
    if let Some(pal) = palette {
        if let Some((mrole, pct)) = material_mapping(role) {
            let base = pal.role(mrole, dark);
            return Some(if pct == 100 {
                base
            } else {
                scale_argb_alpha(base, pct)
            });
        }
    }
    neutral_role_argb(role, dark)
}

/// Apply `Table::ColourRoles` background and physical border roles onto RGBA `MASK_PAINT` fields.
pub(crate) fn apply_paint_roles(
    snap: &Snapshot,
    node: u32,
    dark: bool,
    host_dark: bool,
    palette: Option<&DynamicPalette>,
    channels: &mut PaintChannels,
) {
    let Some((roles, _)) = snap.row::<ColourRoles>(node) else {
        return;
    };
    let accent = if row_follows_accent(roles) {
        effective_accent_argb(snap, node, dark)
    } else {
        None
    };
    #[cfg(all(exact_native, exact_scene_admission))]
    let effective_surface = match accent {
        Some(a) if (a >> 24) < 0xFF && row_uses_accent_text(roles) => Some(
            resolve_effective_accent_surface_argb(snap, node, a, host_dark, palette),
        ),
        _ => None,
    };
    #[cfg(not(all(exact_native, exact_scene_admission)))]
    let effective_surface: Option<u32> = {
        let _ = host_dark;
        None
    };
    if let Some(c) = resolve_role_argb(roles.background, dark, palette, accent, effective_surface) {
        channels.bg = argb_to_rgba(c);
    }
    let side_roles = [roles.top, roles.right, roles.bottom, roles.left];
    for (idx, role) in side_roles.into_iter().enumerate() {
        if let Some(c) = resolve_role_argb(role, dark, palette, accent, effective_surface) {
            let mut rgba = argb_to_rgba(c);
            if (roles.inset & (1 << idx)) != 0 {
                rgba = exact_core_engine::inset_rgba(rgba, idx == 0 || idx == 3);
            }
            channels.borders[idx] = rgba;
        }
    }
}

/// Apply `Table::ColourRoles` text, raster tint, and symbol tint roles onto ARGB `MASK_TEXT_STYLE`.
pub(crate) fn apply_text_roles(
    snap: &Snapshot,
    node: u32,
    dark: bool,
    host_dark: bool,
    palette: Option<&DynamicPalette>,
    is_symbol: bool,
    text_color_argb: &mut Option<u32>,
) {
    let Some((roles, _)) = snap.row::<ColourRoles>(node) else {
        return;
    };
    // `-exact-tint-color` does not apply to `symbol:` images (`contract/lower/src/symbols/tint.rs`).
    let active_role = if is_symbol {
        roles.symbol_tint
    } else if roles.tint != ColourRole::None {
        roles.tint
    } else {
        roles.text
    };
    if active_role == ColourRole::None {
        return;
    }
    let accent = if role_follows_accent(active_role) {
        effective_accent_argb(snap, node, dark)
    } else {
        None
    };
    #[cfg(all(exact_native, exact_scene_admission))]
    let effective_surface = match accent {
        Some(a) if active_role == ColourRole::AccentColorText && (a >> 24) < 0xFF => Some(
            resolve_effective_accent_surface_argb(snap, node, a, host_dark, palette),
        ),
        _ => None,
    };
    #[cfg(not(all(exact_native, exact_scene_admission)))]
    let effective_surface: Option<u32> = {
        let _ = host_dark;
        None
    };
    if let Some(c) = resolve_role_argb(active_role, dark, palette, accent, effective_surface) {
        *text_color_argb = Some(c);
    }
}
