# DirectWrite shaping qualification trial (`LLP 1172.004` step 16)

Hostless qualification probe for Windows text shaping (`LLP 1172.004` E6, E13, step 16).
Carries no window, swap-chain, or GPU code (`LLP 1172.023.006` D7) so DirectWrite's
shaping contract can be tested ahead of a painted Windows host.

## What it tests

- **`DWRITE_SHAPING_TEXT_PROPERTIES` decoding:** reads `canBreakShapingAfter` from bit 2
  (`0x0004`, distinct from `isShapedAlone` bit 0 and `reserved1` bit 1) and checks
  UTF-16 to UTF-8 cluster mapping across LTR, RTL, combining marks, and non-BMP surrogate
  pairs.
- **E6 fallback discipline:** verifies that intra-run safe boundaries reuse runs while
  cross-run boundaries and edits without a safe-to-concatenate signal fall back to a
  full paragraph reshape.
- **Chrome corpus agreement:** feeds shaped run advances into `exact-textflow` and checks
  width-0 line starts against `textflow/tests/corpus/breaks.txt`.
- **Live DirectWrite path (`#[cfg(windows)]`):** initializes an isolated
  `IDWriteFactory5`, uses `IDWriteFactory6::GetSystemFontCollection` with
  `DWRITE_FONT_FAMILY_MODEL_TYPOGRAPHIC` (so variable families such as `Segoe UI Variable`
  expose `IDWriteFontFace5::HasVariations`), `IDWriteInMemoryFontFileLoader`,
  `IDWriteFontFallback`, explicit `IDWriteFontFace5` variation axes (`opsz`, `wght`), and
  `IDWriteTextAnalyzer` (`AnalyzeScript`, `AnalyzeBidi`, `AnalyzeLineBreakpoints`,
  `GetGlyphs`, `GetGlyphPlacements`).
- **Preliminary contract gate:** exits nonzero if any cluster invariant fails, any probe
  edit diverges from a fresh shape, or any Chrome line-break opportunity is missed. The
  complete step-16 painted-path timing and 200-string `LLP 1115` comparison remain in M3
  before retiring Parley.

## Windows 11 reading

Verified on Windows 11 (NT 10.0.26200, x64 MSVC):

- `IDWriteTextAnalyzer::GetGlyphs` emits `clusterMap` and `glyphIndices` in ascending
  logical order even for RTL runs (visual reversal happens later at draw time via
  `DWRITE_GLYPH_RUN::bidiLevel`).
- `IDWriteFactory6::GetSystemFontCollection` with `DWRITE_FONT_FAMILY_MODEL_TYPOGRAPHIC`
  is required for `Segoe UI Variable` to resolve as a variable face (`HasVariations() == true`)
  with explicit `opsz` and `wght` instancing; the legacy WWS collection falls back to
  static `Segoe UI`.
- Full recorded Chrome corpus (271 paragraphs, 17,220 opportunities across 18 corpora):
  0 missing, 5 extra (matching `exact-textflow`'s recorded baseline; 0 missing, 0 extra
  across the first 24 paragraphs / 2,858 opportunities), all invariants holding.
- Observed `canBreakShapingAfter` safe-cluster rates: Latin variable 93%, CJK 98%,
  emoji/surrogates 100%, Arabic 13%, Thai 3%, Devanagari 0% (correctly triggering
  paragraph fallback where cross-cluster or cross-run shaping context applies).

## Running

Run from `trials/directwrite-shaping` so `.cargo/config.toml` writes build outputs to
`target/directwrite-shaping/`.

Hostless contract and seeded-fault checks on any OS:

```sh
(cd trials/directwrite-shaping && cargo test --offline)
(cd trials/directwrite-shaping && cargo run --offline -- --max-paragraphs 12)
```

Cross-check the live `#[cfg(windows)]` DirectWrite bindings from macOS or Linux with Zig:

```sh
(cd trials/directwrite-shaping && \
  CRATE_CC_NO_DEFAULTS=1 CC_x86_64_pc_windows_gnu="zig cc -target x86_64-windows-gnu" \
  cargo check --offline --target x86_64-pc-windows-gnu --all-targets)
```

Live qualification on Windows (MSVC or GNU):

```sh
(cd trials/directwrite-shaping && cargo test)
(cd trials/directwrite-shaping && cargo run -- --json --max-paragraphs 24)
```
