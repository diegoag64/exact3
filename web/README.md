# Web emitter

`exact-static-web` compiles Contract with the compiler library, boots each
literal build route in the runner, and projects its settled nodes to HTML.
The browser owns layout. No kernel geometry enters the output. Static routes
ship no script. The element table admits views, text and buttons; unsupported
properties and styles are refused before publication. The counter entry adds
only its reachable numeric state, press assignment and text binding.

```sh
cargo run -p exact-static-web -- build apps/hello --out target/site/hello --dev --json
cargo run -p exact-static-web -- build apps/web-fixture/counter --out target/site/counter --json
cargo run -p exact-static-web -- build apps/hello --out target/site/left --fragment left --json
```

The output destination must be new. A build stages all its files beside that
destination and renames the complete directory into place. An existing path
is refused, so a failed build cannot erase a served site or unrelated files.
`/` becomes `index.html`; a literal route `/about` becomes `about/index.html`.
Unknown URLs use the emitted `404.html`, under the static host's 404 convention.
An authored `notfound render=build` route is settled at an unmatched URL and
rendered into that file. Its view must pass the same admission and projection
checks as other routes. The built-in document is used when no not-found route
is declared.

`--fragment left` writes content for an existing element with `id="left"`.
Insert `index.html` inside that element. The fragment emits no ids, head or
document shell. Its host typography is scoped with `@scope (#left)`. Authored
styles belong to the emitted elements. A second mount gets a different root
id; `tests/two-copies.html` is the embedding fixture.

The manifest supplies `name` and optional `lang` (English when absent).
The compiler also requires its normal `app.id` and `app.name`. The document
leaves colour scheme to the browser and uses system typography. The empty
data favicon prevents a second network request without shipping an icon.

## Results and provenance

`build(&Build)` returns `exact_op::Envelope`. The verdict and exit status
come from `exact-diag` findings. Each artifact has its raw bytes and SHA-256
revision; `result.files` adds raw and Brotli sizes by filename. Compression
uses Bun's built-in Brotli at quality 11, window 22 in a build-time child
process. No compressor links into the emitter. Tests independently measure
with the `brotli` dev dependency.

`receipt.input.inputs_sha256` hashes length-delimited source names and
contents, the manifest, encoded plan and content-affecting build options.
An unresolved graph or an input outside the app directory is refused.
The output directory does not affect this hash.

A development build writes `provenance.json`, unreferenced by the page.
`why(site, "/#0")` returns hello's declaration range. Paths are route URL,
`#`, then zero-based child indices from the route root. The table keeps the
compiler's original token ranges alongside the declaration's first-line
ranges. This accommodates the compiler's current node map, which records
`text` rather than the complete `text "Hello world"` declaration. Multiline
declaration coverage needs a compiler interface extension. Release output
contains no table; its page bytes equal the development page bytes.

## Refusals

| Id | What must change |
|---|---|
| `web.static-required`: active lowering | Use numeric literal state, addition, string concatenation and number-to-text conversion, with one assignment per parameterless press; add lowering for other expressions. Persisted state and mutable region structure need their own lowering. |
| `web.static-required`: effects | Remove the named resource, timer, sequence clock, module event, drawing surface, interactive look, external font or animation, or add its lowering. |
| `web.static-required`: URL inputs | Remove bindings or region conditions/keys that read query or fragment inputs, including through derives, or add URL-dependent lowering. Direct location fields are conservatively refused by their plan field positions in routed plans, including aliases and list items. |
| `web.static-required`: inline runs | Remove nested text runs or add inline run projection. |
| `web.static-required`: percentage-height roots | Use a definite or automatic root height, or add a containing-block chain for the document or mount. |
| `web.static-required`: element projection | Use a view, text node or button. Text, test ids, accessibility labels and the button's type and role are projected. Add a row for every other node kind or property. |
| `web.static-required`: style projection | Use display, flex-direction, box-sizing, appearance, width, height, padding sides, font-size, font-weight or line-height. Relative values support em, rem and viewport units; dimensions support auto, points and percentages. Other styles, relative units, dimension forms and value kinds need projection rows. |
| `web.static-required`: settlement and provenance | Repair a runner settlement failure or restore a node's plan site and compiler source range before projection. |
| `web.static-required`: route enumeration | Declare literal paths with render=build and no pages source. An authored not-found route also needs render=build and no pages source. |
| `web.repeated-active-site` | Move the named active site outside its loop, or add per-instance state, bindings and handler lowering. The refusal carries the active node's source range; static loops remain admitted. |
| `web.input-invalid` | Repair malformed JSON, a missing name, invalid lang, Contract source, unresolved source graph, an input outside the app tree or duplicate route output. Restore source text needed for development provenance. |
| `web.environment`: inputs | Supply an existing readable app, manifest and source inputs. |
| `web.environment`: output | Choose a new destination; restore parent-directory write access or disk space for staging, artifact writes and publication. Correct a system clock before the Unix epoch. |
| `web.environment`: measurement | Install Bun on PATH when it cannot start. Restore child-process/input access, Brotli support, UTF-8 output or numeric byte-count output as named by the failing step. |
| `web.environment`: provenance encoding | Rebuild if development-table serialization fails. |
| `web.usage` | Supply `build APP --out DIRECTORY`; fragment ids begin with a letter or `_` and contain letters, digits, `_` or `-`. |

Requirement refusals carry their declaration or dependent node's compiler
range. Tables without a mapped declaration or dependent node carry no range.
An unrelated node's range is never substituted.

These records use `exact-diag`. Their ids are declared once in this crate
pending admission by the diagnostic catalogue's owner. The shared CLI's
operation table also needs the build and provenance rows and value-bearing
flags. This crate does not change either shared table.

## Verification

```sh
bun install --frozen-lockfile
cargo test -p exact-static-web
bun test web/tests/browser.test.mjs
cargo clippy -p exact-static-web --all-targets --no-deps -- -D warnings
cargo fmt -p exact-static-web -- --check
```

The browser test first tries `tools/browser/launch.mjs`. When its helper
imports are unavailable it launches an owned headless Chrome and speaks
DevTools directly. The server is std-only Rust inside the integration-test
process, on an ephemeral port, with independent connections for preconnects.
The font measurement is a separate browser-native probe. Its metrics feed
the copied kernel's text-measurer seam; the kernel lays out the same plan
at 390 × 844 and 1200 × 800. No output-page box feeds the oracle.

`ratchets.toml` holds delivered byte ceilings, including the document's
inline CSS. A count above its recorded value fails and names the new number;
shrinkage passes. Script tags, event attributes and module preloads fail, and the
browser independently checks that no script runs. The dependency closure
and the reason for each direct dependency are in `DEPENDENCIES.md`.

## Active regions

`apps/web-fixture/counter` is the counter-only entry. Its `/` is static and
`/counter` activates in place. The complete fixture entry still needs compiler
admission for its image attributes before it can qualify through this emitter.
The full fixture's other routes are outside this entry's measurement.

`src/lowering.rs` rewrites the reached plan bytecode to the literal, variable
and call representation of LLP 1177.009. A single JavaScript printer reads that
representation. The plan supplies the initializer, assignment and text
expression; no counter transition is authored in the emitter. Numeric addition
and number-to-text conversion are target primitive boundaries checked by the
shared engine trace. This pass introduces no resource or router rule source.

Only instantiated nodes supply roots. Press bodies determine the state that
can change, and only text bindings reading that state are printed. Unused
actions and other routes ship no code. Static nodes have no activation marker.
Each mount's script captures its own slots and its parent root; selectors stay
inside that root. A press writes the existing text node's data. Activation
creates no replacement DOM and does not rewrite initial text.

The counter ships 973 raw / 356 Brotli bytes in one document. Its script payload
is 224 raw / 127 Brotli bytes. Each press stops propagation at its innermost
handler, matching the engine. This costs one raw script byte and five Brotli
bytes; the complete document grows by one raw byte and eight Brotli bytes. Brotli uses
quality 11, window 22. Hello stays at 286 / 118 and two static copies at 466 / 170,
with zero script bytes. These are ceilings in `ratchets.toml`.

The same `counter/slice.toml` runs through `exact_engine_slice` over
`exact_engine_interim` and through Chrome. A variant changes the initial count
to four and the increment to three, with an unreachable action, and runs both
ways too. Browser checks retain the existing nodes, exercise pointer input,
count two mounts independently, and read the initial HTML with JavaScript
disabled. Seeded emitted pages add two, target the heading instead of the count,
or share state across mounts; the unchanged acceptance path refuses each. Nested
pressables are compared with the runner after the same inner press. Seeds that
let that click bubble or print the unreachable action fail those same checks.

The comparison uses the copied build without trimming its runtime:

```sh
bun host/web/build.mjs apps/web-fixture/counter --out target/webrt-copy --production
EXACT_WEB_COPY=target/webrt-copy bun test web/tests/browser.test.mjs --test-name-pattern 'comparison reading'
```

Five cold tabs per build run the same steps, including the copy's interaction
activation. The receipt at `target/webrt-comparison.json` records every fetched
closure file, raw bytes, independently compressed Brotli bytes, browser version
and trace events. Parser time is the union per thread of V8 parser spans inside
page-script execution/compilation and background parsing. Evaluation is the
inclusive duration of `EvaluateScript` and `v8.evaluateModule`; parsing nested
there also appears in the parser reading. CSS parsing and driver expressions
are excluded. Timings are local readings with tracing overhead, not a launch
bar or a choice of M1's runtime. The product-list comparison remains open.

## Next slice

The product list needs typed URL/query lowering, links, collection projection,
per-instance state and declared resource snapshots. Notes also needs input,
action parameters, multiple writes and the asynchronous resource definition.
Both need complete node and binding ranges from the compiler. Keep those
additions behind admission and measure each delivered closure before admitting
its bytes. The current public build interface and root-scoped activation are
unchanged; this pass does not expose the expression representation as an API.
