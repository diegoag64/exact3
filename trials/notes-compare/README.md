# Notes on two web builds

This trial measures production builds of the unchanged `apps/notes` source.
It changes neither compiler nor runtime. LLP 1177.017 records the reading.
Under LLP 1177.010 §3 this is a trial, not a runtime or a blocking unit.

Run from the repository root with Bun, Chrome, and an installed `playwright-core`:

```sh
PLAYWRIGHT_MODULE=/path/to/playwright-core/index.mjs \
  CHROME=/path/to/chrome \
  EXACT2_COMMIT=<revision> EXACT3_COMMIT=<revision> \
  bun trials/notes-compare/run.mjs <exact2-build> <exact3-build> [output-directory]
bun trials/notes-compare/analyze.mjs [output-directory]
bun trials/notes-compare/bytes.mjs <exact2-build> <exact3-build> [output-directory]
bun test trials/notes-compare/analyze.test.mjs
```

The two inputs are build directories, not development servers. Build exact3 with
`cargo run --release -p exact-static-web -- build apps/notes --out <new-directory> --json`.
For exact2, install its pinned dependencies with `bun install --frozen-lockfile`,
copy `apps/notes` outside that checkout, then use
`EXACT_APP_DIR=<copy> bun host/web/build.mjs notes --out <new-directory>`.
The latter selects the production JS target. No source adaptation was needed.

`server.mjs` binds two OS-assigned free loopback ports with the same handler.
Files are precompressed at Brotli quality 11 and gzip level 9. Chrome receives
Brotli. Gzip is an offline size column, not a second timing experiment.
Fixture responses use the same encoding and an 80 ms artificial delay on both
sides. Reads are the repository fixtures, sends return its saved-note fixture;
HTTP 500 and held list responses are explicit behavioural scenarios. The save
fixture is fixed: it does not echo the timing experiment's ten typed characters.

`probe.mjs` installs observers before application script. It maps the authored
`https://notes.example` fetches to each page's own fixture server, retaining the
authored `Response.url` for exact2's final-origin admission. No redirects, cookies,
CORS, DNS or TLS are measured. This adapter uses browser fetch, so CDP network
emulation covers both document and data traffic. It adds the same wrapper to
both apps. Application sources and built files are not rewritten.

Each cold load has a new browser context, HTTP cache, storage and page. A context
uses 1200 × 800 CSS pixels at scale 1. The slow profile uses Chrome CDP emulation:
4× CPU, 150 ms latency, 1.6 Mbps down and 750 Kbps up. There are 15 repetitions per
side, profile and entry route, and 15 per side/profile interaction sequence.
The order is exact2 then exact3; thermal and other process load are uncontrolled.

Paint and LCP come from PerformanceObserver; CLS excludes shifts after input.
TBT sums max(0, duration − 50 ms) for completed tasks starting from FCP
through content plus 250 ms. This is a fixed observation window, not Lighthouse
TTI. Pre-content excess, including pre-FCP tasks, is retained separately as
`blockingBeforeContent`. Script evaluation is CDP `ScriptDuration`, including probe execution.
Content is polled every 5 ms and marked after two animation frames. On `/` the
condition is the first row text equalling `Groceries`; on detail it is the input value `Ideas`.
Interaction marks include controller dispatch and two animation frames. They
are upper bounds on presentation, not isolated handler CPU or INP. Event Timing
entries (Chrome's minimum 16 ms threshold) are preserved separately, including
processing and presentation fields when Chrome provides them. Paint entries
are navigation entries, not per-interaction paint confirmations.

A row timing ends with detail's title value present. A key timing starts before
trusted keyboard input and ends after two frames; all 150 key readings per
side/profile are kept, together with the 15 trial medians. Save-to-request uses
the fetch wrapper's timestamp; save-to-answer uses the PATCH response body
completion plus two frames. Neither app authors a successful-save message, so
this last mark is completion opportunity, not an observed success indicator.
Back ends with the second list row present plus two frames.

Memory disables the performance observers and request-log accumulation. It uses
CDP metrics after an explicit full GC, initially and after every
one of twenty list/detail/Back cycles. Retained heap and all CDP-counted DOM
nodes are reported. Growth is evidence to investigate, not proof of a leak.

Behaviour follows the UI portion of `session/tests/support/walk.rs`, with HTTP
500 substituted for its failed transport answer. Each snapshot retains visible
leaf text candidates and input values, address, native history, request bodies and aborted
requests, document title, focus, document and element scroll offsets, the full
unignored accessibility roles/names/values, and six Tab destinations and the open-page count. Text candidates are
selected by rendered boxes and visibility, independently of accessibility hiding.
Every checkpoint also has a screenshot. `visual-review.json` records the reviewed
visible text: on exact3 detail the first list row is covered by the editor while
the second remains partly visible. This manual raster review is a reading, not a
general OCR or occlusion algorithm; `compare.mjs` reads it alongside the DOM candidates. Tab starts at the document body;
focus is restored afterward. The direct-page walk cannot perform the session
CLI's journal reopen, historical request resurrection, source inspection or
Forma token edit; these are counted separately in the research record.

`raw/` holds observations and summaries. `network.json` retains the first cold
load per side/profile/route and the twenty-cycle warm leg. `bytes.json` separates
network closure from all files in the build directory, including unrequested
installation and build metadata. Embedded script/style sizes are diagnostic
components of documents and must not be added to document totals. The inventory
contains sizes, not the contents of generated receipts or app plans.

After a new run, review its checkpoint screenshots and update `visual-review.json`,
then run `bun trials/notes-compare/compare.mjs [output-directory]`. The comparison
keeps the DOM candidates separate from the raster-reviewed text.

The analysis rejects missing repetitions, missing metrics and page exceptions.
Its retained negative fixtures remove a repetition, remove a paint, and inject a
runtime failure through the same validator. These test accounting, not either
implementation's semantics. No blocking gate row is added.

Set `COMPARE_PHASE=loading`, `COMPARE_PHASE=behaviour` or `COMPARE_PHASE=memory` to rerun just that
subject while preserving the other raw readings. All source/URL adapters are
identical across phases. The retained interactions are from the complete run; loading, memory
and behaviour are from focused runs. Loading explicitly reads the first row
text. The memory probe disables observer and log accumulation.
