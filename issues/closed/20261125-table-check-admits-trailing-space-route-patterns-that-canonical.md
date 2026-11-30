# Table::check admits trailing-space route patterns that canonical turns into permanently unmatchable routes

**Status:** Closed
**Systems:** exact-route table validation and URL canonicalization
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Rejected route patterns ending in ASCII whitespace or C0 controls (`c <= ' '`) in `valid_pattern` so `Table::check` reports `route-pattern`, with corpus check coverage for trailing-space patterns alongside allowed interior and percent-encoded spaces.
**Severity:** P2
**Related:** LLP 1184 (Asymmetric pairs)

Verification: verified by running.

At `9166f412`, `valid_pattern` (`route/src/table.rs:406-435`) allows ASCII space (`0x20`) via `c < ' '` (line 423) and checks `!segment.is_empty()` on raw segments before canonicalization, while `Table::check` (`route/src/table.rs:82-95`) canonicalizes `route.pattern` for shadow checking without verifying that canonicalization preserves the pattern's segment boundaries or trailing-slash-free form. Because `canonical` (`route/src/location.rs:16-23`) calls `clean` (`route/src/location.rs:81-87`), which executes `input.trim_matches(|c: char| c <= ' ')`, trailing spaces are stripped before path encoding.

**Trigger:** Declare a route with a trailing-space pattern such as `"/item/ "`, `"/ "`, or `"/item "` in a Contract `routes` block (parsed verbatim by `contract/syntax/src/routes.rs:26`, checked only via `table.check()` and `%XX`-only `escape_spelling()` in `contract/types/src/routes.rs:80-103`) or directly via `exact_route::Table::check()`, then call `table.path("dead", &[])` and pass the returned URL to `table.matches(&url)` or `exact_route::push`.

**Actual vs. expected:**
- Actual: `Table::check` returns `Ok(())` for `"/item/ "`, `"/ "`, and `"/item "`. For `"/item/ "`, `canonical("/item/ ")` yields `"/item/"` (segments `["item", ""]`). In `Table::match_pattern_index` (`route/src/table.rs:170-198`), line 173 skips matching whenever `path != "/" && path.ends_with('/')`, and no non-trailing-slash URL can have an empty final segment `""`. Thus `"/item/ "` is permanently unmatchable by any URL — including `"/item/ "`, `"/item/%20"`, and `"/item/"` — while `Table::path` (`route/src/table.rs:258-268`) emits `"/item/ "`, causing `push` to fail with `no route matches /item/`. Similarly, `"/ "` canonicalizes to `"/"` (silently matching `"/"` and rejecting `"/%20"` while `Table::path` emits `"/ "`), and `"/item "` canonicalizes to `"/item"` (silently matching `"/item"` and rejecting `"/item%20"` while `Table::path` emits `"/item "`).
- Expected: `route/src/table.rs:32-34, 150-152, 200-202` and `route/tests/corpus.rs:602-627` require trailing-slash patterns to be rejected with `route-pattern` and every statically accepted route formatted by `Table::path` to survive canonicalization and match back in `Table::matches` / `push`.

**Verification and siblings:** Verified by running a standalone Rust probe compiled against the workspace's prebuilt `exact_route` library:
- `table.check()` returned `Ok(())` for routes `"/item/ "` (`dead`) and `"/item "` (`trail`), and `Ok(())` for single-route `"/ "` (`home`).
- `table.path("dead", &[])` returned `Ok("/item/ ")`, `canonical("/item/ ")` returned `"/item/"`, `table.matches` returned `None` for `"/item/ "`, `"/item/%20"`, and `"/item/"`, and `push` returned `Some(Refusal { message: "no route matches /item/" })`.
- `table.path("trail", &[])` returned `Ok("/item ")`, `table.matches("/item")` matched `"trail"`, and `table.matches("/item%20")` returned `None`.
- `space_root.path("home", &[])` returned `Ok("/ ")`, `space_root.matches("/")` matched `"home"`, and `space_root.matches("/%20")` returned `None`.

Siblings checked: `location/src/model.rs:143-147, 196` (`exact-location::Routes::new`) restricts literal segments to `[a-z0-9-]+` and is unaffected (and `web/src/routes.rs:33-73` converts plans into `exact-location`, so Contract accepts patterns that web emission later refuses); `contract/types/src/routes.rs:31-103, 431-455` delegates validation to `exact_route::Table::check` and mirrors `Table::path`'s raw-segment expansion; `semantics/Contract/Route.lean:204-231, 289-337` transcribes `clean`, `canonical`, `matchPatternIndex`, and `path` identically and relies on `Table::check` (`Route.lean:13-15`).

**Fix and regression test:** Reject trailing ASCII whitespace (`pattern.ends_with(|c: char| c <= ' ')`, or any pattern where `normalized != "/" && normalized.ends_with('/')` or `segments(&normalized)` drops a trailing space) in `valid_pattern` (`route/src/table.rs:406-435`) so `Table::check` returns `route-pattern` (authors who want a literal trailing space can write `%20`, which survives `clean` and `escape_spelling`). Add `route-pattern` cases for `"/item/ "`, `"/ "`, and `"/item "` to `route/tests/corpus.json` and verify `table.check()` rejects them.

### Siblings checked

location/src/model.rs:143-147, 196 (exact-location::Routes::new), contract/types/src/routes.rs:31-103, 431-455 (declare, escape_spelling, expand_path), semantics/Contract/Route.lean:204-231, 289-337, web/src/routes.rs:33-73
