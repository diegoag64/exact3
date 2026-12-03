# What the beta does not do

This list binds as [`RULES.md`](RULES.md) does. It comes from
[LLP 1207](../llp/1207-refocusing-exact3-around-shipped-apps.rfc.md), which says why each line is here.

The beta is done when a machine without `rustc` installs the versioned `exact` toolchain, builds and
verifies two real apps for the web, iOS and Android, and delivers a signed update and a rollback to
physical devices (LLP 1207 D5). The two apps are the shop benchmark and an authenticated, offline
Notes app with TypeScript logic, a declared collection and device packages (D1). Two in-tree games
on the same three platforms are held to the same bar (D9).

Anything those apps and games do not need is deferred, whether or not it is listed below.

## Adding scope

A change that takes a line off this list, or builds what a line defers, says in its commit message
which of these it is:

- **A trade.** It names the line of work that moves behind it.
- **A waiver.** The owner of the project waives the trade, and the message says so.

Without one of the two, a reviewer refuses the change.

## Platforms

- **macOS, Windows, Linux, watchOS and tvOS hosts.** They follow the beta. A change to shared code
  keeps them compiling where they compile today; nothing is built for them, and no check is added
  that only they read.
- **Direct3D 12.** Games reach Metal, Vulkan and the web's command ring first (D9).
- **Android controls drawn or native beyond the settled set.** Text input, system dialogs, sheets,
  pickers, `WebView`, haptics, predictive back, dynamic colour and scroll physics are native; boxes,
  text, lists and painted visuals are drawn. Each remaining control is decided by measurement on a
  current and an older phone (LLP 1207 section 5, Q2), not before.

## Substrates

- **A second UI engine.** One `Engine` implementation ships. `engine/core` has one qualification
  window (D2); past it, it replaces `engine/interim` or moves to `trials/`.
- **The standalone layout and text solvers** (`layout/`, `text/`, LLP 1186). No breadth until they
  meet their instruction bound inside the stated envelope and their parity bar behind one
  product-linked interface (D2).
- **The custom JavaScript engine** (`js/vm`, `js/builtins`, LLP 1189). It is outside the root
  workspace, the gate and the hourly tier, and nothing in a product depends on it. Work on it has
  stopped (D3).
- **A new unlinked crate** under `engine/`, `layout/`, `text/`, `js/vm` or a custom store format,
  until the M2 decision record with physical-device readings is committed (D1). `game/` and `gpu/`
  are excepted (D9).
- **SQLite in an app.** `store/sqlite` is the yardstick Exact's store is measured against and an arm
  of the power-cut rig. No app links it (D4).
- **Sync server expansion** (`sync/`), until an in-tree app uses a collection end to end on a phone
  (D4).
- **Secondary orders and counted prefixes in the collection engine.** `store/collection` holds one
  order per collection and is not a many-index query engine (LLP 1203 D1; D4). Last commit holding
  the retired `store/collection-slice` code: `0338d41869ead72d036025a7b58f351528f6e558`.
- **Rekey on confirmation.** Keys are drawn on the client, so server-assigned rekeying and alias
  maps are not needed (LLP 1203.000; D4). Last commit holding the retired `store/collection-slice`
  code: `0338d41869ead72d036025a7b58f351528f6e558`.
- **The resident bound and its overflowed state.** No beta app consumes a bounded resident
  collection snapshot or its `Overflowed` state (D4). Last commit holding
  the retired `store/collection-slice` code: `0338d41869ead72d036025a7b58f351528f6e558`.

## Authoring and verification

- **Verification-only syntax in ordinary app source** (`Id<T, carrier>`, `parseId`, `formatId`;
  LLP 1196). It stays opt-in until real apps show it earns its place (D6).
- **A second primary authoring surface.** The comparison of a bounded TSX-like surface with Contract
  runs once, before the documents, Exact Studio and the app templates are fixed; one surface is then
  primary (D6).
- **New proof layers.** Lean proofs of asynchronous behaviour (LLP 1172.024 step 6), the
  multi-executor spine of LLP 1201 over engines that do not ship, and properties that only an
  unlinked substrate reads wait until every seeded real-world defect class fails closed on the
  shipped paths (D7).

## Packages

- **More than the beta's packages.** The beta ships 15 to 20 packages, each qualified on the web,
  iOS and Android on a device. A package directory that is a schema and a reducer double with no
  native code is not a package (D5).

## Named debt carried past M2

These are known, measured and recorded where they were decided; none is built before the M2
decision record.

- Derives pulled on demand (LLP 1177 section 5).
- The eleven later-phase refusal entries of a seek's document (LLP 1177 section 5).
- Owner pause for child-owned work, and the other contracted differences the explorer records
  (LLP 1177 section 5; `explore-engine/findings.toml`).
- Durable carriers: reload with pending durable work, and restore from a durable checkpoint
  (LLP 1177 section 5).
- The two copied-code costs named in LLP 1207 D2: a list reply applied by walking every row, and one
  changed row re-solving the list's flex container. They are repaired in `engine/interim` only where
  M2 needs them, or retired with it.
