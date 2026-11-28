# Recorder-to-painter Canvas pixels

Run both the development and release gallery on macOS with Metal and Bun.

`cargo test --manifest-path canvas-painter/checks/Cargo.toml --test canvas_browser -- --include-ignored --nocapture --test-threads=1`

Add `--release` after `test` for the release run. The browser probe checks
only the browser executable and the version in `capture.mjs`; the harness is
imported after it, so an error in the harness fails the run. Set `CHROME` if
that build is not at the default location. An absent build leaves the hourly
job unqualified.

`programs.mjs` generates the calls and imports every painting case from the
recorder's case file. A call to `flush()` in a program ends one callback; the
lists between are one batch, translated against one context and drawn onto
one canvas. Canvas 2D reads a 64 × 64 bitmap at DPR 1. The gallery is sRGB
except for explicitly Display P3 recorder cases.

The rule lives in `compare.rs`. A pixel whose isolated browser coverage is 0
or 255 and that touches no partial pixel must match exactly; edges of a draw
that a later opaque draw, clear or copy fully covers no longer count. A
partial pixel or its neighbour may differ by the browser's own sub-scanline
error. Each draw is also drawn alone as opaque black, the real draw
(`drawImage` and `putImageData` with their own alpha): with its clip at the
bitmap's scale, and its shape alone against the browser's drawn at four
times the scale and averaged down, by pixel and by signed area. A shadowed
draw is also drawn with its shadow, both opaque black, and compared where
its shape leaves the shadow uncovered: unblurred by the same rule, blurred
within `SHADOW_DELTA`. A shadow never changes how a bitmap pixel is classed,
so its edges there are exact where no shape's are partial. `putImageData`
has no geometry to resolve: its pixels alone are compared exactly, and
uploaded alpha never marks a pixel partial. A `drawImage`'s shape at the
finer scale is the same draw from an opaque source of the image's size, so
its destination geometry is checked apart from its texels and sampling; an
image drawn without smoothing has unantialiased edges the browser decides at
the scale it draws, so that reference is taken at the bitmap's scale. Sampled
colour is judged by the bitmap against the browser's own pixels.

The gallery's images are `tile`, 2 x 2 with its first pixel opaque black,
`photo`, 4 x 4 colours with one translucent texel (`PHOTO` in `capture.mjs`),
and `pair`, 2 x 2 opaque black and white, whose texels share an alpha.
A program marked `whole` draws integer rectangles source-over only, so no
draw has a partial pixel; it is compared as a bitmap alone.

After the ledger, each seeded painter (`defects.rs`) rewrites the records or
the paint list of every case it touches; it must turn a matched case to
`differs`, fail a comparison that passed, or take a case noted `one-step`
past one step. Five are wrong in exactly what a comparison rule admits: an
alpha step on translucent shadow edges, a shadow half a pixel off, nearest
sampling of `pair`, an image one unit off and a put one column off. The translucent grid's distance
from the browser, by layers, is printed.

The first 16 programs are calibration seeds: each body must come out
`matched` and its seed, a deliberately wrong rendering, `differs`.

Ledger columns are case, status, interior over/max, edge over/max, signed
area/allowance of a failing shape, worst pixel x,y/delta, a digest of the
ordered differences, where the verdict was reached and a note: `one-step`
when every difference is one step, `edges` when only the bitmap's edge
pixels differ, by less than half a pixel's coverage, and every shape matches the finer browser rendering; `sliver` when every shape matches the finer rendering, edges are in the band and only pixels the browser decided wholly differ, by at most 32 steps (a sliver its four sub-scanlines dropped or filled).
Unsupported rows name the refused operation. Set
`EXACT_PAINTER_LEDGER=candidate` to write a candidate to `target/`: it is
refused, and nothing written, when it loses a matched case or a seeded
painter survives. It still fails on drift; inspect the changes before
replacing the checked-in ledger.

`dash-ends.mjs` reads where the pinned browser ends a dash: by area, by its
own containment test to a thousandth of a unit, and pixel by pixel at a
closed seam. `--fixture` writes `canvas-painter/src/dash_ends.tsv`, which the
adapter's measure is held to (`a_dash_ends_where_the_pinned_browser_ends_it`).
