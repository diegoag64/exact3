# Web emitter

`exact-static-web` compiles Contract with the compiler library, boots each
literal build route in the runner, and projects its settled nodes to HTML.
The browser owns layout. No kernel geometry enters the output. Static routes
ship no script. The element table admits views, text and buttons; unsupported
properties and styles are refused before publication. The counter entry adds
only its reachable scalar state, action parameters and text/value bindings.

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
| `web.static-required`: active lowering | Use numeric or string literal state, scalar action parameters, addition, string concatenation and number-to-text conversion, with scalar assignments per press or text input; add lowering for other expressions. Persisted state and mutable region structure need their own lowering. |
| `web.static-required`: effects | Declare the resource snapshot in app.json with arguments, gates and collection inputs independent of every handler-written slot, including transitive derives and resources; or remove the named timer, sequence clock, module event, drawing surface, interactive look, external font or animation, or add its lowering. |
| `web.static-required`: URL inputs | Declare finite web.url_states for query bindings; fragment reads remain refused. Direct location fields are conservatively refused by their plan field positions in routed plans, including aliases and list items. |
| `web.static-required`: inline runs | Remove nested text runs or add inline run projection. |
| `web.static-required`: percentage-height roots | Use a definite or automatic root height, or add a containing-block chain for the document or mount. |
| `web.static-required`: element projection | Use a view, text node, document link, button or text input. Text, test ids, accessibility labels and the button's type and role are projected. Add a row for every other node kind or property. |
| `web.static-required`: style projection | Use display, flex-direction, box-sizing, appearance, width, height, padding sides, font-size, font-weight or line-height. Relative values support em, rem and viewport units; dimensions support auto, points and percentages. Other styles, relative units, dimension forms and value kinds need projection rows. |
| `web.static-required`: settlement and provenance | Repair a runner settlement failure or restore a node's plan site and compiler source range before projection. |
| `web.static-required`: route enumeration | Declare literal paths with render=build and no pages source. An authored not-found route also needs render=build and no pages source. |
| `web.repeated-active-site` | Move the named active site outside its loop, or add per-instance state, bindings and handler lowering. The refusal carries the active node's source range; static loops remain admitted. |
| `web.input-invalid` | Give every declared snapshot URL a matching route pattern besides notfound. Repair malformed JSON, a missing name, invalid lang, Contract source, unresolved source graph, an input outside the app tree or duplicate route output. Restore source text needed for development provenance. |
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
shared engine trace. Resource settlement and URL spelling run through the existing runner and router; no new resource or router rule source is introduced.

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

Step 2a selects the fresh emitter. `trials/web-copy-cut/README.md` records the
cut copy, shared cases, closure components, semantic line counts and twenty cold
Chrome loads per document. `bun trials/web-copy-cut/run.mjs` reproduces the
comparison; its own unit runs hourly.

## URL snapshots

`apps/web-fixture/products` keeps the product list and filters, excluding cart
and detail. It uses E3's build-time mode: `app.json` declares the finite
`web.url_states` and `web.snapshots`, mapping request URLs to response files.
The runner boots each URL, consumes the declared GET replies and evaluates the
plan's filter and keyed loop. Invalid, missing or repeated requests refuse the
build. Snapshot bytes participate in the receipt's input hash. Client fragment
reads remain refused, because a server cannot observe them.

`routes.json` maps each complete URL, including its query, to its emitted file.
A static host must use this mapping when selecting a document and serve the
emitted 404 for unknown states. The browser fetches only the selected document;
it does not fetch this map or the snapshot data. Per-request rendering is outside
this pass, because the row's finite states and fixed data are known at build.

Links use the router's canonical spelling of their settled plan href. A link
outside the emitted URL set is refused at its source range. Fragment links are refused by `web.static-required` before canonicalization.
Fragment support needs router-encoded fragment preservation, projected target
identities, and a navigation/anchor agreement test including Back.
The native navigation
action is admitted only when its body is exactly `nav = push(nav, url)` and the
press argument is exactly the href expression and the element table projects it
to an anchor. A matching press on a view or button is refused. The root's Navigate relay has the
same body. The browser owns document navigation and Back; neither handler ships.
The native root's identity and empty Back metadata need no HTML attribute.

The shared `products/slice.toml` runs through the interim engine and Chrome:
open all four URLs, inspect the list, follow Storage, Back, and follow Light.
The browser seeds replace a filtered list with all products, give Storage the
wrong href, and insert a script element; the same acceptance refuses each.
A separate build seed links to an unbuilt state and checks the refusal's range.
The existing keyed-static-loop and repeated-active-site checks remain in force.

All products documents ship zero script closure bytes. The total document
ceilings are 1091/294, 962/278, 839/257 and 710/231 raw/Brotli bytes for all,
Storage, Light and absent respectively. The navigation root contributes 18 raw
bytes of position CSS so the native workload can replay the same entry. Brotli
uses quality 11, window 22. The bar retains its existing total-closure meaning:
294 bytes is the maximum HTML/CSS closure; `script_closure_ceiling_brotli_bytes`
is zero. No JavaScript, serialized answers, runtime or activation marker ships.

Contract currently reads query values with `searchParam` and constructs link
expressions from `path`; typed query constructors from the location model are
not connected to this compiler interface. That admission belongs to the compiler
lane. This emitter neither invents a second query codec nor claims typed query
validation. The shared engine steps check the current URL behaviour.

## Admission census

`cargo test -p exact-static-web --lib census_tests -- --nocapture` compiles every
Contract file in `contract/corpus`, `apps` and the web fixture entries. Each file
is tested as an entry with its sibling sources and existing manifest, or a minimal
manifest where none exists. Rejected compiler inputs remain counted by diagnostic
id. The test reports every unaccounted item across all inputs in one run.

The plan supplies the expected handlers, bindings and resources. Projection records
each property and style it reads, and its markup disposition at the emission site.
The active emitter records handlers and text updates as script, navigation handlers
as native document links, and snapshots as build settlement. Static bindings of
inactive branches settle only when their transitive inputs are independent of all
handler-written slots. Document identity and native button/link roles are carried
by the HTML document and element semantics. Missing or conflicting dispositions
refuse publication with `web.static-required` and every missing item named.

The census uses the same preparation path as publication. Its two retained emitter
mutations drop a handler before recording it, and read href without emitting or
recording it. Both fail the unchanged census; neither mutation enters a normal build.

## Committed input and action parameters

`apps/web-fixture/draft` exercises assignment from a string parameter,
assignment of a constant and arithmetic on state, with ordinary and composed
input. A counted edit increments state before assigning the parameter, so the
comparison observes every invocation, including repeated text. Two buttons pass
different numbers to one action. The lowerer substitutes the plan's action
arguments for LoadParam and prints scalar assignments in plan order. Only reached
handlers, state and dependent text/value bindings enter the script.

`engine/api::Event::Text` carries committed text. The platform owns marked text
(LLP 1177 §2 item 4): compositionstart takes ownership, composing input does not
invoke an action, and compositionend invokes it with the final value. A trailing
input reconciles bindings without invoking the action again. The next beforeinput
or compositionstart begins a new edit. Value projections preserve marked text.
After every action the field reconciles with its binding, including bindings whose
state the action never writes. Value and text setters run only when their values
differ, so an unchanged assignment makes no DOM write. Event adaptation is
platform glue; action bodies and binding expressions are printed from the plan.

The sixteen committed checkpoints in `draft/slice.toml` run through
`exact-engine-slice` over the interim and Chrome. Chrome uses
`Input.imeSetComposition` for marked values and `Input.insertText` for the commit;
it also dispatches compositionend followed by a final non-composing input.
Every checkpoint checks the bound fields and text against the engine slice.
Marked values are browser observations, not engine events. Retained mutations
commit on compositionupdate, invoke twice, skip reconciliation on unchanged
assignment, pass a wrong parameter or omit a derive update. The same browser
acceptance refuses each. The no-op check observes both text mutations and the
input value setter. Size seeds exceed either raw ceiling by one byte.

Draft ships a 2,356-byte script (435 Brotli) and a 3,464-byte document closure
(718 Brotli), held by `ratchets.toml`. The expanded fixture, reconciliation and
composition deduplication cost 1,583/164 script and 1,857/187 closure raw/Brotli
bytes. Hello, counter and products retain their bytes. Web stays under its
2,000 source-line ceiling.

## Next slice

Notes still needs asynchronous resources. The
engine interface already supplies Work, Reply, opaque capabilities, cancellation
and delivery refusals. A browser executor must give the loader only committed
Work, carry its session/generation/owner identity, stop requests named by
`take_cancelled`, and deliver successes and failures through the same door so
late, repeated and retired-owner replies cannot write. The loader must retain
AbortControllers by issued capability rather than by URL. These resource state
transitions need the shared asynchronous definition and bounded engine/JavaScript
traces before printing them by reachability; build snapshots cannot supply them.
Node and binding ranges still need complete compiler coverage. Active sites inside
lists remain refused until per-instance bindings and handlers have a definition.
