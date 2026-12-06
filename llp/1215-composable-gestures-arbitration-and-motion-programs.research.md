# LLP 1215: Composable gestures, scroll arbitration, and main-thread motion programs

**Type:** Research
**Status:** Recorded, 2026-12-05
**Systems:** `motion/`, `host/web-js/`, `host/web/`, `contract/`, `apple/`, `android/`
**Related:** LLP 0000, LLP 1002, LLP 1003, LLP 1057, LLP 1057.000, LLP 1057.001, LLP 1057.002, LLP 1057.003, LLP 1115, LLP 1172 (P1, P2, P3, P9, P11, P12, P13, P14, P15, P16, P17, P18), LLP 1172.000, LLP 1172.005, LLP 1172.012, LLP 1172.012.000, LLP 1177.010, LLP 1206, LLP 1207, LLP 1214, LLP 1214.001; sub-RFCs LLP 1215.000, LLP 1215.001

## Summary

Exact 3 inherited exact2's gesture model: a small closed set of handwritten bindings (`swiperight`, `swipeleft`, `pan`/`panrelease`, `heightrelease`, `transformrelease`, `reorderdrop`, `scrolldragstart`/`scrolldragend`) governed by a static precedence rule (`LLP 1057.001`) and four global recognition thresholds (`motion/src/gesture.rs`). Auditing the current source tree alongside [LLP 1172.012](1172.012-motion-and-gestures-at-full-speed.rfc.md) confirms five structural limitations:

1. **Closed bespoke bindings with rigid limits:** No composable gesture primitives or combinators, global-only swipe/slop constants (`SWIPE_KNEE = 64`, `SWIPE_RESISTANCE = 0.2`, `SWIPE_EDGE = 20`, `SLOP = 4`), single-owner height drags (`host/web/src/motion.rs`), no first-class `longpress`, `rotate`, multi-tap, or general detent sheets, and pinch restricted solely to the photo binding.
2. **Static, un-overridable scroll arbitration (`LLP 1172.012 E14`):** Nested scrollers (horizontal pager of vertical lists, nested swipe rows, grouped list swipes, draggable canvases inside scrollers) clash with native scroll views because nodes cannot declare simultaneous recognition, wait-for-failure, directional lock, or scroll blocking.
3. **Engine round-trips and fragmented contact teardown (`LLP 1172.012 E5, E6`):** Apple makes synchronous owner calls during gesture moves and releases, while `host/web/motion-glue.js` maintains four separate pointer state machines (`attachTransformDrag`, `attachHeightDrag`, `attachSwipe`, and reorder) rather than one contact table — leaving interruption edges (`pointercancel`, `lostpointercapture`, detach/disable mid-drag, modal sheets) vulnerable to stuck holds or duplicate releases.
4. **Realistic test-driving gaps (`LLP 1172.012 E15`):** Held-clock drags report zero release velocity, and test harnesses lack a shared timed multi-pointer path representation capable of driving flicks, partial cancels, pinches, and mid-gesture interruptions deterministically.
5. **Missing tactile thresholds and settle parity (`LLP 1172.012 E13, E16`):** Threshold crossings (swipe commit knees, sheet detents, reorder lift) emit no structured haptic cues, and release physics is duplicated across hosts instead of computed once.

**Central finding:** Exact 3 is **not** structurally limited from delivering a unified, responsive gesture system; its architecture is unusually well suited for it. Because Contract views, styles, and motion targets are declarative IR decided at build time (`P18`), continuous UI-thread feedback does **not** require a second scripting runtime on main. A tiny, pure, bounded **Gesture Program** compiled into data and evaluated inside `exact-motion` (with `0 B` cost on apps that do not link motion under `P9`) satisfies `P2` (main never waits on the engine), `P11` (one semantics across hosts), and `P12` (session-scoped, zero process-wide mutable state).

---

## 1. Audit of current gesture limitations in `exact3`

| Weakness | Observed location | Concrete failure / author limitation |
|---|---|---|
| Closed recipe set and global constants | `motion/src/gesture.rs:6-20`, `contract/analyze/src/lib.rs:435-498` | Only hardcoded bindings exist (`swiperight`, `swipeleft`, `pan`, `heightrelease`, `transformrelease`, `reorderdrop`). Authors cannot parameterize knee/resistance/slop, author `longpress`, `rotate`, multi-tap, or multi-detent sheets, or compose recognizers (`Simultaneous`, `Exclusive`, `Sequence`, `RequireFailure`). |
| Single-owner height drag cap | `host/web/src/motion.rs:283,358-389`, `host/web-js/motion.js:140-159` | Only one `height_owner` may exist per host at a time; a second sheet or expandable drawer on the same screen cannot participate without stealing or failing. |
| Fragmented contact lifecycles | `host/web/motion-glue.js:793-1332` | Four independent `pointerdown`/`pointermove`/`pointerup`/`pointercancel`/`lostpointercapture` state machines duplicate capture, slop, and cancellation logic with no unified exact-once release guarantee (`E6`). |
| Un-overridable scroll arbitration | `apple/swift/ScrollTouch.swift`, `host/web/motion-glue.js:1308`, `LLP 1172.012 E14` | `apple/swift/ScrollTouch.swift` only customizes `UIScrollView.touchesShouldCancel(in:)` for tap targets without `UIGestureRecognizerDelegate` arbitration; web `touch-action` is toggled ad hoc on reorder handles (`touchAction = 'none'`) rather than computed by intersecting active axis locks. |
| Per-move engine coupling | `LLP 1172.012 §2` | Gesture moves and releases depend on owner round-trips instead of evaluating a pure transfer + detent + spring-handoff program on main (`E2`, `E5`). |
| Zero-velocity held-clock drags | `LLP 1172.012 §2`, `motion/src/velocity.rs` | `VelocityTracker` exists, but hosts and test scripts lack a unified timed multi-pointer path driver that feeds real timestamps through recognition into post-transfer velocity-projected spring settle (`E15`). |

---

## 2. Why Exact 3 can implement a unified gesture architecture

### 2.1 Six properties of the target gesture system

1. **Small, complete primitive set + bounded combinators:** `Tap`, `LongPress`, `Pan`, `Pinch`, `Rotate`, composed through `Simultaneous`, `Exclusive`, `Sequence`, and `RequireFailure` (rejecting cycles, contradictions, and excessive nesting depth fail-closed under `P13`).
2. **First-class scroll-view arbitration:** Deterministic default precedence (system edge gestures first, inner hit-test node before outer, mutual exclusion on shared contacts, independent multi-touch on disjoint nodes) plus explicit per-node scroll policies (`YieldToScroll`, `BlockScroll`, `SimultaneousWithScroll`, `DirectionalLock`) that project deterministically to a 6-bit CSS `touch-action` bitmask, UIKit `UIGestureRecognizerDelegate`, and Android `NestedScrolling` / `requestDisallowInterceptTouchEvent` (`P11`, `LLP 1115`).
3. **Pure, bounded main-thread Gesture Programs (`E2`, `E5`):** Continuous touch-to-visual mapping is represented as bounded data — single-property programs (`input_scale` + `Clamp` / invertible `RubberBand` + bounded `RangeMap` companions) and paired `TransformPair` programs (multiplicative log-space scale rubber-band + focal-point translate coupling) → velocity-projected detents (`x + v·τ`) → 3-state Schmitt-trigger `HapticCue` threshold crossings → direct `exact_motion::Engine` spring handoff with exact mid-flight catch inversion. Zero user callbacks run on main at 120 Hz (`P2`).
4. **One unified contact & recognizer state machine (`E6`, `P12`):** Every contact has a monotonic `(pointer_id, generation)` in one session-scoped arena with per-recognizer contact retirement (`bound_contacts` + `retired_contacts`). Every recognizer transitions strictly through `Possible → Began → Changed → Ended | Cancelled | Failed`, enforcing **exact-once termination** across `Cancel`, `LostCapture`, `Detach`, `Disable`, and modal/OS interruptions.
5. **Platform-native feel first (`LLP 1115`):** System leading/trailing edge back-swipe (LTR, RTL, and Android dual-edge `systemGestureInsets`) and native scroll physics win by default. Native hosts bind their platform recognizers to the same arbitration table and Gesture Program evaluator rather than reimplementing native momentum scrolling.
6. **Deterministic timed multi-pointer test driving (`E15`):** One timed multi-pointer frame stream drives both headless tests and host bridges, preserving non-zero post-transfer release velocity under held-clock tests and exercising mid-gesture cancel/interruption schedules.

### 2.2 Structural constraints, governance, and deliberate non-goals

| Constraint | Architectural decision |
|---|---|
| **No arbitrary user callbacks at 120 Hz on main (`P2`)** | Bounded Gesture Programs express drags, sheets with detents, swipe rows, photo pan/pinch/rotate, sliders, and reorder purely in data. Freehand drawing / custom canvases remain explicit opt-in raw pointer streams. |
| **Zero bytes on apps that do not use gestures (`P9`)** | Place the gesture core inside `exact-motion` (`motion/src/gesture/`), keeping it completely unreferenced by `Engine` and `EngineLinks` (both `SETTLE` and `ALL`, preserving `apple/ledger.toml`'s 24 KiB `exact_motion` ceiling across all Apple apps) and unreferenced by `host/web`'s `Still` vtable and web `Hello` (which never fetches `motion.wasm`). No speculative standalone crate (`rules/DEFERRED.md`). |
| **Narrowing `LLP 1172.012 §4`** | `LLP 1172.012 §4` is amended in place to reject only unbounded or callback-based gesture algebras while admitting the statically bounded, acyclic combinator set of `LLP 1215.000`. |
| **Scope and rollout pacing (`rules/DEFERRED.md`, `LLP 1207 D8/D9`)** | Phase 1 (`LLP 1215.000` & `LLP 1215.001`) lands under an explicit owner scope waiver in the landing commit message, targeting beta web consumers (`apps/shop`, `apps/notes`) through `motion/src/gesture/`, `host/web-js/motion` (`motion.wasm`), `host/web-js/motion.js`, and `host/web` (`exact-web`). Phase 1 deduplicates `motion::gesture::swipe_displacement` onto the shared scalar rubber-band helper; Phase 2 adds Contract authoring syntax (`contract/`), retires the legacy per-binding pointer machines in `host/web/motion-glue.js` (`W5`), and wires thin main-thread iOS (`apple/`) and Android (`android/`) adapters once Phase 1 is verified. |

---

## 3. Rollout plan

1. **[LLP 1215.000](1215.000-unified-contact-table-composable-recognizers-and-scroll-arbitration.rfc.md) (Phase 1A — Core Recognizer, Contact Table & Scroll Arbitration):**
   - Pure `#![forbid(unsafe_code)]` session-scoped `GestureArena` in `motion/src/gesture/`: unified contact table with per-recognizer contact retirement and exact-once release (`E6`), `Tap` / `LongPress` / `Pan` / `Pinch` / `Rotate` recognizers with continuous pointer-set re-anchoring and `±π` angle unwrapping, bounded combinators (`Simultaneous`, `Exclusive`, `Sequence { OnFirstBegan | OnFirstEnded }`, `RequireFailure` with `PendingRecognition` + unified `next_deadline()`), per-scroller scroll arbitration + 6-bit CSS `TouchAction` intersection (`E14`), LTR/RTL/dual-edge `EdgeYield`, and timed multi-pointer `GestureScript` driver (`E15`).
2. **[LLP 1215.001](1215.001-bounded-gesture-programs-detents-and-web-host-wiring.rfc.md) (Phase 1B — Bounded Gesture Programs, Detents & Web/WASM Host Wiring):**
   - Pure `GestureProgram` (`Single` and `TransformPair`) evaluator in `motion/src/gesture/program.rs` (canonical `input_scale` + `TransferBounds`, shared invertible `rubber_band` helper, monotonic `Clamp` overshoot handling, log-space scale rubber-band + focal-point coupling, post-transfer `engine.hold_velocity` detent projection, `Engine::end_hold_with_fallback` spring handoff, 3-state Schmitt-trigger `HapticCue` emission, `RangeMap` companions), recipe constructors (`swipe`, `sheet_detents`, `photo_transform`, multi-owner `height_drag`), and end-to-end wiring into `host/web-js/motion` (`codec.rs` + 8-byte-aligned `abi.rs`), `host/web-js/motion.js` (`attachProgram`), and `host/web` (`Springs` + `gesture_host.rs`).
3. **Phase 2 (Follow-up RFCs after Phase 1 verification):**
   - Contract syntax & compiler lowering (`contract/`) translating declarative gesture blocks and existing `swiperight`/`swipeleft`/`heightrelease`/`transformrelease` bindings onto `GestureProgram` IR and retiring duplicated legacy handlers (`P15`, `P17`, `W5`).
   - Thin Apple (`UIGestureRecognizerDelegate` + `UIImpactFeedbackGenerator`, retiring per-move `Bridge.swift` round-trips) and Android (`NestedScrolling` + `performHapticFeedback`) main-thread runners.
