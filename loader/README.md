# Request loader

The hostless slice of LLP 1172.000 E3, E7, E12, E15 and E16.
Time is caller-supplied monotonic milliseconds. No task, socket or timer is created.

The interface is `src/lib.rs`:

1. `Loader<C>::new(body_ceiling)` owns one session's capability book and memory store.
2. `Transport::start(exchange, request)` starts asynchronously; it receives no engine capability.
3. `Transport::abort(exchange)` stops carrying one cancelled exchange.
4. `Loader::pump(engine, transport, now)` takes cancellations before ready completions.
5. `Loader::complete(exchange, reply, now)` checks body bytes and queues the answer.
6. `pump` delivers queued answers through `Engine::deliver` using their original capabilities.
7. `complete` refuses cancelled, consumed and foreign tokens without calling the engine.
8. `Faults` matches the longest live prefix, optionally by method, with hit counts and `times`.
9. `Faults::settle(now)` returns due answers and parked row indices; `release(token)` reorders.
10. `Loaded<E>` implements `Engine` using the loader, fault table and exchange tokens.

Call `Faults::clock(now)` before pumping it. Submit each result from `settle` or `release`
to `Loader::complete`, then pump. `Loaded::settle` does this until no due answer remains.
A fault-table miss or `Action::Pass` exposes the exchange without manufacturing a reply.
A forced request starts a distinct exchange: it cannot consume another parked answer.
Dropping or closing the loader marks outstanding tokens failed, including parked tokens;
the transport observes that failure through `Exchange::failure` or its next `settle`.
The engine cannot receive a teardown completion after its owning loader has been dropped.

`Loaded` records its own refused deliveries in its turn reader. Those boundary observations
preserve the slice's turn numbering without sending a cancelled capability to the engine.

## Stored answers

A complete `GET` with one valid `max-age=N` is stored unless `no-store` or `no-cache`
is present. Header names and directive names are case insensitive. Quoted ages are accepted;
invalid or repeated ages refuse storage. Exact request headers partition the URL key.
The caller's completion time starts the lifetime; equality with the lifetime is stale.
Forced reads bypass storage, and their responses replace or remove the old entry.
Successful unsafe responses (2xx or 3xx) invalidate all header partitions of their URL.
Storage follows the server's answer even when the engine refuses delivery or cancels
after the complete answer arrives. Answers served from storage never write back to it.
A body exceeding `body_ceiling` becomes a `body-ceiling` failure before reuse or delivery.
The original status still invalidates for a successful unsafe response over that ceiling.
This whole-body interface enforces the bound when `complete` receives it; incremental
receive enforcement belongs to the future transports.

This is a slice policy, not a full RFC 9111 implementation. The omitted rules, by section:

- §2: intermediary/shared caches and storage for methods besides GET.
- §3: general status admission, request directives and shared-cache authorization rules.
- §3.1–3.2: field filtering, trailers and stored-field updates.
- §3.3–3.4: incomplete responses and combining ranges.
- §3.5: authenticated shared-cache reuse; the store is session-local.
- §4: generated Age fields, intermediary selection and transformations.
- §4.1: Vary negotiation; exact request headers partition entries instead.
- §4.2.1–4.2.3: Expires, heuristic lifetimes, Date/Age and transit-age calculations.
- §4.2.4: stale reuse and background revalidation.
- §4.3.1–4.3.5: conditional requests, validation, 304 merging and HEAD freshening.
- §4.4: invalidation through Location or Content-Location and other caches.
- §5.1: Age processing.
- §5.2.1: request cache directives.
- §5.2.2: directives besides max-age, no-store and conservative no-cache refusal.
- §5.2.3–5.2.4: extension directives and registry machinery.
- §5.3–5.5: Expires, Pragma and Warning processing.
- §6–7: application cache controls and security mechanisms beyond session/header isolation.

The definition is [RFC 9111](https://www.rfc-editor.org/rfc/rfc9111.html).
The loader adds no image, disk, stream, scheduling, in-flight sharing or real transport policy.

## Acceptance

`cargo test -p exact-loader --no-fail-fast` runs the unchanged notes slice, cache,
cancellation, fault, teardown and body-bound checks, plus behavioural mutations.
`cases.toml` is the fault corpus: three shared cases also run against
`exact_runner::runner::faults::Faults`; six exercise the additional rules.
Each shared case compares every match, exhaustion, pass and final hit count with that definition.
The source ceiling is 800 lines; tests and the case data are excluded.

A transport's `Reply::Failed { kind, message }` preserves the closed engine kind:
`Network`, `Timeout`, `Refused`, `Status` or `Decode`. Unreachable and dropped connections
produce `Network`; the body ceiling and loader teardown produce `Refused`. Fault-table
answers preserve the supplied kind. The fault fixtures compare app failure codes with
the copied runner, including HTTP status and invalid JSON responses.
