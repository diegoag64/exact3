# TypographyLabel bypasses ControlLabel whenever TYPOGRAPHY is enabled, double-drawing child text over SceneButton titles

**Status:** Closed
**Systems:** iOS UIButton/UITextField label rendering with Typography enabled
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Suppressed text drawing in TypographyLabel when mounted inside a UIButton or UITextField ancestor and invalidated display in didMoveToSuperview().
**Severity:** P2
**Related:** LLP 1184 (Back doors / Two sources of truth)

Verification: verified by reading.

At `9166f412`, `PlatformLabel` selects `TypographyLabel` ahead of `ControlLabel` whenever `typography` is enabled, but `TypographyLabel` lacks `ControlLabel`'s control-ancestor drawing suppression:

- `apple/tool/src/build.rs:766-772`: emits `typealias PlatformLabel = TypographyLabel` whenever `typography` is `true`, falling back to `ControlLabel` only when `!typography && (button || field)`.
- `apple/tool/src/build.rs:430, 591, 604`: `typography` is `true` for every resident simulator build (`resident.is_some()`), every Canvas build (`canvas`), every build with `native_hints` (alerts, hrefs, viewport, navigation chrome, visual effects, snap, field policy, hover, colour scopes, landmarks, document head, or 2+ tab roots), and every app using a typography style.
- `apple/swift/Control.swift:2-18`: `ControlLabel` exists specifically because child `Text` views remain mounted inside `UIButton`/`UITextField` for inspection while UIKit draws the control's label; it overrides `didMoveToSuperview()` (calling `setNeedsDisplay()`) and `drawText(in:)` (returning early if any `superview` ancestor is `UIButton` under `#if BUTTON` or `UITextField` under `#if FIELD`).
- `apple/swift/Typography.swift:18-41`: `TypographyLabel` subclasses `UILabel` directly (not `ControlLabel`) and unconditionally draws via `override func drawText(in rect: CGRect) { projection.drawText(in: bounds) }` (line 26), with no ancestor check and no `didMoveToSuperview()` override.
- `apple/swift/Applier.swift:1163, 1208, 1220-1222, 1234, 1273-1280` and `apple/swift/Button.swift:9-13`: `Kind.text` children inside a `SceneButton` (`Kind.button`) remain `SceneTier.view` nodes (`scene/src/tests.rs:49`), are instantiated as `PlatformLabel` (`TypographyLabel`) with `textColor = .label` and `attributedText` populated by `styleText` -> `applyTypography`, and are mounted as visible subviews of `SceneButton` (`target.addSubview(object)`), while `buttonFace` simultaneously calls `button.setTitle(...)` on the `SceneButton`.

### Reachable trigger
Build and render any resident iOS app (`exact open ios`), any Canvas iOS app, or any standalone/release iOS app with `typography` enabled (via `native_hints` or any typography style) containing a native `button` with a child `text` node (for example `button press=save / text "Save"`, as in `apps/notes/app.contract:57-58`).

### Actual vs. expected behavior
- **Actual:** `SceneButton` renders its native centered, tint-colored, state-reactive `titleLabel`, and its mounted `TypographyLabel` subview simultaneously draws the same text a second time in `.label` (or authored text color) at the child's layout frame on top of the button face, breaking visual appearance as well as highlight and disabled dimming states.
- **Expected:** As documented in `apple/swift/Control.swift:2` ("Control descendants remain inspectable; only UIKit draws the control's label."), a child `PlatformLabel` inside a `UIButton` or `UITextField` must suppress its own text drawing even when `TYPOGRAPHY` is enabled. Existing button pixel checks (`apple/tool/tests/simulator/buttons.rs` and `apple/tests/swift/Buttons.swift:21-24`) did not catch this because `apps/notes` compiles with `typography == false` (`apple/tool/src/selection_tests.rs:378`) and `Buttons.swift:22-23` temporarily hides all mounted child subviews of `UIButton` before rendering comparison pixels.

### Verification and sibling sweep
Verified by reading `apple/tool/src/build.rs`, `apple/swift/Control.swift`, `apple/swift/Typography.swift`, `apple/swift/TextStyle.swift`, `apple/swift/Applier.swift`, `apple/swift/Button.swift`, `apple/swift/Href.swift`, `apple/tests/swift/Buttons.swift`, and `scene/src/tests.rs` at `9166f412`. Confirmed no code in `apple/swift/` sets `isHidden` or `alpha = 0` on child labels of `SceneButton`. Siblings checked:
- `ControlLabel` (`apple/swift/Control.swift:3-18`): suppresses drawing inside both `UIButton` (`#if BUTTON`) and `UITextField` (`#if FIELD`), and calls `setNeedsDisplay()` in `didMoveToSuperview()`.
- `LinkTextControl` (`apple/swift/Href.swift:2-5`): wraps an internal `UILabel` on a `Kind.text` node carrying `href`; it is itself a `UIControl`, not a child `PlatformLabel` under `SceneButton`/`UITextField`.
- Plain `UILabel` fallback (`apple/tool/src/build.rs:771`): only used when `!typography && !button && !field`, where neither `SceneButton` nor `UITextField` is compiled.
- `measureTypography` (`apple/swift/Typography.swift:52`): instantiates an unparented `TypographyLabel` (`superview == nil`) only for `sizeThatFits`, so adding the ancestor guard to `drawText(in:)` does not affect measurement.

### Suggested fix and regression test
Add the same `didMoveToSuperview()` invalidation and `#if BUTTON` / `#if FIELD` ancestor walk to `TypographyLabel.drawText(in:)` (or share an internal helper across `ControlLabel` and `TypographyLabel`, keeping `Typography.swift` independent of `Control.swift` when `!(button || field || colour_scopes)`). Add a simulator test with `TYPOGRAPHY` enabled that mounts a `SceneButton` containing a child `PlatformLabel` and verifies without hiding subviews that rendering matches a stock `UIButton` (and that the child `TypographyLabel` paints zero pixels when mounted inside a `UIButton`).

### Siblings checked

Checked ControlLabel (Control.swift:3-18, guards both UIButton and UITextField), LinkTextControl (Href.swift:2-5, owns its own UILabel as a UIControl), the plain UILabel fallback (build.rs:771, only when !button && !field), and Buttons.swift:21-24 (hides button subviews during pixel comparison, masking the bug).
