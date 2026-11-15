# Route publication and comparison

`web_host: "exact-path"` refuses a parameterized route by name; `patterns`
is the supported host capability for such a route.

A stateless URL shell publishes one document per pattern and `routes.json`.
Its inline script binds the requested path, query and fragment before the
page activates. An existing literal build route without URL input or local state retains
its script-free document. No request handler is emitted.

The reference server in `web/tests/routes-publication.mjs` reads only that
table. Matching URLs receive the pattern document with 200; unmatched URLs
receive `404.html` with 404. A retained mutation replaces the missing page
with the root document; the same HTTP comparison refuses it.

Fully percent-escaped literal paths without a query have explicit 308 rows.
Other admitted escape spellings, query ordering and undeclared external query
parameters are corrected by the page with `replaceState`. The fragment is
preserved. Literal plus signs are data, not form-encoded spaces.

`cargo test -p exact-web-routes-check` compares 8,592
strict/external URL rows from the emitted script with the engine. The hourly
Chrome check runs eight cold shell entries, a native fragment change and
non-canonical spellings. The plus-to-space
seed changes the emitted script before publication and fails the same Chrome
comparison; a stale-fragment mutation is refused after a native fragment
navigation. A wrong dynamically mounted heading element is also refused.
The hooks are confined to a test module; normal builds contain no
seed branch. The same seed fails twelve generated URL rows.

The full routes, gates and notes subjects remain in
`web/tests/routes-awaited.json`: routed state still needs visit-owned history
and retirement lowering. The broader attempt was reduced to the URL slice
after the integration pass limit. None of those entries is removed.

`cargo test -p exact-web-routes-check` checks those exact refusals, URL and
movement generation, server selection and the comparison's line ceiling.
`routes_emitted_comparison_awaits_url_lowering` and its gates/notes counterparts
are ignored checks that first require their subject to publish. When it does,
they drive emitted documents through the reference server. The comparison
requires eleven emitted-router seeds and compares focus/scroll with ordinary
Chrome navigation. Those seeds, longer movement words, reload, departures and
page lifecycle are not qualified. The test-only carrier is deleted.

The notes phase census is `cargo test -p exact-static-web --lib
notes_publication_refusals_by_phase -- --nocapture`. URL reads in stateful
notes, request route enumeration, authored notfound build policy, the root
containing block and mutation routing still have named phase refusals.

The web source is 2,982 counted lines: table projection/admission adds 138,
URL lowering adds 124 and heading projection adds 31 to 2,689. History, retirement and lifecycle add zero.
The comparison is below its unchanged 1,400-line ceiling.

The Chrome command is `cargo test -p exact-static-web --lib
route_tests::route_shell_builds_one_document_per_pattern -- --ignored --exact --nocapture`.
