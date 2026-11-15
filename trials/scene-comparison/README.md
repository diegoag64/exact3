# Scene comparison

The scene stands under LLP 1177.000 §5 on all five trial behaviours. The projection ties on duplicated decisions, ownership transitions and invalidation routes, so it does not meet the rule for reversal. Confidence in this bounded result: 70. The trial does not qualify phone performance or a general applier.

| Measure | Rust scene | Swift projection |
| --- | ---: | ---: |
| Duplicated decisions, source audit | 5 | 5 |
| Ownership transitions, including cancelled Back | 8 | 8 |
| Invalidation routes, source audit | 5 | 5 |
| Main callback/apply ms: row / key / completed edge Back | 52.765 / 0.505 / 3.052 | 52.750 / 0.496 / 2.990 |
| Retained model bytes: list / detail | 9,656 / 9,720 | 5,704 / 5,720 |
| Live trial symbols, linked bytes | 74,084 | 75,901 |

The table is from one machine: iPhone 17 simulator, iOS 27.0 (24A434), arm64, Xcode 27.2 (27B52), macOS 27.0.1. `results/qualification-one.json` and `results/qualification-two.json` retain two consecutive compiled XCUITest runs at distinct result paths. Each run drives fifteen interleaved pairs: fifteen row samples, forty-five text samples and fifteen completed edge Back samples per way. The second run supplies the table. These are simulator readings; the spread and both runs are retained without establishing a latency ranking.

`CACurrentMediaTime` brackets the input adapter and publication application. It includes generated reads, model installation, UIKit application and synchronous layout. It excludes engine work and queue waiting, native event delivery before the delegate, asynchronous animation, the interactive transition before `didShow`, the evidence recorder and render-server work. This is an adapter/apply subtotal, not total main-thread input work.

Retained bytes count shared semantic facts, retained records and their owned allocations using `malloc_size` and inline record layouts. The list reading is after Save and completed Back; detail is after opening the row. Swift's measured strings fit its inline representation, enforced by a precondition. Rust's scene counts string allocations and vector capacity. UIKit objects, the shared engine, fixture service and evidence recorder are excluded. Only the currently installed snapshot is retained; temporary projection changes are released after application. This is a model ledger, not process memory.

The SDK link map attributes live symbols to the trial's Rust objects and Swift app, store, generated record and applier objects. Inlined dependencies remain in their containing object. Test input-method and smoke objects are reported separately. The shared navigation recorder and test seed branches reside in the applier and are included in both trial totals. Whole-module optimization affects attribution. Complete test executable sizes are retained in `results/measure.json`; these readings do not qualify an app size ratchet.

## Run

The trial is its own Cargo workspace. It reads the engine crates and notes source by path. The root workspace is unchanged. Build output stays in this trial's `target/` and `build/`.

```sh
cargo test --no-fail-fast
cargo test --no-default-features --features projection --no-fail-fast
cargo clippy --all-targets -- -D warnings
cargo clippy --no-default-features --features projection --all-targets -- -D warnings
cargo fmt --check
python3 -m unittest discover -s tests -p 'test_*.py'
python3 run.py build
```

Create a new dedicated device. Do not select or change an existing device. Set `DEVICE` to the identifier returned by create, then run from this directory:

```sh
xcrun simctl create scenecmp-comparison com.apple.CoreSimulator.SimDeviceType.iPhone-17 com.apple.CoreSimulator.SimRuntime.iOS-27-0
xcrun simctl boot "$DEVICE"
mkdir -p build/final
python3 run.py test --device "$DEVICE" --result build/final/qualification-one.xcresult
python3 run.py test --device "$DEVICE" --result build/final/qualification-two.xcresult
python3 measure.py
xcrun simctl shutdown "$DEVICE"
xcrun simctl delete "$DEVICE"
```

Each test command requires both XCUITest cases to pass and exports the comparison and seeded refusals beside the measurements in `results/`. Result bundles and intermediate attachments stay under `build/`. `measure.py` refuses missing qualification, any recorded failure or fewer than fifteen pairs.

## Behaviour and platform observations

Both ways use `engine/api` over the interim engine and compile the existing notes source. A deterministic fixture carrier supplies forty notes and fulfills Save through the engine's mutation and refresh. Shared Rust semantic facts supply names, targets, text and geometry. Only retention differs. The scene publishes an immutable Rust-owned record set read through generated accessors. The projection publishes generated changed records and removals, installs them into a bounded Swift model and releases the publication. It retains no Rust scene between publications. Diff construction still uses temporary complete node vectors.

`ComparisonTests.testInterleavedComparison` drives real outside-process input in both ways:

| Behaviour | Acceptance in each run |
| --- | --- |
| Composition and committed text | Fifteen marked `にほん`, committed `日本` and ordinary `x` turns agree with the engine; zero disagreements |
| Focus | Native field acquires first responder; Save resigns it, each of fifteen times |
| Interactive Back | One cancelled edge swipe preserves detail, edited value, URL and revision; fifteen completed edge swipes return to `/` |
| Scrolling | Real up/down swipes observe native movement in the forty-row list |
| Accessibility | List and detail names, XCTest roles and snapshot order agree between ways; forty row cells and ordered Title/Save are asserted |

Composition uses a deterministic `UITextInput` test input method, not an installed system keyboard. UIKit can notify during `setMarkedText` before `unmarkText` in the same main turn; the adapter coalesces those notifications and posts the settled observation next main turn. Rapid input over multiple main turns with an engine backlog remains unqualified.

The accessibility comparison reads the actual XCUI snapshot from outside each app, including navigation chrome, tables, cells, text fields, buttons, static text and scroll bars. It excludes unnamed structural containers and the test evidence label. The initial list has 83 selected entries (forty cells plus their static text, navigation chrome and table); detail has six. Both ways match every identifier, role and name in that order, including Title before Save. The duplicate static text entries are snapshot descendants, not a claim about VoiceOver stop counts. `results/qualification-two.json` contains the complete selected snapshots.

The native edge drag starts at 0.5% of the screen width and 45% of its height. A slow drag to 42% width, held 0.6 seconds before release, cancels; a fast drag to 99.5% width with no end hold completes. These are observed inputs on the recorded OS, not universal UIKit thresholds. A 95%-width drag held for 0.1 seconds was cancelled by UIKit at 92.2% progress in one projection repetition; the completion assertion refused it (`results/gesture-refusal.json`). The same far-edge release is used by both ways; a cancelled release is never accepted as completed Back. Both ways pin this callback order:

| Cancelled | Completed |
| --- | --- |
| recognizer `.began` | recognizer `.began` |
| `willShow(list)` | `willShow(list)` |
| interaction-change callback: `isCancelled = true` | interaction-change callback: `isCancelled = false` |
| recognizer `.ended` | recognizer `.ended` |
| `didShow(detail)` | `didShow(list)` |
| no Back event or publication | post engine Back, then install its `/` publication |

UIKit's controller array already has depth one when the recognizer target sees `.began`, even on cancellation. It returns to depth two by `didShow(detail)`. Neither the recognizer's `.ended` nor that provisional controller depth decides Back. The adapter gives UIKit presentation authority at `.began` and returns it to the engine at `didShow`; the interaction-change callback records the decision but does not return authority while UIKit is still settling. The canonical URL remains engine-owned throughout, staying `/notes/1` until the completed Back publication. Cancellation emits no engine event and changes no revision. The generated scene accessor and the retained Swift projection obey exactly this protocol.

`ComparisonTests.testSeedRefusals` runs real app mutations in both ways through the same readers and acceptance predicates. `--seed-cancel-back` posts Back after a cancelled transition and is refused for changing the URL/revision and removing detail. `--seed-ax-order` reverses the native accessibility elements and is refused for Save preceding Title. These four refusals stay in each result. Normal launches leave both seeds disabled. The supplemental `--seed-intermediate` smoke seed also remains available; `results/seed.json` records its settled-turn disagreement refusal on this machine.

## Decision, ownership and invalidation audit

Five decisions are duplicated in either way, in the shared `nodes` builder and the applier: the list name `Notes`, the row button role, the text-field role, the Save button role, and full-width row hit geometry. Generated label copies and the projection's retained fields add no decisions. Navigation chrome supplied only by UIKit is not a duplicate. Accessibility reads add no policy.

There are eight authority transitions per way, counting each kind of handoff once rather than queue messages or repetitions:

1. Composition: shared authored text to platform marked presentation, then committed platform observation to shared text: two.
2. Focus: shared eligibility to the native responder operation, then its result to the shared focus observation: two.
3. Completed interactive Back: engine intent to UIKit presentation at `.began`, then completed presentation back to the engine at `didShow(list)`: two.
4. Cancelled interactive Back: engine intent to UIKit presentation at `.began`, then restored detail presentation back at `didShow(detail)`: two. These are the two previously unqualified transitions. No Back event accompanies them.

Live scroll offset stays in UIKit, and an accessibility read transfers no authority. Canonical navigation remains engine-owned even while presentation is temporarily UIKit's.

Five independent routes reach a view in either way:

1. Engine input/completion → shared facts → revision or changes → installation → UIKit apply.
2. Input method → native editor presentation → settled observation → route 1.
3. Native responder operation → focus/keyboard presentation → observation → route 1.
4. Native navigation → interactive presentation → rollback on cancel, or completed Back through route 1.
5. Native scroll physics/content offset → table presentation without an engine revision.

Cancellation is a second outcome within route 4, not a new independent invalidation input. The projection's model installation adds a stage to route 1, not a route. Outside-process accessibility is a read, not an invalidation. The first three measures therefore tie at 5 / 8 / 5. The record's reversal rule requires the projection to be lower on all three at no cost elsewhere; it does not qualify regardless of the performance ranking. Its smaller retained model does not change that rule.

## Records and fields to take forward

`tables/records.json` is the single declaration. `build.rs` generates Rust storage/accessors, C declarations, Swift values/readers and event/kind/role constants. Generated output is not edited. The final trial records are:

- `Node`: `id`, `parent`, `order`, `kind`, `role`, `target`, `focusable`, `x`, `y`, `width`, `height`, `name`, `value`.
- `State`: `revision`, `base`, `depth`, `focused`, `marked`, `url`.
- Publication: the state, upsert node records and removed node IDs; the scene publication supplies the complete node set.

The general schema should retain those node facts and revision ordering. Replace the trial's two-entry `depth` summary with explicit navigation entries. The final additions recommended by this screen are:

- Revision identity: `session`, `generation`, `revision`, `base`.
- Navigation entry: `id`, `parent`, `outlet`, `order`, `url`, `presentation`.
- Platform interaction observation: `session`, `generation`, `baseRevision`, `node`, `interaction`, `kind`, `phase`, `value`; navigation phases distinguish began, cancelled and completed, with completion reported after `didShow`.

This is the experiment's field list, not a general scene ABI. The engine API must define those identities and observation types before the general applier uses them. `focused` and `marked` are observations of native ownership, not replacement editor state. Marked ranges, selections, gesture recognizers, interactive progress and live scroll offsets stay in UIKit. An accessibility read needs the installed record's name, role and order, with no ownership callback.

The general applier should keep the scene as authority, install revisions atomically, coalesce input-method observations per platform turn and post Back only after completed presentation. It must not infer a committed stack from the temporary native controller array. Derive native name, role and hit mappings from the record table to remove the five duplicates. The trial remains an experiment and is not the implementation base.

## Bounds and remaining work

Implementation and tool source is 1,067 lines, under the trial's 2,500-line ceiling. Tests are excluded from that aggregate; every source file is below 1,500 lines. The app lifecycle is UIScene-based, which this SDK requires on the recorded OS.

The general applier needs typed identity, focus and composition observations and explicit navigation entries defined in `engine/api` first.

Remaining work beyond this screen:

1. Exercise an installed system input method and rapid input with an engine backlog.
2. Attribute complete main-thread input work and total retained screen allocations, and repeat on a phone.
3. Build the general schema and applier under their own checks and ceilings; do not reuse the trial as their base.

No LLP was shown wrong. The rule in LLP 1177.000 §5 is applied unchanged; the result does not establish a general performance win for either retention strategy.
