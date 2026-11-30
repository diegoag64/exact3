# Unescaped '<' in inline <script> (markup.rs:78) and <style> (viewport_pointer.rs:56,61) allows HTML raw-text breakout

**Status:** Closed
**Systems:** exact-static-web (markup, resource, viewport_pointer, styles, output)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Escaped `<` as `\u003c` in live markdown attribute JSON serialization and as `\3c ` in viewport-pointer CSS rules and quoted font-family stacks emitted into inline `<style>`.
**Severity:** P1
**Related:** LLP 1184 (Numeric narrowing, Unicode slicing and escaping)

Verification: verified by running.

### Location
At `9166f412`:
1. Inline `<script>` breakout: `web/src/markup.rs:75-79` and `web/src/markup.rs:171-190`, called from `web/src/resource.rs:833-835`.
2. Inline `<style>` breakout: `web/src/viewport_pointer.rs:56`, `web/src/viewport_pointer.rs:61`, `web/src/viewport_pointer.rs:278-287`, and `web/src/styles.rs:455`, embedded via `web/src/lib.rs:993`, `web/src/lib.rs:999`, `web/src/lib.rs:1025`, `web/src/lib.rs:1036`, and `web/src/output.rs:60`.

### Trigger
1. A live page lowered through `web/src/resource.rs:833-835` containing a `text markup="markdown"` node with a link whose URL contains `</script>`, for example:
   `text markup="markdown" "[read](https://example.com/?q=</script><script>alert(1)</script>)"`
   The markdown scanner (`markdown/src/inline.rs:478-494`) accepts balanced parentheses and angle brackets inside inline link destinations, and `url::Url::parse("https://markup.invalid/").and_then(|base| base.join(&href))` (`web/src/markup.rs:173-175`) accepts `<` and `>` in paths, queries, and fragments for `http`/`https`/`mailto`/`tel`. `markup.rs:182` discards the normalized `Url` and stores raw `href.trim()` in `node.attrs`, which `Node::row` (`web/src/markup.rs:78`) serializes with `serde_json::to_string(&self.attrs).unwrap()` without escaping `<`.
2. A page with an `exactViewport()` resource whose `font-family` binding switches on `viewport.pointer` and includes a quoted family name containing `</style>` (without `;`), for example:
   `font-family=(vp.pointer == "coarse" ? "'</style><script>alert(1)</script>'" : "serif")`
   `styles::stack` (`web/src/styles.rs:455`) escapes only `\` and `"`, and `Sheet::style_rules` (`web/src/viewport_pointer.rs:56, 61`) writes the declaration directly into `self.css`, which `web/src/lib.rs:993, 999, 1025, 1036` and `web/src/output.rs:60` place inside `<style>...</style>`.

### Actual vs. Expected
- **Actual:**
  1. The emitted inline `<script>` contains literal `attrs:{"href":"https://example.com/?q=</script><script>alert(1)</script>","rel":"external noopener","target":"_blank"}`, terminating the `<script>` raw-text element early and parsing the remainder as HTML/script.
  2. The emitted inline `<style>` contains literal `@media (pointer: coarse){[data-exact-pointer="0"]{font-family:"</style><script>alert(1)</script>"!important}}`, terminating the `<style>` raw-text element early and injecting HTML/script.
- **Expected:** Under the HTML raw-text element parsing rules for `<script>` and `<style>` and matching exact3's own sibling emitters, every JSON literal emitted inside `<script>` must escape `<` as `\u003c` (and `markup.rs` should also store or serialize safe URLs without raw `<`), and every CSS declaration emitted inside `<style>` must escape `<` as `\3c `.

### Verification and Siblings Checked
- **Verified by running:** Built both trigger apps with `exact_static_web` (via `cargo test -q -p exact-static-web --test cold-entries route_loading_publication`) in release mode and inspected the emitted `index.html`:
  - Markup case: cold HTML escaped `&lt;/script&gt;` via `projection::escape`, whereas the inline `<script>` contained literal `</script><script>alert(1)</script>` in `attrs`.
  - Pointer `font-family` case: `<style>` contained literal `font-family:"</style><script>alert(1)</script>"!important`.
- **Siblings checked:**
  - Other `<script>` JSON serializers (`web/src/resource.rs:13`, `web/src/lowering.rs:42`, `web/src/shapes.rs:391-395`, `web/src/mutation.rs:794-806`, `web/src/regions.rs:978, 1019-1021, 1139`, `web/src/routes.rs:627`, `web/src/window_mode.rs:241-242`) escape `<` as `\u003c`; remaining `serde_json::to_string` calls (`web/src/regions.rs:443, 500`, `web/src/clock.rs:54`, `web/src/routes.rs:1277`) serialize only identifiers, hashed chunk paths, or integers.
  - Sibling `<style>` emitters: `web/src/mode.rs:450` escapes `<` via `value.replace('<', "\\3c ")` (and mode axis/value names are Forma identifiers); `web/src/route_split.rs:101-139` emits only finite numbers. Tested other `Printer::Text` style properties (`grid-template-columns` line names and SVG `fill="url(#...)"`) under `viewport.pointer` and confirmed both reject `</style>` at compile time.

### Suggested Fix and Regression Test
- In `web/src/markup.rs:78`, escape `<`: `serde_json::to_string(&self.attrs).unwrap().replace('<', "\\u003c")` (or serialize via a shared JSON-for-script helper), and consider using the normalized `Url` string (or preserving relative paths while percent-encoding `<`/`>`).
- In `web/src/viewport_pointer.rs:56, 61` (and/or `web/src/styles.rs:455`), escape `<` as `\3c ` before emitting CSS into `<style>`, matching `web/src/mode.rs:450`.
- Add unit/publication tests asserting that a live markdown link containing `</script>` and a `viewport.pointer`-switched `font-family` containing `</style>` produce no unescaped `</script>` inside `<script>` and no unescaped `</style>` inside `<style>`.

### Siblings checked

Checked all other inline <script> JSON serializers (resource.rs:13, lowering.rs:42, shapes.rs:391-395, mutation.rs:794-806, regions.rs:443,500,978,1019-1021,1139, routes.rs:627,1277, clock.rs:54, window_mode.rs:241-242) and inline <style> emitters (mode.rs:450, route_split.rs:101-139, styles.rs Printer::Text properties including grid-template-columns and SVG Paint url()). All other <script>/<style> sinks carrying arbitrary authored text already escape '<' or reject it at compile time.
