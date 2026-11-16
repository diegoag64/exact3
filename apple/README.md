# Apple presenter

The optional notes fixture carrier loads GET replies from `fixtures.toml` without
any URL in Swift. Scripted checks supply replies individually to control their order.

The build reads `Interim::required_links` and generates the Swift registry and C
declarations from `link_table.rs`. Hello selects core; notes adds router. The host
uses the typed link record and does not repeat the engine's plan or bytecode scan.

The session boots delivered plan bytes with `Interim::from_plan`, a UIKit text
measurer and the window's viewport/body font. It drives `Engine`, through
`Loaded<Interim>` for in-process fixture delivery. Swift posts presses with the
snapshot's revision and node generation. The engine resolves them. Swift runs
the queued turn separately from the control action. This pass keeps the direct interim driver: that separate turn still runs on main.
The worker is available but is not adopted here, so P2 remains unestablished.

The held snapshot is `exact_scene::Snapshot`, owned by Swift through an opaque
handle. Its consumer validates a complete revision before any platform object
changes. Generated readers enumerate the changes. Node records set frames and
tiers; side rows update text/font/name, including a button whose content changed.
Removed views/layers leave the object map. Snapshot accessors supply parent,
name, role, reading order and inertness; Swift does not duplicate those rules.
An unfocusable box without paint makes no view. An authored accessible box synthesizes a
`UIAccessibilityElement` when a client asks. UIKit retains its navigation bar
accessibility. A scroll node makes a `UIScrollView`; its content extent is
recomputed through every node in its content space, stopping before a nested scroller's content. A field is a read-only
label in this pass. The platform owns live scroll offsets.

An acknowledgement runs in a one-shot before-waiting observer, after layout.
The next revision is taken only after that acknowledgement. Entries supply the
navigation controllers in visit order. Covered controllers remain alive and
have input/accessibility disabled. The bar's completed pop posts Back from
`didShow`, grouped by the same outlet rule as presentation; the interactive
recognizer is disabled in this pass. Entry content uses its outlet's visible safe
area. UIKit's pushed controllers extend beneath the bar by default; the applier
places content in their safe area and resizes the engine to that content rectangle.

## Build and checks

```sh
cargo run -p exact-apple-tool -- prebuild simulator
cargo run -p exact-apple-tool -- build simulator development
cargo run -p exact-apple-tool -- prebuild device
cargo run -p exact-apple-tool -- build device
cargo test -p exact-apple-session -p exact-apple-tool
cargo test -p exact-apple-tool --test simulator -- --ignored notes
cargo test -p exact-apple-tool --test simulator -- --ignored walking_skeleton
cargo test -p exact-apple-tool --test ratchets -- --ignored
```

The notes test builds its plan from `apps/notes/app.contract`, selects steps
from `slice.toml` and embeds their JSON and fixture bodies in a development
bundle. A press first hit-tests the visible text centre from the window and requires the
installed control to win, then delivers its action. After every step, frames in
window coordinates match the scene plus the platform content rectangle. A separate
window mounts an independently applied fixture snapshot afresh after both platform trees settle and compares actual UIKit sibling
order, frames, classes, text, enabled/accessibility properties, scroller extents
and live offsets, unmapped window views, synthesized accessibility elements, font name/size/weight, resolved text and background colours, opacity, hidden state, clipping and settled content pixels. Standard-range eight-bit UIKit rasters allow two channel levels
of edge noise; authored appearance properties still compare exactly.
The navigation bar and its descendants are excluded from hierarchy and content
pixels because UIKit owns their private structure. The window accessibility walk
includes the bar's public elements; every pushed entry needs accessible, hittable
Back, and drives press the control hit at that element's centre. For each outlet,
UIKit's public API supplies the ordered entry IDs, top entry, top item's title,
back-item presence and hidesBackButton on both mounts. Stack order and top also
match the scene; a back item exists exactly when the stack is deeper than one.

Development counters record views created, removed, re-parented, framed, input gates
revisited and content updates for each revision. Their upper bounds come from the
revision's changed records, their affected subtrees and sibling lists. A text-only
label change updates that label once and performs none of the other work. Movement
frames its subtree. Entry inertness changes revisit only changed input gates and refresh their projected names.
The counter and simulator accessibility initialization are checked absent from release.
Engine refusals and presenter failures are independent fields, checked on every step.
A corrupted-base revision uses ordinary application and recovery; success removes
the failure overlay.

Accessibility starts at the window and walks UIKit's public UIAccessibility
container enumeration, respecting hidden ancestors and accessibility elements.
This uses the public client projection in process, as distinct from directly
reading the session's getter; the hidden-ancestor mutation must fail it. Native
chrome awaits `navigation_chrome_is_read_by_an_assistive_client`: an outside
process must read a UI test's accessibility snapshot before navigation is done
(LLP 1115). The drive presses Back through the bar's public accessibility projection and point hit test. The same selected steps pass `exact-engine-slice` over the
interim and run hostless to produce every named text and URL for comparison.
The suite creates a device named `exact3-applier-<pid>` and deletes it on exit.
It never operates on an existing simulator.

Selected steps, numbered from one in the slice:

- 1–8: cold open, list reply, row press, bar Back/cancellation, late reply,
  another row press, detail reply, duplicate reply.
- 16: bar Back to the list after detail content was presented.
- 18: an unknown URL presents the declared not-found route.

A final quiet step follows the URL open and must have no apply error.

Steps 9–15 and 17 depend on native text entry and its saved title. Steps 19–24
also run after that mutation in the complete slice: selecting the detail open
alone changes its forced-request expectation, so it is not weakened here.
Steps 25–30 need development source/provenance editing and the complete prior
sequence. Steps 31–39 exercise text input, withheld presentation and its shown
generation; their native input portion waits for pass 2. The API's generation
and acknowledgement behavior also remains covered by host tests.

The notes acceptance keeps mutations for accepted wrong bases, omitted refusal,
omitted acknowledgement, Back before completion, missing input generation,
touch-taking labels, content under the bar, hidden accessibility ancestry,
a missing back item, a wrong title, reversed stack order and an extra controller
after a pop.
The successful `wrong-base` run uses the ordinary refusal/recovery path.

`cargo test -p exact-apple-tool --test simulator -- --ignored applier_fixtures`
runs the named boundary cases and actual renderer, input and Back mutations.
Both outlet pop mutations reach their completion assertions. Each submitted name
must produce exactly one result. Every awaited refusal identifies its case, step,
observation, diagnostic and clearing piece; another refusal never qualifies with it.

`cargo test -p exact-apple-tool --test simulator -- --ignored applier_schema_comparison`
runs every schema operation, a fixed pair/triple sample (seed `0x1177010`) and the
named cases. Each applicable sequence also runs after a native scroll to a nonzero
offset. The product has a 600-second limit. Exhaustive record destructuring rejects
an unoperated new field at compilation; the field audit prints operations and
measured revision counts. The blocking hostless product compares all single
operations and ordered pairs with the actual Apple C reader, including absent
rows, parents, children, names, fonts, order and entries. A wrong-base mutation
must fail that same comparison.

Each fixture applies its incoming revisions independently before the applier runs.
The scene reader supplies the accessible sequence and joined names, node facts,
side rows and point-hit answers. Non-navigation surfaces sample centres, interior
corners, overlap edges and both sides of clip boundaries. The native bar boundary
anchors entry geometry; Back is read and pressed through the public accessibility
surface. Entry point-coordinate queries still need an explicit scene surface
contract. Press receipts carry node, revision and generation; disabled, covered
and removed controls must produce none. Real engine fixtures withhold an
acknowledgement across one or two updates, then check Accepted and Dropped input
verdicts against the still-shown revision. Scroll ownership compares with the
pre-revision offset and its new legal range, never a fresh mount's initial zero.
Every simulator check creates and deletes its own device.

The Notes control and wrong-base recovery qualify with only the native field and button
observations in `awaited.toml`. Its native bar boundary uses the bar's bottom, including
its top inset, so repeated layout preserves the engine's content viewport.

The scene's `hit` reader currently clips to a scroller's outer frame rather than
its published `ClipRect`. The active
`scene_clip_rows_bound_descendant_hits` test requires the exact reader refusal in
`awaited.toml`; a correction must remove that entry before clip-input parity is qualified. Native field editing,
the button face and navigation accessibility read outside the process remain named,
deferred work. `paint-row-requires-uikit-view` holds the generated UIKit view tier for a
Paint row through a whole snapshot, a Paint-only removal and a Paint-only upsert.

The URL-confirmation cases reboot that device. Simulator boot completion can
precede the boot curtain's disappearance; saved boot-screen images established
that launch race. Those cases run after the app's screenshot checks. Static app
captures also wait up to 30 seconds for two identical consecutive external images, because the system's launch
animation can continue beyond the app's own display callbacks. The unchanged
pixel check still refuses an incorrect settled image.

The applier, snapshot reader, navigation, appearance and native control sources share a 916-line ceiling;
the counted Swift production sources share 1,225, including six transport host selection lines.
The separately selected transport is counted once under its own 250-line piece ceiling.
The Apple piece ceiling is recorded in `pieces.toml` for
the engine adapter, snapshot calls and navigation. Hello records its M0 executable ceiling as `owed` while the engine uses its interim.
The measured interim ceiling carries the copied plan boot, adapter and general presenter;
the M0 ceiling returns when the shell replaces the interim. Every ratchet run prints the debt.
Release builds retain unwind information and omit unused Swift reflection metadata
and the function-start debug index. Development builds retain those indices.
A route-free plan omits the navigation source, entry-work scopes and common hooks at build time.
The build derives this selection from the same engine admission as the link selection.
Authored appearance is selected from the plan bindings and kernel style table.
Heading projection is selected for a role binding or the router's not-found page.
`applier-measurements.toml` records the common instrument: selection counts 58 and 156
choose A. Its applier is retained in `swift/`; there is one production implementation.
Hello omits its source; native paths and layers project backgrounds, borders,
radii, clips and paint ranks without allocating full-size paint bitmaps.
Hello's device release executable is 4,151,920 bytes and its bundle is 4,153,674 bytes;
both totals and every named code group pass their unchanged ceilings.
The build selects scroll maintenance from the scene kind table, so hello omits it.
Named code groups and both totals are ceilings with no growth tolerance. Resources
and the headers/alignment/link-edit residual retain exact attribution under the
totals; the residual has no independent growth ceiling.

## Boundary calls

`Session.h` declares ownership and operations, not a second record vocabulary.
The arguments for press and acknowledgement are the generated `Target` and
`Acknowledgement`. Other additions are calls because a record cannot perform
an operation, lend a computed result or transfer an object's lifetime:

| Calls | Why a record alone is insufficient |
|---|---|
| `exact_session_press`, `back`, `run`, `acknowledge`, `refuse` | Queue an event, run a posted turn, acknowledge a presentation or request a whole revision. |
| `exact_snapshot_create`, `free`, `apply` | Own the scene consumer and invoke its atomic validation. |
| `exact_snapshot_header`, `node`, `font`, `row`, `entries` | Borrow generated records from that consumer. |
| `exact_snapshot_parent`, `text`, `name`, `role`, `inert`, `order`, `all`, `children` | Invoke the scene's existing accessors; a carried copy would duplicate a derived fact. |
| `exact_snapshot_observe` | Development-only read: write scene facts and sampled hits into caller-owned bytes; it adds no retained state. |
| `exact_snapshot_error` | Borrow a refusal with its fix. |
| `exact_links_create`, generated `exact_links_*` | Own the engine's link selection and transfer it to session construction. |
| `exact_session_development_sites` | Install the compiler-generated development table for the delivered plan. |
| `exact_session_fixtures` | Install the separately reached in-process carrier from its bundled table. |
| `exact_session_drive`, `url` | Development driver: deliver fixture bytes through loader exchange tokens and read the engine's URL/test IDs/turn record. |
| `exact_revision_wrong_base`, `exact_snapshot_seed_base` | Development mutation: corrupt the base and demonstrate acceptance refuses a consumer that overlooks it. |

The parent result is `Int64`; its no-parent sentinel is `-1`, outside every wire
node ID. Zero and `UInt32.max` remain node IDs. Reading order for
text queries includes covered entries, while the accessibility order excludes them.
`exact_session_error` consumes a reported refusal and lends its bytes until the
next output, so a later quiet take cannot report it as a failed apply.

## Interface gaps and later passes

- Development bundles carry `SourceMap::development_table` beside the delivered
  plan. Launch installs it through `Interim::development_sites`; the native check
  requires the exact public source path and byte range, without opening source files.
  Release bundles omit the table and its installation symbol.
- `Engine::refuse` now resumes a refused change with a whole snapshot; route-free
  opening and reopening `/` use the engine directly.
- Core-only hello still links runner collection/reorder and canvas paths. Their
  link isolation is outside the Apple adapter's ownership.
- Plans with declared HTTP sources select `transport/Carrier.swift` and its Rust
  boundary from their own archives. The core session names neither. URLSession receives engine-released
  work, cancels retired tasks and posts replies to the existing loader door on
  the engine queue. Its delegate admits at most 1,048,576 body bytes before each
  append, the session loader's bound. `body-ceiling` names an excess. Redirects
  are refused as `redirect-admission` until the engine can admit each hop
  (LLP 1172.000 E18). The transport keeps no application state.
  `cargo test -p exact-apple-tool --test carrier -- --ignored` compares it with
  scripted engine deliveries, records server requests and aborts, refuses six
  mutations and checks the unused transport costs hello zero device bytes.
  The byte check holds totals and every ledger group equal with both transport
  archives absent and present but unused for hello,
  and notes with the transport absent and selected, in the same working tree.
  `cargo test -p exact-apple-tool --test simulator notes_transport -- --ignored`
  drives eleven notes checkpoints and wrong-base recovery through loopback on
  its own simulator. Retired and duplicate arrivals are ignored by the carrier,
  so those checkpoints record `Ignored` without invoking the engine.
  Persistent cache, background transfer, upload progress, authentication
  challenges and clock/wake integration remain separate work.
- Pass 2 needs a native field adapter for value/selection, composition began,
  changed/completed/cancelled observations coalesced per platform turn, through
  the API's posted `Event::Observed` record and value arena.
  The Back gesture needs begin/cancel/complete observations, a disabled-input
  interval and the same completed `didShow` authority used by the bar.
  The interface supplies navigation completion/cancellation observations; the
  host must preserve each outlet's identity when reporting them.
- Sheets and scrolling beyond a native container need their platform adapters;
  unsupported presentations are refused before platform objects change.

`applier_rulings` includes generated overlap, wrapper depth, removal order and first-revision
paint dimensions. Four outlet shapes check both point presses and composite pixels. Three
curved-border shapes carry Chrome probes from `tests/paint-web.html`. Eight noninput-box
shapes preserve child traversal. Eight fill shapes compare first-revision and delayed paint
at moved frames, with plain and rounded backgrounds; no first-revision defect reproduces.
`applier_fix_seeds` restores each of the four fixed defects and sets first-revision paint
frames to zero. Every mutation must fail its corresponding comparison.
Clip input remains represented by the two exact observations in `awaited.toml`.
