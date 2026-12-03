# LLP 1207: Refocusing Exact 3 around shipped apps: substrate freeze, one path per layer, and product-gated architecture

**Type:** RFC
**Status:** Accepted in direction, 2026-12-01 (D1–D9 and §5 Q1–Q4)
**Systems:** All Exact 3 systems (`Cargo.toml`, `rules/`, `apple/`, `web/`, `engine/`, `scene/`, `layout/`, `text/`, `js/`, `store/`, `sync/`, `contract/`, `modules/`, `session/`, `semantics/`, `loop/`, `game/`, `gpu/`, `pieces.toml`)
**Related:** LLP 0000 (exact3 map), LLP 1115 (write the web, ship the platform), LLP 1160 (shop benchmark), LLP 1171 (quiet scrolling), LLP 1172 (Exact at full speed, with LLP 1172.002, LLP 1172.006, LLP 1172.008, LLP 1172.010, LLP 1172.011, LLP 1172.013, LLP 1172.014, LLP 1172.015, LLP 1172.020, LLP 1172.021, LLP 1172.024, LLP 1172.025, LLP 1172.026), LLP 1177 (exact3 plan, with LLP 1177.000, LLP 1177.001, LLP 1177.002, LLP 1177.004, LLP 1177.008, LLP 1177.010, LLP 1177.011, LLP 1177.017, LLP 1177.020), LLP 1183 (game engine), LLP 1185 (direction review, with LLP 1185.004), LLP 1186 (LayoutNG and unified text), LLP 1187 (native GPU backends), LLP 1188 (deterministic rigid-body physics), LLP 1189 (JS engine and AOT TS), LLP 1190 (incremental core), LLP 1191 (compiled-once components and web unification), LLP 1192 (stateful data actors and JS ecosystem), LLP 1193 (delivery and toolchain trust), LLP 1194 (fail-closed verification), LLP 1196 (verifiable programs by construction), LLP 1197 (Windows host), LLP 1198 (native JS carrier), LLP 1198.001 (TypeScript logic cost), LLP 1200 (one store on the device), LLP 1201 (verification spine), LLP 1203 (synced data), LLP 1206 (What Exact 3 values)

## Summary

Exact 3's core architectural seams — one retained Rust scene with thin native appliers, static-first browser-native web lowering, prebuilt single-catalogue generated-reachability linking, one capability door with hostless exploration and honest receipts, and a logical single-transaction data model — are the right foundation for LLP 1206. Where measured, those seams already deliver large wins: stripped iOS device `hello` holds a 3,873,064-byte ceiling (`apple/ratchets.toml`, down from 12.39 MB in exact2, with Swift reduced from 6.62 MB to 52 KB), and unchanged `apps/notes` ships a 7.25 KB Brotli list route in 2 requests on the web (LLP 1177.017).

What threatens LLP 1206 is scope, sequencing, and parallel substrate reinvention ahead of shipped applications. Even after LLP 1185 D2 paused speculative tracks, the repository holds **257 root crates**, **68 excluded `game/` crates**, **13 excluded `gpu/` crates** (362 `Cargo.toml` files, 14,923 tracked files), **4,205 lines in `pieces.toml`** (323 pieces, 1,125 `grow` entries, unenforced until M2), and **698 unit files in `loop/tables/units/`** — while `README.md` still records M2 ("Not started"), **0 Kotlin files** exist, `contract build` rejects adjacent `app.ts` (`contract-typescript-unsupported`), no app declares a collection, and **139 of 286 `holds` properties (48.6%) plus all 7 `fails` properties** sit in unlinked substrates (`LLP 1186`–`LLP 1190`). Meanwhile `1177/gate-30s` remains `unmeasured` and the hourly lane projects 6,291 s cold against its 3,600 s bound (LLP 1177 §5).

This RFC establishes nine binding decisions (**D1–D9**) to protect Exact 3's foundation and align engineering effort directly with LLP 1206:

1. **Force the M2 physical-device verdict around two complete real apps** and freeze new unlinked substrate crates until M2 reports (**D1**).
2. **Converge on one shipping UI engine and layout path** — delete dead `engine/shell`, give `engine/core` (LLP 1190) one strict 3-week qualification window, and freeze standalone `layout/` + `text/` (LLP 1186) until qualified behind one product interface (**D2**).
3. **Ship Thin Hermes with the LLP 1198.001 seam and unblock `app.ts` + real npm packages; quarantine the custom Rust JS VM (`LLP 1189`) as an isolated parallel R&D moonshot** (**D3**).
4. **Ship Exact's own store on every platform** behind `store/api`, with SQLite kept in the tree as the yardstick it is measured against; retire the earlier collection slice, leaving one collection crate (**D4**).
5. **Scope public beta to Web + iOS + Android, 15–20 real packages, and an installable prebuilt CLI;** and pull Android ahead of desktop hosts (**D5**).
6. **Close authoring friction now** (LLP 1191 compiled-once components, derived routes, zero `eval`, no premature verification syntax in ordinary apps) and run the bounded-TSX vs. Contract agent comparison before M3 (**D6**).
7. **Re-aim verification at escaped real-world defects** on shipped host and browser paths before adding new formal proof layers (**D7**).
8. **Restore a binding `rules/DEFERRED.md` and cut governance apparatus** back inside the 30 s gate and 3,600 s hourly bounds (**D8**).
9. **Keep the game engine, its GPU layer and its physics on the critical path** — `game/` (LLP 1183), `gpu/` (LLP 1187) and physics (LLP 1188) are product work held to LLP 1206, excepted from D1's freeze, with games on physical devices as their forcing function (**D9**).

---

## 1. Diagnosis: why the current trajectory misses LLP 1206

1. **Optional runtime cost is not optional project cost.** `P9` keeps an unlinked JS VM, layout solver, or custom storage format at zero bytes in `hello`, but those subsystems still consume review bandwidth, compile graphs, context windows, property ledgers, and verification maintenance while basic product paths stay closed (`contract build` rejecting `app.ts`, zero collection apps, zero Android code). The game engine and its GPU layer are not in this class: games are a product in their own right, and their cost is carried on purpose (D9).
2. **Stop rules are written but not enforced.**
   - LLP 1189 §9 specifies that if the redesign pass fails G1/G2, *"the engine stops."* Its recorded G1/G2 readings fail across `1189/linux-throughput` — J1 (0.467×), J4 (0.125×), J5 (0.079×), and J6 (0.048× Hermes) — and `1189/linux-sdk-memory` — 25.1–29.3 MiB vs. Hermes's 7.7–8.6 MiB — with Test262 at 77.45% against a 98% bar, yet redesign continues.
   - LLP 1186's `1186/bounded-runs` fails at 368.7M–3.24B instructions against its 1M cap while `1186/parity-not-lower` remains unmeasured, even though layout accounts for only 2.5% of scroll CPU (LLP 1172 §5).
   - LLP 1190's `1190/cost-laws` fails (11–16× residual growth on selective operations), Notes cold open + reply takes 1.99× the current engine's instructions, and `engine/core` still refuses `virtualized`, `reachMargin`, and navigation tab panels — the constructs required by the shop benchmark.
   - The native byte store (LLP 1172.026.004.002) records 112.7 ms vs. SQLite's 28.0 ms on 1,000-row replacement and 116,080 B vs. system SQLite's 85,728 B on iOS, while zero apps declare a collection.
3. **The measured gaps sit on the shipping path, not in missing fresh substrates.** The scroll CPU gap is row construction without UIKit reuse and per-frame owner wakes (LLP 1171, LLP 1172.002); the TypeScript feed gap is the serialization seam and engine start (LLP 1198.001); real shipping defects are inactive-route paint-through, Back focus to `BODY`, `hitTest` bypasses, multi-browser divergence, and omitted Android checks (LLP 1185 D4); and authoring friction is hand-written `stack(nav)` routes (80–89% of failing agent builds), Exact-only attribute words (8 of top 11 refusals), and inlined components (LLP 1191).
4. **Governance has outgrown enforcement.** `exact2`'s `rules/RULES.md` enforced a binding `DEFERRED.md` and *"a spec needs an implementer and a date, or it isn't written."* `exact3` omitted both while accumulating 524 LLPs (379 stubs), 323 piece rows with 1,125 unenforced `grow` entries, 698 unit tables, and 64 KB of 4-byte outlining annotations in `apple/ledger.toml`.

---

## 2. Decisions

### D1. Make two complete applications on physical hardware the forcing function (Force M2 now)

- **Scope:** Drive two end-to-end real applications through the shipping path on physical devices:
  1. **The shop benchmark app** (brought in-tree for launch, virtualized grid scroll, push/pop CPU, memory, and size; LLP 1160).
  2. **An authenticated, offline-capable Notes / feed application** using TypeScript logic (`app.ts`), a declared Contract collection with local durability, and real device packages (storage, auth/network, media/camera).
- **Hard freeze:** Until M2's physical-device decision record is committed (iPhone 12/SE + mid-range Android + Safari, Firefox, and Chrome), open **zero** new unlinked crates under `engine/`, `layout/`, `text/`, `js/vm`, or custom store formats. `game/` and `gpu/` are excepted (D9).
- **Close the measured scroll gap on the shipping path:** Enable UIKit row rebinding, suppress empty in-window scroll reports, and remove synchronous per-frame scroll-handler wakes on `engine/interim` + `apple/` (LLP 1171, LLP 1172.002).
- **Falsification gate:** M2 decision record committed with same-day physical-device L1 (meaningful first frame), L2, C1, C2, M1–M3, and hitch readings against exact2's head, plus zero engine wake on a quiet fling frame. If exact3 trails exact2 on what its core owns, D4 (one retained scene) and the core cutover are reopened before M3 begins (LLP 1177 §5).

### D2. Converge on one shipping UI engine and one layout path

- **Delete dead code immediately:** Remove `engine/shell` (already reversed by LLP 1177.011).
- **Keep `engine/interim` as the shipping M2 engine** over copied `exact_kernel`, `exact_runner`, and patched `taffy`, applying targeted fixes for the two named E18 causes (Taffy child-visit pass and whole-reply decode) where M2 needs them.
- **Time-box `engine/core` (LLP 1190):** Give `engine/core` one strict **3-week qualification window** (§5 Q1) to satisfy `1190/turn-equivalence`, `1190/cost-laws`, virtualized lists + tab panels, and device `hello` bytes without regressing cold-content latency. If it clears, cut `apple/` and `web/` over and delete `engine/interim` + copied `runner/`; if it misses, move `engine/core*` to `trials/` and fix `engine/interim`'s two E18 causes in place.
- **Freeze standalone `layout/` + `text/` (LLP 1186):** No further breadth until `1186/bounded-runs` passes its 1M-instruction bound and `1186/parity-not-lower` holds across the 4,223 Chrome corpus behind one product-linked solver interface. The first gate has an envelope: the bound is required at every size a product can reach, which LLP 1186 states (65,536 of anything that counts boxes or what one box holds, 1,024 levels, a paragraph of 1,048,576 characters, and its smaller caps), and not at any size whatever. The gate is met when the growth matrix of LLP 1186 §3.3 shows no site crossing the bound inside that envelope.
- **Falsification gate:** Exactly one shipping `Engine` implementation in-tree; `apple/` drops `exact-kernel` only after parity holds at ≥ 4,206/4,223 and device cold-content + scroll readings do not regress.

### D3. Ship Thin Hermes + the LLP 1198.001 seam unconditionally; quarantine the custom Rust JS VM as a parallel R&D moonshot

- **Quarantine `js/vm` / `js/builtins/*` as a parallel R&D track (`LLP 1189`):** Given the failed G1/G2 readings above, `js/vm` leaves Exact 3's product path, root `Cargo.toml` workspace, root `scripts/gate`, and root hourly CI — holding **zero** dependencies from `apple/`, `web/`, `contract/`, `LLP 1200`, or `LLP 1201`. It continues in parallel as a strictly isolated R&D moonshot motivated by **native shared Rust shapes** (direct Rust `Value`/shape integration without a C++/JSI bridge, plus optional guarded typed specialization) and **deterministic, snapshotable/forkable heaps** (fast launch snapshots and exhaustive explorer verification inside TypeScript modules) — not chasing ~500 KB of binary-size difference. It swaps in behind `js/api` only when it clears every §7/§9 bar (Test262 ≥ 98%, pinned real SDK matrix green, throughput ≥ Hermes floors, peak RAM ≤ Hermes) on a phone SDK matrix.
- **Since stopped:** work on the custom engine has stopped. LLP 1189.000 to LLP 1189.004 record its goals, its standing against Hermes, its design and what finishing would take. The quarantine above says where its code sits, not that work continues.
- **Ship TypeScript end-to-end on Thin Hermes (`LLP 1198`):**
  - Unblock `contract build` with adjacent `app.ts` and link `exact-js-hermes` into `apple/` and `web/`.
  - Implement LLP 1198.001 D1–D3 (declared sources bypassing the JS heap, positional record conversion, handles/projections/windows, whole-collection ops in Rust) and LLP 1192 stateful actors.
  - Re-examine LLP 1198 D3's unconditional fresh-VM-per-stateless-call where back-to-back calls on real bundles exhaust LLP 1198.001 D4's single spare runtime and cost 2.00–4.29 ms/call (LLP 1198.001 §1), permitting frozen-global reuse or explicit actor routing where isolation holds.
  - Retire static `js/admit` syntax allowlisting in favor of post-tree-shake checks and capability-confined runtime isolation so ordinary npm SDKs import unmodified (LLP 1192 D3).
  - For explorer determinism without VM heap snapshots, record module I/O at the capability door and replay from recorded inputs (LLP 1200 D3).
- **Falsification gate:** LLP 1198.001 D5's three paired TypeScript/Rust apps pass on both phones (including a real schema/realtime SDK app), with unread bulk payloads incurring zero JS-heap growth and warm TS calls within budgeted seam overhead.

### D4. Ship Exact's own store on every platform; SQLite is the yardstick

- **Production store:** `store/api` is served on web, iOS, Android and desktop by the store Exact wrote. One engine serves every platform over two file formats: the browser's, on the origin private file system, and native format 2 (LLP 1172.026.004.002), which adds what power cuts, a second process and backup need. It is smaller than a bundled SQLite. The owner, 2026-12-01: "Our own store on every platform. Having it be consistent everywhere seems good. And smaller seems good. I think we can close the gap on performance as well."
- **SQLite's role:** `store/sqlite` stays in the tree as the reference the store is measured against and as an arm of the power-cut rig. No app links it.
- **Performance is open work:** the store wins some cells against SQLite and trails in others. The readings of 2026-11-26 (a Mac) and 2026-11-29 (a phone) have it ahead on gets, relaxed commits, small writes and a collection's common edit, and behind on a 1,000-row replacement (§1), a large fill, launch after an unclosed stop, warm gets of values kept apart and some p99 write tails. Native format 2 is not frozen. LLP 1192 S5's physical-device matrix (64k-row chat + 10k-row / 40-index board, covering commit p95, 1,000-row replace, kill-reopen latency, aged RSS, binary/web bytes, and `store/faults` power-cut survival) is read for both stores, and each row where Exact's store trails is a named target.
- **Consolidate and freeze:** The earlier `store/collection-slice` crate is retired, leaving `store/collection` as the single collection crate (effective-row overlay and durable outbox moved above the collection into `sync/` per LLP 1203 D1, rekey is not needed while keys are drawn on the client per LLP 1203.000, secondary orders and counted prefixes are not owed by `store/collection` per LLP 1203 D1, and the resident bound is deferred in `rules/DEFERRED.md`). Freeze `sync/` server expansion until an in-tree app uses collections end-to-end on a phone.
- **Falsification gate:** Notes runs on a declared Contract collection, durable on a phone on Exact's store, with one strict atomic commit surviving `store/faults` power cuts, and the hardware matrix against SQLite committed beside it.

### D5. Scope public beta to Web + iOS + Android, 15–20 real packages, and an installable prebuilt CLI

- **Platform sequence:** Scope public beta strictly to **Web, iOS, and Android**, moving Android ahead of macOS, Windows (LLP 1197), Linux, watchOS, and tvOS. Admit mid-range Android to LLP 1206 Value 1a's head-to-head benchmark bar, and land a thin Android slice (generated Kotlin records + outside-process TalkBack + scroll) **before** `scene/tables/scene.json` freezes.
- **Android presentation posture (hybrid split; §5 Q2):** Use **HWUI `RenderNode`s** fed directly from `scene/` for layout, boxes, cards, text, lists, and painted visuals so older and slower Android phones pay minimal startup, draw, and scroll overhead (without unnecessary View hierarchies or AppCompat/Material bloat in `hello`). Keep OS interaction primitives **unconditionally native** — text inputs (`EditText`/IME) and their real accessibility elements, outside-process TalkBack verification, system dialogs/sheets/pickers/windows, `WebView`, haptics, predictive back (`OnBackInvokedCallback`), OS dynamic-color tokens, and Android scroll/overscroll physics (`OverScroller`/`EdgeEffect`). Populate `LLP 1177 D6`'s per-control table empirically for remaining controls (bars, switches, checkboxes, sliders, buttons, ripples) on both current and older/slower Android hardware, drawing directly with HWUI whenever it passes LLP 1115's notice test and outperforms Android Views.
- **Games follow the same platform order (D9):** Metal on iOS, Vulkan on Android, and the web command ring come before Direct3D 12 and the desktop hosts.
- **Packages & distribution:** Replace 62 stubbed `modules/packages/*` directories with **15–20 fully qualified, device-tested packages** across Web, iOS, and Android, shipped alongside a versioned, signed prebuilt CLI toolchain requiring zero `rustc` and zero monorepo checkout (LLP 1172.010 E1, LLP 1193).
- **Falsification gate:** A clean machine without `rustc` installs the versioned `exact` toolchain, builds and verifies both D1 apps across Web, iOS, and Android, and delivers a signed update and rollback on physical devices.

### D6. Close authoring friction now and run the bounded-TSX vs. Contract comparison before M3

- **Land high-leverage ergonomics first:**
  - Implement LLP 1191 compiled-once `ComponentDef` and derived `routes` lowering (eliminating manual `for e in stack(nav)` / `navigationKey` boilerplate).
  - Cut Exact-only attribute words where CSS/HTML/ARIA standards exist (LLP 1172.013, LLP 1206 §3).
  - Remove `eval(...)` from `web/src/region-*.js` and `web/src/literal-door.js`, and bring `web/src/` back inside its complexity ceiling.
  - Keep verification-only syntax (`Id<T, carrier>`, `parseId`, `formatId`; LLP 1196) opt-in rather than required in ordinary app source such as `apps/notes/app.contract` until real apps demonstrate symmetry wins.
- **Run the authoring-surface bake-off now:** Execute LLP 1172.013 step 13 (bounded TSX-like surface vs. Contract lowering to the same validated plan semantics) on fixed-model, independently graded whole-feature tasks (forms, async failure, navigation, reuse, debugging, native integration) **before** M3 locks in docs, Exact Studio, and app templates — then commit to one primary surface.
- **Falsification gate:** Rerun LLP 1177.004's agent benchmark across fresh sessions: routes cease to dominate build failures, multi-variant component apps stay compact on web with zero `eval`, and agent token cost + escaped defects drop significantly below exact2's baseline.

### D7. Re-aim verification at escaped real-world defects and shipped code paths

- **Pause low-leverage proof expansion:** Hold Lean V3 async proofs (LLP 1172.024 step 6), LLP 1201's multi-executor meta-spine over unshipped VMs/engines, and new substrate-only properties until shipping-path checks close.
- **Fund verification by real defect catch rate:** Build a seeded-defect corpus directly from LLP 1185 §1/D4 and exact2's bug history — inactive-route paint-through, spurious history entries, Back focus to `BODY`, `hitTest` paint-through, real IME/RTL composition, multi-browser (Safari/Firefox/Chrome) divergence, outside-process VoiceOver/TalkBack/UIA, and skipped Android probes. Keep every shipping verifier fail-closed under LLP 1194 mutation checks, and keep the hostless door explorer + `store/faults` crash cuts squarely on the shipping runner and store.
- **Falsification gate:** Every seeded real-world defect class fails closed in CI or hourly device runs before landing; zero shipping checks silently skip platforms or pass with unresolved in-scope obligations.

### D8. Restore a binding "no" and shrink governance apparatus inside the 30 s / 3,600 s law

- **Restore scope discipline in `rules/`:**
  - Add a binding **`rules/DEFERRED.md`** naming what beta does *not* do, requiring an explicit trade or waiver to add scope.
  - Restore the rule: **a spec requires an implementer, a shipping app consumer, and a date, or it is not written.**
  - Add a substrate-gating rule: **no second slice of any fresh substrate may open until slice 1 is linked by a shipping product and measured on hardware.**
- **Cut apparatus weight:**
  - Enforce LLP 1185 D1 immediately: replace 4-byte LLVM outlining annotations in `apple/ledger.toml` with symbol-reachability gates and coarse page/KB ceilings.
  - Collapse `pieces.toml`'s 4,205 lines and 1,125 unenforced `grow` comments to concise subsystem ceilings (move prose explanations to commit messages).
  - Consolidate `loop/tables/units/` (698 files) and prune dead subsystem triggers from the root hourly lane. The game engine's and GPU layer's checks stay (D9).
- **Falsification gate:** Close `1177/gate-30s` from `unmeasured` to `holds` (p95 ≤ 30 s over real changes); bring root hourly cold projection from 6,291 s below its 3,600 s bound (`1177/hourly-3600s`); no commit that adds zero reached symbols edits `apple/ratchets.toml`.

### D9. The game engine, its GPU layer and its physics are on the critical path

- **Standing:** `game/` (LLP 1183), `gpu/` (LLP 1187), and the physics under `game/physics` (LLP 1188) are product work and a core part of Exact, not a substrate awaiting a consumer: games are the consumer. They are finished and landed to LLP 1206's bars as the app path is, in this repository (§5 Q4).
- **Exceptions to this RFC:**
  - D1's freeze on new crates does not apply under `game/` or `gpu/`.
  - D8's substrate rule is read in their own terms: a new capability needs an in-tree game that uses it and a reading on hardware.
  - D8's cuts to apparatus still apply (coarse ceilings, explanations in commit messages), and their checks keep running. They may form their own gate and hourly lane inside the same 30 s and 3,600 s bounds, so that neither path slows the other.
- **Integration before new capability (LLP 1185.004 D1):** a game runs inside an Exact session: the session's input timestamps and device rules, a host view over the platform's GPU surface (on Apple, a Metal layer driven by the session's GPU thread), Contract UI over the game, and the same delivery and updates.
- **Forcing function:** the in-tree games on physical devices: iPhone 12/SE, mid-range Android, and Safari, Firefox, and Chrome. The bars are the simulation tick's p95 (4 ms planar and 12 ms spatial, LLP 1188), frame pacing at the display's rate, input-to-photon latency, memory, and page and bundle bytes, with executor admission on Metal, Vulkan, and the web ring (LLP 1187).
- **Falsification gate:** a decision record with same-day device readings for at least two in-tree games on each of iOS, Android, and the web, every bar met or its miss explained by measurement, and state digests equal across x86-64, arm64, and wasm32.

---

## 3. Execution sequence

| Wave | Focus | Exit criterion |
|---|---|---|
| **Wave 1 (Immediate, weeks 1–2)** | Freeze new substrates (D1); delete `engine/shell` (D2); quarantine `js/vm` out of root workspace/product path as an isolated parallel R&D track (D3); adopt `rules/DEFERRED.md` + LLP 1185 D1 ratchet cleanup (D8). | Root workspace trimmed; gate p95 ≤ 30 s measured; hourly < 3,600 s. |
| **Wave 2 (M2 verdict, weeks 2–4)** | Land UIKit scroll rebind + quiet scroll on `engine/interim`; conclude `engine/core`'s 3-week time-box (Q1); unblock `app.ts` + Thin Hermes + LLP 1198.001 D1–D2; land the Notes collection on Exact's store; run physical-device M2 Shop + Notes benchmark on iPhone 12/SE + browsers; put a game inside an Exact session on the Apple host and read the game bars on iPhone (D9). | M2 decision record committed with physical-phone numbers; game bars read on iPhone; `engine/core` (D2, Q1) and the store's matrix against SQLite (D4) read on hardware. |
| **Wave 3 (Authoring + Android, weeks 4–8)** | Land LLP 1191 compiled-once components + derived routes + zero-`eval` web; run bounded-TSX vs. Contract bake-off (D6); land thin hybrid HWUI + native-primitives Android slice before freezing `scene/tables/scene.json` (D5, Q2); Vulkan admission and the game bars on mid-range Android (D9); close escaped real-defect checks (D7). | Primary authoring surface chosen by agent benchmark; Notes + Shop running on Web, iOS, and Android with outside-process AX and hit-test checks; two in-tree games running on Web, iOS, and Android (D9). |
| **Wave 4 (Public beta)** | Package 15–20 real native modules + versioned prebuilt CLI + signed OTA delivery & rollback across Web, iOS, and Android (D5); audit exact2 fixes into exact3 across ready paths (Q3). | Clean machine without `rustc` installs CLI, ships both apps to devices, and verifies signed update + rollback. |

---

## 4. What this trades off

- **Desktop hosts and bespoke substrates slip.** macOS, Windows (LLP 1197) with Direct3D 12, Linux, watchOS, tvOS, and the custom JS VM / LayoutNG / native LSM leave the critical path until Web + iOS + Android win on real apps and games.
- **Two critical paths share attention.** Keeping the game engine on the critical path (D9) splits review, device time, and hourly capacity between apps and games. Each path holds its own gate bound, and neither waits for the other.
- **Temporary dependence on copied crates and incumbent engines.** Keeping Thin Hermes and copied `exact_kernel`/`taffy` through M2 accepts ~1.5–2 MB of Hermes when an app uses TypeScript and temporary copied-runner debt until a single replacement clears its phone gate.
- **Narrower initial proof claims.** Recording module I/O at the door instead of snapshotting a custom JS heap trades forkable JS-heap proofs for shipping TypeScript and npm compatibility now, with `Tested` receipts stated honestly.

---

## 5. Settled tactical decisions (Q1–Q4)

Four bounded tactical choices alongside D1–D9 are settled as follows:

1. **Q1 — `engine/core` (LLP 1190) timing: strict 3-week time-box.** Give `engine/core` one 3-week window right now to clear `1190/turn-equivalence`, `1190/cost-laws`, virtualized lists + tabs, and device `hello` bytes without regressing cold-content latency. If it passes, cut over and delete `engine/interim` + copied `runner/`; if it misses, move `engine/core*` to `trials/` and fix `engine/interim`'s two E18 causes in place.
2. **Q2 — Android presentation posture: hybrid HWUI + native OS interaction primitives.** Android's View system is less uniform and slower than UIKit, and startup, draw, scroll, and list performance on older and slower Android phones matter directly under LLP 1206 Value 1a. Keep HWUI `RenderNode`s for layout, boxes, cards, text, and lists, keep text input (`EditText`/IME), real accessibility elements, dialogs/sheets/pickers, `WebView`, haptics, predictive back, OS dynamic-color tokens, and scroll/overscroll physics unconditionally native, and settle remaining controls per `LLP 1177 D6` by measuring both speed and LLP 1115's notice test on current and older Android devices.
3. **Q3 — `exact2` posture during Waves 1–3: parallel full speed, followed by a systematic fix audit.** Keep `exact2` advancing at full speed in parallel to support its active users and momentum. Once `exact3` reaches readiness across its core app paths, audit every fix landed in `exact2` and carry forward every one that applies to `exact3`.
4. **Q4 — where `game/` and `gpu/` live: in this repository.** One repository holds the app path and the game path, so a change that touches a host and the engine lands as one change through one queue. The separation D9 allows is a gate and an hourly lane of their own, not a second repository.
