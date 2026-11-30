# PropId::Href omits URL scheme validation in live JS and SVG projection, allowing javascript: XSS

**Status:** Closed
**Systems:** exact-static-web (props, routes, route-href, scalar_region, projection)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Added Printer::Href with build-time href_url validation across static HTML, static SVG, and live literal hrefs and runtime validation in $href, routeHref, and fragment_href, rejecting control characters and schemes outside http, https, mailto, and tel.
**Severity:** P1
**Related:** LLP 1184 (Trust boundaries)

Verification: verified by running.

At `9166f412`, `PropId::Href` emits arbitrary non-`/` URL schemes without validation across all live JavaScript paths and static SVG projection, enabling `javascript:` XSS:

- `web/src/props.rs:121, 278`: `P::Href => Attribute("href", Printer::String, Target::Link)` where `Target::Link` allows `a`, `use`, and `image`.
- **Live routed JS** (`web/src/props.rs:385-406`, `web/src/route-href.js:1`, `web/src/routes.rs:381-383`): string literals not starting with `/` (such as inside a non-initial `if` arm) are quoted verbatim (`href:"javascript:alert(1)"`), and dynamic expressions emit `href:routeHref({value})`. Both `routeHref` (`web/src/route-href.js:1`) and its fragment-aware wrapper (`web/src/routes.rs:383`) return any input not starting with `/` (or starting with `//`) unchanged—including `"javascript:alert(1)"`, leading-whitespace variants (`"  javascript:alert(1)"`), `"javascript:alert(1)#x"`, and `"data:..."`.
- **Live non-routed JS** (`web/src/props.rs:407-452`): because `P::Href` uses `Printer::String`, `expression()` emits raw `href:{value}` directly into `row.attrs`, which `patch` (`web/src/resource.js:10`, `web/src/mutation-dom.js:1`) writes via `node.setAttribute('href', value)`.
- **Deferred scalar regions** (`web/src/scalar_region.rs:174`): emits `r.querySelector('[data-k="n..."]').setAttribute('href',routeHref({value}))` directly from URL inputs such as `searchParam(top(nav), "next")`.
- **Static SVG `<use href>`** (`web/src/projection.rs:720`, `web/src/props.rs:309-352`): static SVG `PropId::Href` skips the `namespace == nodes::HTML` arm in `projection.rs:720` and falls through to `props::attribute`, which only validates schemes when `printer == Printer::Image` (`props.rs:341-343`), writing `<use href="javascript:alert(1)">` verbatim. (Note: for static HTML `<a href>` at `projection.rs:720-744`, `routes::href` at `web/src/routes.rs:111-123` routes non-`/` strings through `exact_route::canonical` at `route/src/location.rs:16-23`, which prepends `/` and causes `projection.rs:731-739` to refuse `"javascript:alert(1)"` as `Unreachable link /javascript:alert(1)`, though `"//..."` still passes.)
- **Click execution** (`web/src/route-links.js:3, 8`): on a routed page, clicking `<a href="javascript:alert(1)">` bypasses the `navigate` listener (`!event.canIntercept` and `url.origin !== location.origin`) without calling `event.preventDefault()`, so the browser executes the `javascript:` payload in the document's origin.

### Reachable trigger
Any web app binding `href` on a `link` to untrusted or dynamic data—e.g., a network `resource` field (`link href=item.url`), a URL query parameter (`link href=searchParam(top(nav), "next")`, yielding reflected DOM XSS via `/?next=javascript:alert(1)`), or text input state (`link href=url`)—that evaluates to `"javascript:alert(1)"`, followed by clicking the link.

### Actual vs. expected behavior
- **Actual:** Unsafe schemes (`javascript:`, `data:`, etc.) and control-character URLs are emitted directly into `href` attributes in live routed JS, live non-routed JS, deferred scalar regions, and static SVG `<use>`, executing attacker-controlled script in the page origin on click.
- **Expected:** `PropId::Href` should enforce a URL scheme allowlist (such as `http`, `https`, `mailto`, `tel`, or relative/fragment URLs without control characters, stripping surrounding ASCII whitespace before checking) at build time for literals and at runtime for dynamic values—consistent with sibling URL sinks in the same crate: `image_url` / `$image` (`web/src/props.rs:457-473, 1068-1073`, tested in `web/src/nodes_tests.rs:555-576`) and markdown links (`web/src/markup.rs:171-175`).

### Verification and sibling sweep
Verified by running `target/debug/exact --static-web build` (whose relevant `web/src/{props,projection,routes,route-href.js,scalar_region}` code matches `9166f412`) on temporary `/tmp` apps (subsequently deleted):
1. A routed app with `input`-bound `link href=url`, `link href=searchParam(top(nav), "next")`, and conditional `link href="javascript:alert(1)"` compiled cleanly and emitted `href:routeHref(s1)`, `href:routeHref(...)`, and `href:"javascript:alert(1)"` with `function routeHrefBase(raw){return raw.startsWith('/')&&!raw.startsWith('//')?routeURL(raw).url:raw;}`.
2. A non-routed `resource` app with `link href=item.url` and `image item.img` compiled cleanly and emitted unguarded `href:v[1]` directly beside guarded `src:$image(v[2])`.
3. A deferred scalar-region app with `link href=searchParam(top(nav), "next")` compiled cleanly and emitted `r.querySelector('[data-k="n4"]').setAttribute('href',routeHref(...))`.
4. A static SVG app with `use href="javascript:alert(1)"` compiled cleanly and emitted `<use href="javascript:alert(1)"></use>`.
5. Confirmed with `bun -e` that `routeHref` returns `"javascript:alert(1)"`, `"  javascript:alert(1)"`, `"javascript:alert(1)#x"`, and `"data:text/html,<script>alert(1)</script>"` verbatim.
6. Confirmed static HTML `link href="javascript:alert(1)"` is refused as `Unreachable link /javascript:alert(1)` due to `exact_route::canonical`, whereas `link href="//evil.example/x"` is emitted verbatim.

Siblings checked:
- `web/src/props.rs:457-473, 1068-1073` (`image_url` / `$image`): already validates `http|https` or relative URLs and rejects control characters at build time and runtime.
- `web/src/markup.rs:171-175`: markdown links already restrict schemes to `http | https | mailto | tel`.
- `web/src/head.rs:158-163`: only collects origin-relative paths starting with `/` (not `//`).
- `scene/src/native_navigation.rs:11-25` and `apple/swift/Href.swift:15-22`: Apple host requires a syntactic scheme and delegates external URLs to `UIApplication.shared.open(url)` (OS URL dispatch rather than browser script execution, though it also applies no scheme allowlist).

### Suggested fix and regression test
Introduce a dedicated `Printer::Href` (or shared `href_url` / `$href` validator analogous to `image_url` / `$image` in `web/src/props.rs`) that rejects control characters and permits only relative/fragment URLs or allowlisted schemes (`http`, `https`, `mailto`, `tel`; trimmed case-insensitively), apply it at build time to all static and literal `PropId::Href` values (`props::attribute`, `props::expression`, and `projection.rs`), and enforce the runtime check inside `routeHref` (`web/src/route-href.js`, `web/src/routes.rs:383`) as well as non-routed dynamic `href` expressions (`web/src/props.rs:441-452`). Add Rust unit tests in `web/src/nodes_tests.rs` and `web/src/routes_tests.rs` (plus a JS runtime test) verifying that `javascript:`, mixed-case/whitespace-padded `  JaVaScRiPt:`, `data:`, `vbscript:`, and control-character `href` values are refused across static, live routed, live non-routed, and scalar-region paths while valid `/path`, `#frag`, `https://`, `mailto:`, and `tel:` links remain accepted.

### Siblings checked

Checked image_url/$image (web/src/props.rs:457-473,1068-1073, enforces http|https/relative + no control chars), markdown links (web/src/markup.rs:171-175, allowlists http|https|mailto|tel), head cold-document link discovery (web/src/head.rs:158-163, origin-relative only), and Apple host href handling (scene/src/native_navigation.rs:11-25 and apple/swift/Href.swift:15-22, native UIApplication.open dispatch rather than browser script execution).
