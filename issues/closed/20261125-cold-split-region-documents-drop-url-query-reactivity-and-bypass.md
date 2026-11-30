# Cold split-region documents drop URL query reactivity and bypass routeURL canonicalization

**Status:** Closed
**Systems:** exact-static-web (regions, scalar_region, routes)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Required scalar regions to fall back to dynamic lowering when non-href bindings or included regions read URL inputs, and canonicalized cold dynamic document URLs through routeURL(..., true) with refusal handling instead of assigning raw location.search.
**Severity:** P2
**Related:** LLP 1184 (Dropped plumbing)

Verification: verified by running.

### Location
At `9166f412`:
- `web/src/regions.rs:304-343` (`needs_router`, `uses_router_value`)
- `web/src/regions.rs:531-630` (`split` cold-document lowering and query-shell gating)
- `web/src/regions.rs:1134-1141` (`dynamic` prelude for `dynamic_url == false`)
- `web/src/scalar_region.rs:76-178` (`scalar::script`)
- `web/src/routes.rs:873-877` (`SearchParam` lowering)

### Trigger
A release build (`development = false`) eligible for split regions (`regions::eligible` and `regions::can_defer`: a router with a `render=request` route, a `render=build` route such as `"/"`, a `link` or `navigate` handler, and no resources/mutations/browser commands) where `"/"` reads `searchParam(top(nav), "q")` or `top(nav).url` in text or a `when` condition (without a stack `each` view):
1. **Scalar `Press` handler on `"/"`** (e.g., a counter button alongside `text searchParam(top(nav), "q")`, `text top(nav).url`, or `if searchParam(top(nav), "q") == "hi"`): opening `/?q=hi`.
2. **Dynamic cold fallback on `"/"`** (e.g., a `when` region toggling local state or a cold timer so `scalar::script` returns `Ok(None)` and `regions.rs:575` calls `dynamic(..., false)`): opening `/?q=a=b`, `/?q=a?b`, `/?utm=%ZZ&q=hi`, or `/?utm=1&q=hi`.

### Actual vs. Expected
- **Actual:**
  1. `needs_router` (`web/src/regions.rs:311`) only checks `url_inputs::reads` when `!stack_views.is_empty()`, and `uses_router_value` (`web/src/regions.rs:330-343`) exempts `LoadSlot(router)` followed by `Call(Top)`, keeping URL-reading routes on the cold split-region path.
  2. In `scalar::script` (`web/src/scalar_region.rs:91-178`), only bindings reading `written` slots and `PropId::Href` bindings (`line 141`) are checked for URL inputs. When `"/"` has a scalar `Press` handler, `scalar::script` emits a script updating only the handler's slot with no `location.search` or `routeURL`; `web/src/regions.rs:577` sees `script.is_some()` and skips generating a `routes/0.html` query shell, so `routes.json` serves `index.html` for `/?q=hi` and permanently displays the build-time baked `""` / `"/"` and omits `when`-guarded query content. (When `handlers.is_empty()` and `plan.query_params` is non-empty, `regions.rs:577-616` does emit a `routes/0.html` query shell, while stripping `<script>` from `index.html` when `plan.query_params.is_empty()`.)
  3. When `scalar::script` returns `Ok(None)`, `regions::dynamic(..., false)` (`web/src/regions.rs:1137-1141`) omits `routeURL(..., true)` and sets raw `routeEntry[2]=location.pathname+location.search;`. Evaluating `SearchParam` (`web/src/routes.rs:876`) on that raw string silently truncates `/?q=a=b` to `"a"` (`p.split('=')`) and `/?q=a?b` to `"a"` (`split('?')[1]`), exposes unknown external query parameters in `top(nav).url`, and throws an uncaught `URIError` in `decodeURIComponent` on malformed escapes in unknown external parameters such as `/?utm=%ZZ&q=hi` (crashing the initial turn with `CommitRefused`).
  4. Note on `fragment(top(nav))`: full stateful route sessions (`web/src/route-session.js:8`) intentionally leave visit slot `[5]` empty (`web/tests/routes/fragment-open.mjs:242`), unlike stateless URL shells (`web/src/routes.rs:810, 842`). Cold split-region documents match full stateful sessions for `fragment`, but diverge from them for `searchParam` and `top(nav).url`.
- **Expected:** Cold split-region documents must match full stateful route sessions (`ColdEntries::Full` / `web/src/route-session.js:98` and `web/src/route-url.js:8-39`): URL query/location reads on `render=build` routes must remain live even alongside scalar `Press` handlers, and `routeEntry[2]` must be canonicalized via `routeURL(location.pathname+location.search, true)` (filtering unknown external parameters, ignoring malformed external keys, and percent-encoding `=`/`?`).

### Verification and Siblings Checked
- **Verified by running:** Built release publications with `exact_static_web::build_with_cold_entries` (`CompareDeferred` vs. `Full`) on both triggers:
  - Scalar `Press` + `searchParam(top(nav), "q")` + `if searchParam(top(nav), "q") == "hi"`: `CompareDeferred` emitted no `routes/0.html`, no `routeURL`, no `location.search`, and omitted the `When` branch from `index.html`'s script, while `Full` emitted `routeURL` and the live `When` branch.
  - `When` toggling local state + `searchParam(top(nav), "q")` + `top(nav).url`: `CompareDeferred` emitted `const routeEntry=[0,"home","/","home",[],""];routeEntry[2]=location.pathname+location.search;` without `routeURL`. Running the emitted `SearchParam` expression in Bun returned `"a"` on `/?q=a=b`, `"a"` on `/?q=a?b`, and threw `URIError: URI error` on `/?utm=%ZZ&q=hi`.
- **Siblings checked:**
  - `web/src/regions.rs:1134-1136` (`dynamic_url == true`) and `web/src/scalar_region.rs:168-171` (`Href` URL prelude) both canonicalize via `routeURL(location.pathname+location.search,true)`, unlike `web/src/regions.rs:1137-1141`.
  - `web/src/native_route.rs:70` checks `url_inputs::reads(plan, binding.expr, false).is_some()` on all visible bindings before classifying a route as native/static.
  - `web/src/route-session.js:98` canonicalizes opening URLs via `routeURL(..., true)`.

### Suggested Fix and Regression Test
- In `web/src/scalar_region.rs`, detect any visible binding (not only `PropId::Href`) or included region (`subject`/`key`) where `url_inputs::reads(plan, code, false).is_some()` (when `!plan.query_params.is_empty()` or URL reads can vary), and return `Ok(None)` (or split a query shell for `"/"` even when `script.is_some()`).
- In `web/src/regions.rs:1134-1141`, whenever the cold document reads URL inputs (or `!plan.query_params.is_empty()`), emit the `routeURL(location.pathname+location.search, true)` prelude (with refusal handling) instead of assigning raw `location.pathname+location.search` to `routeEntry[2]`.
- Add cold-entry differential tests in `web/tests/cold-entries/` covering a `render=build` route with declared `searchParam(top(nav), "q")` + a separate scalar `Press` handler (and a `when` toggle), opening `/?q=a=b`, `/?q=a?b`, and `/?utm=%ZZ&q=hi` and asserting parity with `ColdEntries::Full`.

### Siblings checked

Checked regions.rs:1134-1136 (dynamic_url == true) and scalar_region.rs:168-171 (Href prelude), both of which call routeURL(..., true); native_route.rs:70, which checks url_inputs::reads on every visible binding; and route-session.js:8,98 (full stateful session), which calls routeURL(..., true) and intentionally leaves visit[5] (fragment) empty (web/tests/routes/fragment-open.mjs:242).
