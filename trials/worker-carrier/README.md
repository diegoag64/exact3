# Caltrain worker trial

This experiment measures Caltrain's existing Rust sources. It has its own Cargo
workspace and writes builds and readings under the parent worktree's
`target/worker-carrier/`.

Run from the repository root with the pinned Rust target and the repository's Bun
and Chromium tools installed.

```sh
trials/worker-carrier/build.sh
bun trials/worker-carrier/module.mjs
```

The first two builds are the checked-in Caltrain logic package. `full` uses
the root release profile and `size` uses the root web profile. Pinned stable
Cargo refuses `-Z build-std=std,panic_abort`; the size profile uses the shipped
standard library. The `home` build projects the existing data source's query
method to the six names reachable from Home, including the location seed. It
uses the plan codec and drops the draw and widget code and the native ABI.
`probes` adds explicit stress functions and is measured separately. The static
inventory reports all imports, exports, memories, start and mutable globals.
An initial or maximum page is 65,536 bytes. Section sizes exclude section headers.

## Chromium

```sh
bun trials/worker-carrier/run.mjs > target/worker-carrier/browser.json
bun trials/worker-carrier/summary.mjs target/worker-carrier/browser.json
```

The browser test serves a minified page and dedicated module worker over
loopback HTTP. Both placements run the Home Wasm and use the plan's Value
encoding, checked against the native app. The loader measures the actual
signed manifest, integrity-checked transfers, start and first correct board.
Each pair uses the same input and module bytes. A cold leg opens in a fresh
browser context. The repeat visit opens a fresh document in that context.
Resource Timing verifies the compressed body bytes and cache hit for each
artifact. The page's start measurement begins at the first demand after the
proxy loads. The deploy test opens a newer generation on a second tab and
requests the old file both while it is retained and when it has been removed.

The mobile lab uses the web bar's viewport, 4× page CPU setting, latency and
throughputs. The two placements use the same iteration count in the finite
call. The key is sent roughly 15 ms into it. The reading preserves the actual
offset, handling delay and input-to-second-animation-frame time. That frame
interval is a presentation proxy for the asserted DOM result. The physically
entered loop test has its own spin export, a 100 ms watchdog and a real echo
before termination. Its Wasm and JavaScript memory probes are separate from
the timed carrier build. Browser transport buffers include a seven-byte
success wrapper on a reply. Chrome's timer resolution may round a short
codec interval to zero.

`WORKER_CARRIER_ROUNDS` and `WORKER_CARRIER_REPEATS` select the repetition counts for a shorter
diagnostic run. `WORKER_CARRIER_WORK` changes the finite stress size. The checked
receipt uses their defaults. The wrong-board seed sends the south query and
requires that the native north comparison fail, after the real worker
answered:

```sh
WORKER_CARRIER_SEED=wrong-answer WORKER_CARRIER_ROUNDS=1 WORKER_CARRIER_REPEATS=1 bun trials/worker-carrier/run.mjs
```

The receipt's complete transfer closure is for the test page. The proxy also
contains the trial's main-thread control and instrumentation. Qualifying a
Caltrain Contract publication requires its actual render, resources and
controls in the closure.

## Bake

```sh
bun trials/worker-carrier/bake.mjs
```

The native driver calls the original data crate. The interpreter validates
the same Home artifact used in the browser and opens a fresh instance for
each seed. Each driver runs twice as a new process; all seven values must
match in the plan encoding. Two valid Wasm files supply a clock import and a
start function to check the refusal. The content measurement includes the
two directional boards. The separate argument-identity row includes the
upstream location answer and each seeded call's full argument record.
The executable sizes are from stripped release drivers built with the same
profile. They measure these evaluator shapes and their linked dependencies,
before integration into the builder.
