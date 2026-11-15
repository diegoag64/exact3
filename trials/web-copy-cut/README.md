# The copied web build cut to three entries

The fresh emitter is M1's base: it passes the same cases and has the smaller
closure for every document. Confidence is high for these cases; a smaller copied
closure passing them would reverse the selection. This compares the two web builds
in this repository. The copied catalogue remains unchanged.

Run `bun trials/web-copy-cut/run.mjs`. The trial builds production entries with
`host/web-js/build.mjs`, using its plan reachability and Rolldown linker first.
It patches only staged files under `target/web-copy-cut`, rebundles, and runs the
existing browser observations. The trial is not a production runtime. Its patch
is the transformations in `run.mjs`; its starting copy is the repository's
`host/web-js` and `host/web` at this revision (originally exact2 9d95ed765).

The manual cut removes eleven feature modules, retaining throwing export stubs
so a reached call fails loudly: motion, Markdown, canvas, transform, arrange,
flow, shared transitions, native modules, iframes, reorder and dataset. It removes
the activation sheet loader because every reachable node is already styled by
the copied renderer's selected page sheet. Hello and products retain no script:
the trial deletes capture and checkpoint scripts and module preloads, and their
links navigate to the four rendered documents. Product answers use the same
snapshot file and source URL as the fresh build. The trial's render fetch supplies
a response URL and cache headers; no external request is needed.

Further cuts enter the shared tree, commit and router dispatch, or replace the
host's base style selection. Those need a specialized dispatcher or stylesheet
rather than deletion of an unused module; the trial stops there. Nothing from
the cut becomes production code.

Each build passes hello's text (1 case), the counter's initial state and two
presses (3), and all four product states plus Storage, Back and Light (8).
The browser runs those observations before measuring. Each table row then has
20 cold loads in separate Chrome browser contexts, cache disabled, at 1200×800.
Counter timing includes activation, imported without changing its state. Static
pages execute no script. Tracing reports the per-thread union of V8 parser spans
inside page compilation/evaluation/calls and background parsing. Evaluation is
the sum of EvaluateScript and v8.evaluateModule durations; nested parse also
appears there. Driver evaluations are not EvaluateScript events. Spread is min–max,
not a confidence interval. These local traced readings are not a launch bar.

Closure bytes sum each fetched document, script and preload once; Brotli is
quality 11, window 22, compressed independently per response. No driver JSON or
source manifest is in the closure. Hand-written semantic lines count nonblank,
noncomment lines at module granularity: the fresh counter's active/lowering
printer sources, and the cut counter's retained linked runtime modules, excluding
generated app and entry modules. This conservative source reach count includes
unexecuted branches inside a retained module. Static pages reach zero runtime
semantic lines. `reading.json` retains every sample and closure component.

Browser: `HeadlessChrome/156.0.8078.4`. Times are milliseconds, median [min–max].

| Page | Build | Raw B | Brotli B | Parse ms | Evaluation ms | Semantic lines | Cases |
|---|---|---:|---:|---|---|---:|---:|
| / | fresh | 286 | 118 | 0.0000 [0.000–0.000] | 0.0000 [0.000–0.000] | 0 | 1/1 |
| / | cut | 8222 | 1757 | 0.0000 [0.000–0.000] | 0.0000 [0.000–0.000] | 0 | 1/1 |
| /counter | fresh | 973 | 356 | 0.0300 [0.028–0.036] | 0.3415 [0.328–0.370] | 338 | 3/3 |
| /counter | cut | 96037 | 29790 | 2.1995 [2.145–2.361] | 3.5855 [3.407–4.042] | 8801 | 3/3 |
| /products | fresh | 1091 | 294 | 0.0000 [0.000–0.000] | 0.0000 [0.000–0.000] | 0 | 8/8 |
| /products?category=storage | fresh | 962 | 278 | 0.0000 [0.000–0.000] | 0.0000 [0.000–0.000] | 0 | 8/8 |
| /products?category=light | fresh | 839 | 257 | 0.0000 [0.000–0.000] | 0.0000 [0.000–0.000] | 0 | 8/8 |
| /products?category=absent | fresh | 710 | 231 | 0.0000 [0.000–0.000] | 0.0000 [0.000–0.000] | 0 | 8/8 |
| /products | cut | 11898 | 2472 | 0.0000 [0.000–0.000] | 0.0000 [0.000–0.000] | 0 | 8/8 |
| /products?category=storage | cut | 11770 | 2464 | 0.0000 [0.000–0.000] | 0.0000 [0.000–0.000] | 0 | 8/8 |
| /products?category=light | cut | 11648 | 2430 | 0.0000 [0.000–0.000] | 0.0000 [0.000–0.000] | 0 | 8/8 |
| /products?category=absent | cut | 11520 | 2403 | 0.0000 [0.000–0.000] | 0.0000 [0.000–0.000] | 0 | 8/8 |
