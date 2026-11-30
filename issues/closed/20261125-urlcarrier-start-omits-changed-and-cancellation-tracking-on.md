# URLCarrier.start omits changed() and cancellation tracking on refused URLs and rejects uppercase HTTP(S) schemes

**Status:** Closed
**Systems:** apple/transport (URLCarrier request validation and failure delivery)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Lowercased URL schemes before checking HTTP(S) in URLCarrier.start, tracked locally refused tickets so cancellations suppress delivery, and invoked changed() after delivering URL refusals.
**Severity:** P2
**Related:** LLP 1184 (Mid-flight cancellation and teardown)

Verification: verified by running.

At `9166f412`, `URLCarrier.start(_:)` (`apple/transport/Carrier.swift:52-64`) validates request URLs with:
```swift
guard let url=URL(string:address),["https","http"].contains(url.scheme ?? "") else {
    queue.async { [self] in guard !closed else {exact_carrier_release(raw);return};finish(raw,nil,Data(),"request-url: supply an absolute HTTP URL",1);exact_carrier_release(raw) };return
}
```
This has three compounding defects:
1. Foundation's `URL.scheme` preserves input case (`URL(string: "HTTPS://example.com/items")?.scheme == "HTTPS"`), so `["https","http"].contains(url.scheme ?? "")` rejects valid uppercase/mixed-case HTTP(S) schemes. The Contract compiler explicitly permits uppercase HTTP(S) schemes in `contract/lower/src/fetches.rs:85-95` (`let scheme = scheme.to_ascii_lowercase()`) while preserving the authored URL verbatim in `fetch.url = url` (`contract/lower/src/fetches.rs:213`), and `runner/src/runner/fetches.rs:111-118` expands that template verbatim into `Request.url`.
2. When the `else` branch delivers the refusal on `queue.async`, it calls `finish(...)` without calling `changed()` (contrast `apple/transport/Carrier.swift:105`: `finish(raw,response,body,message,kind);changed()`). In `apple/transport/TransportHost.swift:6`, `changed` is `{ [weak host] in host?.take() }`, the sole trigger that pulls and presents the engine revision produced by `exact_carrier_deliver`. Omitting `changed()` leaves the UI stuck on its loading state even though the engine committed the failure revision.
3. The refused request's `ticket` is never registered in `tasks` (or any pending-refusal set), so an intervening cancellation drained by `pump()` (`apple/transport/Carrier.swift:44-50`, `c.tasks.removeValue(forKey:ticket)?.cancel()`) cannot suppress the queued `queue.async` delivery. When the closure runs, it calls `finish(...)` on a retired request and, under `CARRIER_CHECK || DEVELOPMENT`, appends `"retired request delivered"` to `violations` (`apple/transport/Carrier.swift:123`).

**Trigger:**
Compile and run an iOS app with a declared `source` using an uppercase scheme such as `url "HTTPS://example.com/items"` (or any runtime request URL rejected by `Carrier.swift:62`). On `URLCarrier.pump()`, `start(_:)` enters the refusal branch: the valid uppercase-scheme fetch fails with `request-url: supply an absolute HTTP URL`, `changed()` is never called so the screen never updates to the failure state, and if the engine cancels the ticket before the main-queue async block executes, the refusal is still delivered to the cancelled request.

**Actual vs. expected:**
Actual: Valid uppercase HTTP(S) URLs are refused; refused-URL deliveries never invoke `changed()` (freezing the UI on loading); and cancelled refused-URL requests are still delivered.
Expected: Per RFC 3986 §3.1 (URI schemes are case-insensitive, matching `contract/lower/src/fetches.rs:90`), `rules/RULES.md` P14 (cancelled work should not be delivered), and the normal completion path at `apple/transport/Carrier.swift:105`, `start(_:)` should compare `url.scheme?.lowercased()` against `["https", "http"]`, track locally refused tickets so an intervening cancellation suppresses delivery, and call `changed()` after `finish(...)`.

**Verification & siblings:**
Verified by running a standalone Swift probe compiling `apple/transport/Carrier.swift` with `-D CARRIER_CHECK` against C-ABI stubs:
- Polling `"HTTPS://example.com/items"` delivered `("request-url: supply an absolute HTTP URL", kind: 1)` with `changedCalls=0`.
- Polling ticket `42` with `"HTTPS://example.com/items"` and then cancelling ticket `42` in a second `pump()` before the main queue drained still delivered the refusal and recorded `violations=["retired request delivered"]`.
Also verified via `swift -e` that `URL(string: "HTTPS://example.com/x")?.scheme` is `Optional("HTTPS")`, and read `contract/lower/src/fetches.rs:85-95,209-213` and `runner/src/runner/fetches.rs:111-118`.
Sibling check: `web/src/resource.js:3-6` passes `request.url` to browser `fetch()` (case-insensitive scheme per WHATWG URL) and delivers both responses and errors through `complete()` -> `deliver()` -> `render()`, checking `entry.status !== 'Pending'` before applying. `web/src/markup.rs:173-185` and `runner/src/share.rs:196-208` both lowercase schemes before checking `http`/`https`. `apple/swift/Href.swift:15` and `apple/swift/ImageLoader.swift:75-111` do not perform case-sensitive `url.scheme` checks.

**Suggested fix & regression test:**
In `apple/transport/Carrier.swift:62-64`, check `["https", "http"].contains(url.scheme?.lowercased() ?? "")`. Track locally refused tickets (e.g., a `Set<UInt64>` checked and removed in `pump()`'s abort callback, `close()`, and the `queue.async` closure), skip `finish` if closed or cancelled, and call `changed()` immediately after `finish(...)`. Add unit/carrier tests covering an uppercase `HTTPS://` URL succeeding, a refused URL invoking `changed()`, and cancellation suppressing a pending refused-URL delivery.

### Siblings checked

web/src/resource.js (fetch handles uppercase schemes and complete/deliver checks Pending status and calls render()); web/src/markup.rs and runner/src/share.rs (lowercase scheme before http/https check); apple/swift/Href.swift and apple/swift/ImageLoader.swift (no case-sensitive .scheme check).
