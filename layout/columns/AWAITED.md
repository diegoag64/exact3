# Multi-column layout awaiting support

## Refused by name

The cutter refuses, before anything is published, content whose division
it does not implement (`UnsupportedFragmentation`, LLP 1186 §1). Counts in
the generated `columns` family, development and held-out (500 each):

| Refusal | Development | Held-out |
|---|---:|---:|
| a cloned box decoration across a column boundary | 28 | 37 |
| a float across a column boundary | 27 | 16 |
| a nested multi-column container across a column boundary | 7 | 10 |
| a nested multi-column container in a balanced row | 26 | 22 |
| side-by-side flex or grid items across a column boundary | 38 | 29 |

The pinned browser divides each: a float and a nested container across
the column end, the items of a side-by-side row in parallel flows that
resume independently, and a cloned box with its decorations on every
piece. Thirteen controls are awaited by their refusal key
(`controls/columns.rs`): two placed floats, three composed nested
containers and eight side-by-side rows.

Never generated, refused by name: the multi-column container's own text;
an absolute box at its static position past the first column of a single
row; boxes nested deeper than 64 below the content; a balanced row that
has not fitted after 64 heights.

## Differing, by cause

Development differs in 25 documents, each reduced by the pinned browser
to one minimal document in `layout/corpus/data/columns/development-clusters.tsv`
(its control: the document, the browser's frames and the engine's). Held-out
differs in 36. Every one is in a class the solver implements:

- **Which line break the browser takes, and when balancing grows past it**
  (orphans and widows, `break-inside: avoid` on a paragraph, a paragraph
  that crosses a column end at line height): 14372, 14347, 14472, 14242,
  14217, 14302, 14112, 14077, 14309, 14493. Balancing grows past a broken
  break-avoidance rule and not past a line rule, which matches the balanced
  controls; these documents show the browser growing past a line rule in
  some rows and taking a different violating break in others.
- **Floats beside a break or under right-to-left placement** (a float the
  break leaves in the column, in-flow content beside it): 14298, 14468,
  14484, 14228, 14178, 14054, 14249.
- **The scrolling width of a fragmented container** (the last column's
  stride, a zero-height container, a forced break before an empty column):
  14438, 14188, 14358, 14199.
- **Zero-height containers and their rows** (a 1 px column against a box
  that does not fit, a spanner in a zero-height container, a scroller whose
  only content is positioned, a nested one-column container in a scroller):
  14223, 14108, 14373, 14134.

## Source lines over the ceiling

Counted on the final tree (`cargo test -p exact-governs --test pieces
every_fresh_piece_is_under_its_ceiling -- --ignored --nocapture`), with no
grow pair for this work:

| Piece | Lines | Ceiling |
|---|---:|---:|
| layout/columns | 1,921 | 408 |

The columns piece cuts at any depth, balances one charged cut a step,
records the band each column read and refuses what it cannot divide. The
lines this work adds to `layout/api` (the column style, the record and its
table), `layout/block` (column content, the line-record readers, the
inline entry) and `layout/corpus` (the family, its controls and readers)
are counted in those pieces' rows, which already exceed their ceilings on
`main`.

## Bytes a tree without columns pays

Release link maps (`layout/block/tests/paid_by_use.rs`): the block-only
example links 2,992 bytes more code and 72 bytes more data than on `main`
(630,487 against 627,495): block flow's column-content metrics and
percentage basis, the write-time eviction check, the column dispatch on a
cache miss, and the inline phase behind a trait object. Counted work on a
cold, cached and edited layout of a 100- and an 800-box column-free tree
is identical to `main`'s. Each `BoxStyle` holds one pointer more (872
bytes against 864), empty for a box with no column property; each
`TextStyle` holds `orphans` and `widows` (80 bytes against 72): they
inherit, and an inherited value read at cut time instead of carried in the
inherited style would let an ancestor's change leave a cached answer
stale.
