# Route publication and comparison

The publication has one document per route pattern and a `routes.json` table.
The reference host serves that document with 200, and `404.html` with 404 for
an unmatched path. No request handler is emitted. `web_host: "exact-path"`
refuses a parameterized route; `patterns` admits it.

The fixture moves through actions. Its input chooses a destination, and Press
runs push, replace, go or open. The lowered visits determine history entries;
platform Back and Forward return through the same transaction boundary. A
refused destination keeps the accepted address. Requests whose route inputs
change are aborted; their late completions cannot change the current view.
Returning follows the engine's retained answer and request policy.

`cargo test -p exact-web-routes-check` drives the emitted publication without
a browser, compares each checkpoint with the runner, checks every generated
URL row, and reads the exact awaited dimensions. The hourly
`routes_emitted_comparison_awaits_url_lowering` test drives those same histories
in Chrome through the reference host. It observes native history, request
options and server aborts. Both carriers use the shared record comparison.

Six retained mutations change emitted documents: late reply applied, Back
without cancellation, raw URL entry, address changed before refusal, double
Back, and script added to the stateless 404 document. Each must fail the same
comparison that accepts the control. Reference and harness errors fail the
command. An awaited disagreement that passes also fails it.

`web/tests/routes-awaited.json` retains the link dimensions and page lifecycle.
Link awaits an engine navigation input; the scene currently supplies Press
without a destination. The notes and gates subjects remain awaited.
`web/tests/routes-bytes.json` bounds every released artifact in raw and Brotli
bytes. The comparison stays under its 1,400-line ceiling.
