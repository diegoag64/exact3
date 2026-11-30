# `scene/src/vector.rs` silently collapses all non-label platform colour roles (`ColorValue::Role(_)`) to `.label`

**Status:** Closed
**Systems:** scene vector paint publication (`exact_vectors`)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Restricted `scene/src/vector.rs` kind `0` acceptance to the `CanvasText` and `-exact-label` roles and refused all other platform colour roles loudly, with regression tests under `--cfg exact_vectors` in `scene/tests/vectors.rs`.
**Severity:** P2
**Related:** LLP 1184 (Dropped plumbing)

Verification: verified by running.

At `9166f412`, `scene/src/vector.rs:6-13` matches `ColorValue::Role(_) => Ok((0, 0, 0))` for every platform colour role ID when encoding `VectorPaint` rows for `n.text_color()`, `StyleId::Fill`, and `StyleId::Stroke` (`scene/src/vector.rs:14-33`). On UIKit, `apple/vectors/Host.swift:76, 85` interprets kind `0` unconditionally as `UIColor.label`.

### Trigger
Build and run an `<svg>` app with `cfg(exact_vectors)` (all UIKit vector builds in `apple/tool/src/build/vectors.rs:28` and `apple/tool/src/build/prebuilt.rs:150-152`) using either:
1. **Inherited platform colour role:** An ancestor sets a non-label role on `color` (e.g., `column color="AccentColor"` or `color="-exact-secondary-label"`) around `<svg fill="none" stroke="currentColor"><path d="M0 0L24 24"/></svg>`. `vector/src/lower.rs` only inspects `<svg>` and its descendants (so build-time bake succeeds), `scene/src/walk.rs:220-223` does not run `paint::record` text colour checks on a box ancestor, and `<svg>` inherits `ColorValue::Role(6)` (`AccentColor`) in `n.text_color()`.
2. **Dynamically bound platform colour role:** An SVG shape binds `fill`, `stroke`, or `color` to state (e.g., `path d="M0 0L24 24" fill=(danger ? "-exact-system-red" : "gray")`). `vector/src/lower.rs:493` admits `Value::Bound` as a `Paint::Row`, bypassing the static role refusal at `vector/src/lower.rs:519-525`, and at runtime the kernel parses `"-exact-system-red"` via `Paint::parse` -> `ColorValue::parse_light_dark` into `ColorValue::Role(30)`.

### Actual vs. Expected
- **Actual:** `scene/src/vector.rs:10` maps every `ColorValue::Role(id)` (`AccentColor`, `ButtonText`, `LinkText`, `-exact-secondary-label`, `-exact-system-red`, `-exact-link`, `-exact-symbol`, etc.) to `Ok((0, 0, 0))`. `apple/vectors/Host.swift:76, 85` renders kind `0` as `UIColor.label`, so tinted, secondary, or red icons silently paint in primary label black/white with no refusal.
- **Expected:** Per `scene/src/vector.rs:11` (`"vector paint needs sRGB or light-dark colours; replace the platform or wide-gamut colour"`), `vector/src/lower.rs:519-525` (build-time refusal of platform colour roles on static SVG paint), `llp/1177.019-vector-drawing-on-uikit.research.md:29, 76`, and `rules/RULES.md` P13 (fail loudly rather than silently mispainting), kind `0` should represent only the default `CanvasText` / `-exact-label` role (`labelColor` on iOS; `kernel/tables/schema.json:3672, 6338-6346, 6448-6456`), and every other `ColorValue::Role(id)` should either be carried/resolved accurately or refused with the line 11 error.

### Verification & Siblings
Verified by reading and by running a standalone probe compiling `scene/src/images.rs` with `--cfg exact_vectors` alongside `exact_kernel`, `exact_vector`, and `contract` at `9166f412`:
- Both Trigger 1 (`column color="AccentColor"` + `<svg stroke="currentColor">`) and Trigger 2 (`fill=(danger ? "-exact-system-red" : "gray")`) compiled and passed `exact_vector::bake` with zero refusals.
- In `exact_kernel::Kernel`, `svg.text_color()` resolved to `ColorValue::Role(6)` (`AccentColor`) and `path.computed(StyleId::Fill)` resolved to `Paint::Color(ColorValue::Role(30))` (`-exact-system-red`).
- `exact_scene_images::walk` succeeded without refusal and emitted `VectorPaint` with `current=(0, 0x0, 0x0)` for the `AccentColor` `<svg>`, `stroke=(0, 0x0, 0x0)` for the `currentColor` `<path>`, and `fill=(0, 0x0, 0x0)` for the `-exact-system-red` `<path>`.

Sibling sites checked:
- `scene/src/paint.rs:8-16` (non-`exact_scene_colours`): refuses `ColorValue::Role(_)` loudly unless `exact_apple_canvas` converts it with `literal_apple_role` + `canvas_colour::scoped_tint`.
- `scene/src/role_paint.rs:16-28` (`exact_scene_colours`): preserves the exact `ColourRole` ID in `ColourRoles`.
- `scene/src/image.rs:30-43`: delegates to `native_paint::read_pair!`, preserving/refusing roles accurately.
- `scene/src/native_fields.rs:58-63`: refuses non-fixed/non-light-dark placeholder colours loudly.
- `scene/src/native_effects.rs:118-128`: checks `is_tint_role(id)` specifically and resolves other roles via `colour.fallback()`.

### Suggested Fix & Regression Test
In `scene/src/vector.rs:6-13`, restrict the `Ok((0, 0, 0))` arm to the roles that actually map to `UIColor.label` (`CanvasText` and `-exact-label`), and either:
- refuse other `ColorValue::Role(_)` values loudly via the existing line 11 error (matching `vector/src/lower.rs:519-525`), or
- resolve/carry the role ID (e.g., via `ColourRole` or `role_pair` / `scoped_tint` on `apple/vectors/Host.swift`) if dynamic platform roles are intended to be supported on UIKit vectors.

Add a regression test compiled under `--cfg exact_vectors` that walks an `<svg>` inheriting `CanvasText` (accepted as kind `0`), an `<svg>` inheriting `AccentColor` via `currentColor`, and an `<svg>` `<path>` with `StyleId::Fill` set to `-exact-system-red`, asserting that non-label roles are either refused or preserved with their distinct role/colour instead of collapsing to `(0, 0, 0)`.

### Siblings checked

Checked scene/src/paint.rs:8-16, scene/src/role_paint.rs:16-28, scene/src/image.rs:30-43, scene/src/native_fields.rs:58-63, and scene/src/native_effects.rs:118-128 — all handle or refuse ColorValue::Role accurately; only scene/src/vector.rs collapses all roles to kind 0 (.label).
