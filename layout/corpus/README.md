# Generated layout corpus

LLP 1172.004 E1 and LLP 1186 E11 govern this oracle. A typed tree supplies
inline CSS and the engine's computed styles. The CSS and engine writers
share the declaration table in `src/property.rs`, whose value types admit
only declarations CSS accepts. The engine writer applies inherited text
properties and direction during tree construction, and sets the values the
browser computes for an unstyled `div` that the engine's defaults leave
otherwise (`unicode-bidi: isolate`, and `normal` for the grid container's
`align-items` and `justify-items`). A percentage reaches the engine as the
authored decimal (`29%` as twenty-nine hundredths), not as a binary
fraction; a row control compares `1%` and `29%` exactly with the browser's
computed value and the engine's field.

The generator emits 500 documents per family in each set. Development
seeds are 0–2999. Held-out seeds are 3000–5999. Both sets use the same
generator. Use the development set for repairs. The held-out set stores,
a seed, only a digest of the frames the browser measured: the tree says
whether the engine matched each held-out document and nothing about what
the browser computed. Its ledger is counts by family and stratum, and the
CLI refuses to print, reduce or compare a held-out case.

## Comparison

The authored root is inside an 800 × 600 block viewport. Chrome runs in
standards mode at device scale 1, with scrollbars disabled. Its Ahem face
is loaded by `@font-face`. Capture begins after the face reports loaded,
`document.fonts.ready` resolves, and the viewport and client sizes match.

A frame is a principal box's border-box x, y, width and height in
sixty-fourths of a CSS pixel relative to the page, so a subtree moved as a
whole moves its root, and its scrolling area's width and height in whole
CSS pixels. Every principal box has a frame, empty ones included. On the
engine side, presence comes from the fragments the engine emitted: a box
with no fragment is absent and a box with two differs, whatever the style
says. A missing principal box is distinct from a zero-sized box.

The browser's `scrollWidth` and `scrollHeight` are whole pixels. The
pinned browser rounds the scrolling area's extent half up, whatever the
box's position (controls at 31, 32 and 33 sixty-fourths above a whole
pixel). The engine's extent in sixty-fourths corresponds to the browser's
pixel `p` exactly when it lies in `[64p − 32, 64p + 32)`; nothing wider is
allowed. The engine's extent runs from the padding edge at the start of the
overflow direction to the farthest content edge. A box that is not a
scroll container extends right, or left under `direction: rtl`, and down;
a flex scroll container's reversed main or cross axis turns its axis
around (controls for each direction, flex direction and wrap). The
fragment's overflow is united with its border box, so an end within the
end border is read from the children's contributions and the line boxes.

The comparison reports the first difference in box order across presence
and border boxes, then across the scroll extents. The held-out comparison
is digest equality of the same frames.

The test font is Ahem from the pinned web-platform-tests checkout. Its
face is ascent 800 and descent 200 of 1,000 units with no line gap; the
browser's font backend rounds each to a whole pixel at the used size, and
the engine's shaper hands over the same whole pixels (a baseline control
at every generator font size and a 16 px `line-height: normal` control).
The browser harness requires the exact font content digest and the version
string `Google Chrome for Testing 156.0.8078.4`. Set `EXACT_WPT_DIR` to the
checkout and `EXACT_CORPUS_CHROME` to the executable when the harness
cannot find them. It checks for `wpt` under the system temporary directory
and for the browser on PATH or in the Playwright browser cache.

## Captures

Every stored capture row is bound to a digest of the serialised document
and the browser script that holds the page fixture and the measuring code.
Replay fails for a seed whose document the writers would now serialise
otherwise. Both files carry one generation identity, a digest of both
bodies, and a mixed pair is refused. The recapture checks 96 consecutive
seeds of each set, 16 of each family, chosen by `EXACT_CORPUS_ROTATION`.
The hourly row sets it to `hour`, the hours since the Unix epoch at the
run, so every document is rechecked every 32 hours; the run prints the
value, and a failure is reproducible with it.

## Commands

```sh
cargo test --release -p exact-layout-corpus -- --nocapture
EXACT_CORPUS_ROTATION=0 cargo test --release -p exact-layout-corpus browser_ -- --ignored --nocapture
cargo run -p exact-layout-corpus -- case 438
cargo run -p exact-layout-corpus -- reduce 438
cargo run -p exact-layout-corpus -- cluster
```

The first command replays all 6,000 stored readings with no browser,
refuses any ledger difference, requires at least 400 accepted layouts per
family per set, and checks the cluster file's binding. A failure of tree
construction, shaping delivery, projection or the harness's slice budget
fails the instrument; only the solver's own execution is a trap. The
second command recaptures the rotation's sample, compares the browser's
computed style for an unstyled box and for every declaration the generator
and reducer write with the engine's fields, and runs the font and geometry
controls. Use the default profile for the CLI so a solver panic can be
classified as a trap.

The reducer considers deleting a subtree, lifting its children, deleting
declarations or text, and simplifying typed values. It measures each
candidate in Chrome and in the engine, and keeps a candidate only when its
first difference is on the same authored box, display and formatting
context, field, sign and magnitude. The cluster key is the reduced tree
with every declaration's value, and the first difference's box, field and
delta. The cluster file carries, a cluster, the rule from
`data/cluster-rules.tsv` or the word `unattributed`, and is bound by digest
to the development ledger, the reducer, the rule table and the capture
generation; the replay suite checks the binding, its own body and that its
counts are the ledger's differing cases, and re-runs each cluster's
document in the engine against its stored frames and first difference. A cluster is a reduced shape, not
a verified common cause.

`capture` records both seed sets. `refresh-ledger` replaces the replay
ledgers after an intended solver change. Review the development outcomes
and held-out count changes before committing, and run `cluster` after.

## Strata

The ledgers publish, beside the family table, the documents in each
stratum that moves the matched share: one visible box, an authored zero
width or height, an empty leaf box, text at `line-height: normal`, a
percentage that is not a binary fraction, right-to-left, and a reversed
flex axis. Each is a predicate over the generated document, so both sets
are divided alike. The block scenario that only sets `max-*: none` is drawn
at half the weight of the others.

## What the generator cannot produce

Floats, inline runs of different styles, vertical writing, tables, sticky
and fixed boxes, a scrollport other than `overflow: hidden` on a positioned
container, replaced boxes, mixed-script or bidirectional text, and nesting
deeper than a container in a container.

## Known limits

- The text engine makes a line `ceil(ascent + descent)` units high and puts
  its baseline at `trunc(ascent)`; metrics that do not sum to a whole unit
  lengthen the line by one unit (a seed keeps the `f32` 0.8 and 0.2 em
  metrics, which read 1,025 units at 16 px against the browser's 1,024).
- The browser's whole-pixel extents leave a 64-unit window of engine
  extents that round to the same pixel; rectangles are exact.
- Within an end border the scrolling area is read from the children's
  overflow contributions and the block solver's line records; a solver that
  leaves a child out of its own overflow there reads as including it. A
  change to the line record format fails the instrument.
- The browser excludes a zero-area border box from scrollable overflow and
  serialises `normal` gaps and spacing, which the engine stores as zero;
  the observation compares those as zero.
- A held-out digest says per seed whether the engine matched.
- The two capture files are written one after the other; a pair a crash
  leaves mixed is refused by its generation identity, not prevented.
