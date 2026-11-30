# Resident Canvas builds evaluate STATUS_ANNOUNCEMENTS and AUTHORED_INERT on the dummy host stub instead of the app plan

**Status:** Closed
**Systems:** Resident iOS Canvas build flag selection and accessibility/inert runtime gates
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Evaluated status_announcements and authored_inert on the real app plan in canvas::Configuration and CanvasProduct so resident Canvas builds emit STATUS_ANNOUNCEMENTS and AUTHORED_INERT accurately.
**Severity:** P2
**Related:** LLP 1184 (Two sources of truth / Back doors)

Verification: verified by reading.

At `9166f412`, resident Canvas builds compute `status_announcements` and `authored_inert` from the placeholder host stub instead of the app's compiled plan, so neither Swift flag is ever defined for a resident Canvas app:

- `apple/tool/src/build/prebuilt.rs:204-218`: `Recipe::swift_defines()` strips `"STATUS_ANNOUNCEMENTS"` and `"AUTHORED_INERT"` (alongside `"ACCESSIBILITY_HIDDEN"`) whenever `self.kind.draws()` is `true` (`ResidentKind::Canvas` and `ResidentKind::CanvasCalls`), expecting `build_at` to opt into them from the app's plan.
- `apple/tool/src/build/prebuilt.rs:855-879`: `stamp_with` passes the real app's `&plan` to `canvas::prepare`, then invokes `app_product_at(..., Some(("host", &host, kind)), &root().join("apple/development/app.contract"), ..., Some(&canvas))`. `apple/development/app.contract:1-3` is only `component DevelopmentHost / view / text "Development host"`.
- `apple/tool/src/build/canvas.rs:4-19, 42-80, 150-165`: `Configuration::for_plan` and `CanvasProduct` forward `accessibility_hidden`, `prompt_fields`, `field_change`, `field_submit`, `field_keys`, `hover`, `images`, `clock`, and `field_events` from the real app plan, but omit `status_announcements` and `authored_inert`.
- `apple/tool/src/build.rs:507-508`: `status_announcements = crate::selection::status_announcements(&plan)` and `authored_inert = prebuilt::authored_inert(&plan)` run on the compiled dummy `DevelopmentHost` stub, which always returns `false`.
- `apple/tool/src/build.rs:1058-1072`: the resident Canvas define loop checks `(status_announcements, "STATUS_ANNOUNCEMENTS")` and `(authored_inert, "AUTHORED_INERT")`, so neither `-D` flag is ever passed to `swiftc`, even though `apple/tool/src/build/prebuilt.rs:937` then stamps the real app's `hello.plan` into `Hello.app`.

### Reachable trigger
Open or build any iOS app with a registered Canvas 2D drawer whose contract uses `role="status"` or `inert=...` via `exact open ios` (`Resident::launch` / `build_resident_from` -> `prebuilt::stamp_with`). `resident::admit` (`apple/tool/src/build/resident.rs:146-200`) admits both features on Canvas apps.

### Actual vs. expected behavior
- **Actual:** Both `STATUS_ANNOUNCEMENTS` and `AUTHORED_INERT` are compiled out of every resident Canvas host binary. At runtime:
  1. Without `STATUS_ANNOUNCEMENTS`, `apple/swift/Accessibility.swift:101-103, 185-187, 235-331` and `apple/swift/Applier.swift:729-731, 756-758, 829-831, 1060-1062` are omitted, so unnamed `role="status"` nodes get no fallback label and live status updates never post `UIAccessibility.post(notification: .announcement, ...)`.
  2. Without `AUTHORED_INERT`, `apple/swift/Accessibility.swift:2-67` (`inertGateProjection`), `apple/swift/Applier.swift:732-743, 963-968`, and `apple/swift/Dialogs.swift:262-269` are omitted. Because the scene engine publishes authored `inert` toggles as a single delta node record on the ancestor (`scene/tests/authored_inert.rs:98-100`), only the ancestor enters `gates` (`Applier.swift:751`); mounted descendant controls stay enabled/interactive and exposed to accessibility after `inert` is set (or remain stuck disabled/hidden after `inert` is cleared), and inert `UIAlertAction`s stay enabled.
- **Expected:** `status_announcements` and `authored_inert` are evaluated on the real app plan, matching `accessibility_hidden`, `prompt_fields`, `field_keys`, and `hover` (`apple/tool/src/build.rs:551-555, 617-620, 1061-1068`; `apple/tool/src/build/prebuilt_tests.rs:4-50`). Swift already handles compile-time `AUTHORED_INERT` for `RESIDENT && CANVAS` without reading `Info.plist` (`Applier.swift:146-150, 732-735`; `Dialogs.swift:262-267`; `prebuilt.rs:934`).

### Verification and sibling sweep
Verified by reading the exact code paths at `9166f412` (`prebuilt.rs`, `canvas.rs`, `build.rs`, `resident.rs`, `captured_inputs.rs`, `Applier.swift`, `Accessibility.swift`, `Dialogs.swift`, and `apple/development/app.contract`). Siblings checked:
- All other per-app flags in the `build.rs:1061-1075` resident Canvas block (`accessibility_hidden`, `prompt_fields`, `field_keys`, `hover`, `field_change`, `field_submit`, `images`, `clock`, `field_events`) are properly read from `CanvasProduct`.
- Non-Canvas resident builds (`ResidentKind::Core`, `ResidentKind::Calls`) keep both defines in `Recipe::swift_defines()` and pass `ExactAuthoredInert` in `Info.plist` (`prebuilt.rs:934`).
- Standalone (non-resident) Canvas builds (`build.rs:452-466`) compile the real app's `app.contract`, so `build.rs:507-508` evaluates on the real plan.
- `dialog_commands` and `back_guards` are intentionally disabled for Canvas (`captured_inputs.rs:210-212, 258`) and tracked in `apple/awaited.toml` (`[canvas_dialog_commands]`).

### Suggested fix and regression test
Add `status_announcements: bool` and `authored_inert: bool` to `canvas::Configuration` and `canvas::CanvasProduct`, populate them in `Configuration::for_plan` using `crate::selection::status_announcements(plan)` and `prebuilt::authored_inert(plan)`, and in `build.rs:507-508` read them via `canvas_product.map_or_else(...)` (matching `accessibility_hidden` at `build.rs:617-620`). Add a unit test in `apple/tool/src/build/canvas_tests.rs` asserting `Configuration::for_plan` sets `status_announcements` and `authored_inert` on plans authoring `role="status"` and `inert=...` (and clears them on plans without them), plus a `prebuilt` test verifying the recorded Swift flags for a resident Canvas app include `-D STATUS_ANNOUNCEMENTS` and `-D AUTHORED_INERT`.

### Siblings checked

Checked all other resident Canvas flags in build.rs:1061-1075 (accessibility_hidden, prompt_fields, field_keys, hover, field_change, field_submit, images, clock, field_events — all forwarded on CanvasProduct), non-Canvas resident builds (keep both defines and stamp ExactAuthoredInert plist), standalone Canvas builds (compile real app.contract directly), and dialog_commands/back_guards (intentionally omitted for Canvas and tracked in apple/awaited.toml).
