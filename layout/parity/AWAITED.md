# Generated layout parity awaiting support

The full replay compares the case names in `ledger.tsv` with the case names
that match. New matches require a refresh. Run `EXACT_LAYOUT_PARITY_REFRESH=1
cargo test --release -p exact-layout-parity --test parity recorded_geometry_full
-- --exact` to update the ledger after an intended change. A lost match is
refused by name before the refresh writes the ledger.

## Reference dispute

- Descendant border origin. Both modes of random seed `00000055`, turns 26 and 27, first differ at node 1's padding-origin right endpoint. Reduce to a 5.5 px wide absolute block at x = 0 with 4 px left padding, 5 px top padding and no border. Its absolute text child starts at x = 24, y = 25 relative to the padding origin, has width 68% of 9.5 px and a 3 px left border, and contains `10:42` on a 19.2 px line. Five 9.6 px advances reach 48 px from the child's padding origin. The kernel publishes 24 + 48 = 72 px. CSS Overflow 3 §2.2 includes the translated scrollable overflow of boxes for which the block is the containing block, so the endpoint is 24 + 3 + 48 = 75 px. The fragment reaches 75.015625 px after quantization. Chrome with 12 px Ahem and −2.4 px letter spacing measures 48.015625 px of text and reports a scroll width of 75 px. A reference that includes the child's 3 px border in translation closes the discrepancy.

## Recording units

A recorded value off the 1/64 px layout-unit grid cannot have come from the
pinned browser's layout; it is the recording engine's binary32 arithmetic.
The ledger compares each field by equality (in binary32, as the browser's
values are). A compared field whose recorded value is off the grid and whose
solver value is the grid value nearest it (within half a unit) is a unit
field; the farther grid neighbour, and two values both on the grid, differ,
even where the source assertion's tolerance accepts them (the difference
says so). A case whose compared fields are all equal or unit, with every
edge recorded, is `unit`, a class counted apart from `matched` with its own
floor: a unit case stays unit or becomes matched. A unit field beside an
unrecorded edge leaves the case `partial`. A generated world is judged over
all its turns (differs, then unsupported, then partial, then unit). For
example, `panes/00000584` turn 31 resolves a 66% child of a 4 px padding box
to 2.64 px; its right edge is 6.64 px in the reference and 6.625 px in the
solver, the farther grid neighbour of 6.64 (6.640625 is nearer), so the
field differs.

The recorded grid text overflow case uses a kernel content width of 100 px inside a 200 px scroll container. The browser scroll area includes the scrollport, so the fragment's scroll geometry reports 200 px. The source assertion and the browser scroll area describe different fields.

## Attribution by the pinned browser

A departure requires agreement with the solver on every comparable field and a distinguishable difference from the recording at the disputed field. A solver row agrees with the recording throughout and disagrees with the solver. In a neither row each side has a measured disagreement. An unattributable first field can still accompany a measurable disagreement elsewhere on the page.

| First differing turn | Rows |
|---|---:|
| `departs` | 1630 |
| `neither` | 523 |
| `unattributable` | 543 |

Of 2696 generated rows, 2670 contain a measured disagreement with the recording.

| Why the first field is unattributable | Rows |
|---|---:|
| a box with no client rectangle, whose position the page does not read | 9 |
| an overflow origin, which the page does not read | 42 |
| both values of the differing scroll size fall in the browser's whole-pixel window | 490 |
| the differing scroll sizes cannot be distinguished at the box offset | 2 |

Each world contributes one row per generator mode that departs. The 854 departing worlds include 249 with a first difference of at least 1 px.

The first difference is at most 1/64 px in 1100 departure rows, over 1/64 and under 1 px in 89, 1 to under 4 px in 125, 4 to under 16 px in 88, and at least 16 px in 228. In 484 rows every measured disagreement is at most 1/64 px. In 353 a first difference that small accompanies another measured disagreement of at least 16 px. In 205 unattributable rows the solver agrees throughout and another measured field differs from the recording by at least 16 px.

Of the departure rows, 1392 use modelled advances for visible text and 1317 change class when the advance changes from 0.6em to 1em. The recording engine makes columns only for views and text and lays out text as a leaf regardless of its flex properties. The first differing node is text in 272 departure rows (247 with flex properties, including 169 with `display:flex`), a block scroll view declaring columns in 20, and another block excluded from columns in 0.

The pinned browser’s element scroll getters round the extent itself to a whole pixel. Attribution also compares the two candidates’ snapped sizes at the box’s location. With fractional local offset plus leading border f and positive extent s, the snapped size is max(1, round(f + s) − round(f)). A zero extent snaps to zero. A scroll field must distinguish the candidates under both readings. With no measured offset, a difference under one pixel is unattributable.

In `random/00000118/geometry`, turn 0, the root is at y = 34.5 px. The getter reports 571 px. The recording’s 571.5 px and the solver’s 571.484375 px both snap to 571 px there. The disputed field is unattributable. In a control at the same local offset, an authored 571.5 px extent returns 572 from the getter and snaps to 571. An authored 0.25 px extent returns zero and snaps to one.

`attribution.tsv` gives the disputed reading and the fractional padding-box offset used for each located scroll field. The text control names every visible node measured at the modelled 0.6em advance. It gives the class and whether the disputed reading changes when those nodes use the pinned font’s full 1em advance. Both observations use the same 1.2em line height. A dash means the page has no visible text using the model.

Each generated in-flow root is the root of a 320 × 480 offer. Its own
margins place it, its insets do not move it, and its position contains
absolute descendants without a nearer positioned ancestor. The browser
viewport supplies the offer. The generated root is the sole child of the
page body and its own scroll dimensions are read directly. Replay uses a
containing rectangle for an absolutely positioned root. Browser fixtures
that authored a flex child of a page body keep that body in replay.

Generated pages use the 320 × 480 viewport. Recorded host fixtures with an 800 × 600 offer use that viewport. A request with a mismatched offer returns the measuring error to the caller, and the next fixture can use the same browser session.

The hourly check compares the document's root sizes and placement and
definite absolute insets against a reconstruction from the generated input.
It checks every differing and departing turn, and 300 matched turns across
the generated formatting contexts. It also compares the generated input
nodes with the snapshots in `attribution-inputs.tsv`. The hourly check redraws every stored page. The blocking check redraws every 97th page, checks both captures' measuring-script digests, refuses
duplicate case identifiers and checks departure membership in both directions.

The 15 differing fixtures have their first disputed field in `fixture-attribution.tsv`. Thirteen have a measured fragment or line discrepancy. Two lack a browser measurement of the same field. In the auto-height percentage fixture the getter agrees at 59 px and the solver places the line at 0 px where the browser places it at −1 px.

### First measured solver difference

The starting 823 cases comprised 817 neither rows and six solver rows. Each row groups the first browser–solver disagreement by the context that places the box and the field it affects. The three size columns count absolute differences in CSS pixels. One generated turn can expose several independent errors. A group identifies where to reduce a control.

| Formatting context | Field | Rows | <1 px | 1–<10 px | ≥10 px | Representative (turn) |
|---|---|---:|---:|---:|---:|---|
| flex child | y | 181 | 80 | 71 | 30 | `multicol/0000002b/baseline` (26) |
| flex child | content-height | 130 | 18 | 39 | 73 | `multicol/000000fe/geometry` (28) |
| flex child | content-width | 84 | 0 | 27 | 57 | `multicol/00000067/baseline` (0) |
| positioned | height | 56 | 3 | 9 | 44 | `multicol/00000004/baseline` (0) |
| positioned | content-height | 48 | 3 | 20 | 25 | `multicol/0000003a/baseline` (0) |
| flex child | height | 37 | 13 | 12 | 12 | `multicol/00000048/baseline` (23) |
| root | height | 37 | 1 | 9 | 27 | `multicol/0000002f/baseline` (12) |
| positioned | content-width | 34 | 0 | 8 | 26 | `multicol/00000050/baseline` (7) |
| column flow | content-height | 26 | 1 | 1 | 24 | `multicol/00000089/baseline` (25) |
| column flow | height | 26 | 3 | 7 | 16 | `multicol/00000006/baseline` (1) |
| root | content-width | 25 | 0 | 5 | 20 | `multicol/0000005c/baseline` (21) |
| flex child | width | 20 | 20 | 0 | 0 | `multicol/000000aa/baseline` (13) |
| column flow | x | 19 | 0 | 0 | 19 | `multicol/0000004f/baseline` (1) |
| root | content-height | 18 | 4 | 7 | 7 | `multicol/00000013/baseline` (9) |
| block child | content-height | 14 | 1 | 3 | 10 | `multicol/0000013a/baseline` (0) |
| column flow | content-width | 14 | 0 | 4 | 10 | `multicol/00000008/baseline` (20) |
| positioned | y | 14 | 1 | 2 | 11 | `multicol/000000ad/baseline` (30) |
| block child | content-width | 12 | 0 | 4 | 8 | `multicol/00000027/baseline` (7) |
| block child | height | 11 | 5 | 0 | 6 | `multicol/00000030/baseline` (8) |
| column flow | y | 6 | 0 | 0 | 6 | `multicol/00000057/baseline` (12) |
| block child | x | 4 | 0 | 0 | 4 | `multicol/00000118/baseline` (12) |
| positioned | width | 4 | 4 | 0 | 0 | `multicol/00000026/baseline` (9) |
| positioned | x | 2 | 2 | 0 | 0 | `multicol/0000015f/baseline` (5) |
| flex child | x | 1 | 1 | 0 | 0 | `panes/000001ca/geometry` (0) |

### Remaining first differences

Of the original 823 cases, 508 are neither, 244 are departs, 65 are unattributable, 4 are recording, 2 are unsupported. The middle column follows their names. The last column groups the current first browser–solver differences.

| Starting context | Field | Original | Still differs on the measured turn | Current first field in this group |
|---|---|---:|---:|---:|
| flex child | y | 181 | 55 | 50 |
| flex child | content-height | 130 | 87 | 95 |
| flex child | content-width | 84 | 51 | 44 |
| positioned | height | 56 | 45 | 52 |
| positioned | content-height | 48 | 28 | 26 |
| flex child | height | 37 | 24 | 27 |
| root | height | 37 | 25 | 25 |
| positioned | content-width | 34 | 20 | 19 |
| column flow | content-height | 26 | 25 | 26 |
| column flow | height | 26 | 20 | 21 |
| root | content-width | 25 | 19 | 15 |
| flex child | width | 20 | 19 | 23 |
| column flow | x | 19 | 15 | 17 |
| root | content-height | 18 | 9 | 10 |
| block child | content-height | 14 | 14 | 18 |
| column flow | content-width | 14 | 10 | 8 |
| positioned | y | 14 | 10 | 11 |
| block child | content-width | 12 | 10 | 8 |
| block child | height | 11 | 7 | 6 |
| column flow | y | 6 | 4 | 2 |
| block child | x | 4 | 4 | 4 |
| positioned | width | 4 | 4 | 6 |
| positioned | x | 2 | 2 | 6 |
| flex child | x | 1 | 1 | 4 |

The attribution contains no case where the browser agrees with every recording field and disagrees with the solver.

### Solver rows

Coordinates and extents are in CSS pixels. The turn identifies the measured field. The pinned browser and solver both give the root of multicol/000000ae a 163.5 px scrollport on turn 14.

| Baseline row and turn | Geometry row and turn | Browser observation and solver result |
|---|---|---|
| `multicol/00000122/baseline` (1) | `multicol/00000122/geometry` (1) | The forced break keeps the adjoining start margin. Nodes 15 and 19 start at y = 27.5 in both. Both give the root a scroll width of 484. |
| `multicol/00000174/baseline` (1) | `multicol/00000174/geometry` (1) | A resumed empty box occupies the intervening column. Nodes 10 and 13 start at x = 221.671875 in the third column in both. |
| `multicol/000001e6/baseline` (8) | `multicol/000001e6/geometry` (8) | The empty row contributes zero to the root’s height above its padding. |

A definite-height overflow column contributes its full anonymous track to scrollable overflow. The browser and solver give the root scroll widths of 484 px on multicol/00000122 turn 1 and 644 px on random/0000002d turn 15. On random/00000040 turn 10 the growable flex item contributes its preferred width of 7.5 px within its 43 px maximum. Both give the root a scroll width of 364 px.

The 18 scale-one flex baseline controls span 10 to 20 px, with normal or negative leading. Restoring fractional ascent and descent changes 14. Font sizes below 3.75 px and additional device scales await a separate browser measurement. Controls for an anonymous flex paragraph keep its owner’s alignment with an unbound line limit. Column controls isolate empty boxes’ overflow, forced margins, continued empty boxes and a positioned descendant’s contribution to the row height. Each control compares the same browser field as the reduced case.

## Fragmentation and host observations

- A direct absolute child of a relative block in a single row uses the cut containing its offset. A plain rectangle may continue across column ends. A direct, empty positioned box uses the stored cut origins. A nested box or positioned subtree at or beyond the next cut needs a separate static-position calculation. The aligned browser fixtures compare each piece and the rounded padding-edge scroll getters. A spanner retains block-end padding at zero, one, ten and thirty pixels of following content. At a 0.4 px offset the 10.4 px extent reads 10 through the getter.
- A directly nested empty column container with independent dimensions can divide. A populated one can move whole when the break rules keep it together. An inner row that rebalances against the outer track needs a new inner layout. The two 79 px nested controls in opposite directions retain this refusal.
- A shared cut divides parallel empty item boxes. Text, independent forced breaks or other content requiring parallel continuations retain their named refusal. Thirteen recorded relation fixtures compare their source’s observed corners and state which edges are absent.
- Host offers use a measured leaf. Rectangular clips, in-flow groups, positioned stacking levels and activated top-layer boxes have browser hit stacks. The 23 recorded paint cases agree on hit order and contribute zero frame edges. The 44 generated trees contribute 3,520 complete hit stacks over a regular grid. Nineteen of 38 host-block records match and the other 19 lack edges or scroll extents. All four top-layer records have partial geometry.

## Balanced lines with equal squared slack

The `fit-predicate-modes` controls (`layout/corpus/src/controls/every_solver.rs`) balance five 20 px words at 10 px Ahem into three lines in a 50 px offer, at two units over, at and one unit under. Three balances have equal squared slack. The pinned browser lays out `XX XX / XX / XX XX`, with the short line in the middle; the engine's balancer keeps the first optimum it reaches, `XX / XX XX / XX XX`. Both modes agree on fit at every offer of the family (a line one unit over its offer fits, two units over does not). The three controls are named in the test and await a tie rule taken from the browser's balancer.

## A cleared box's adjoining child

The `cleared-nested-negative-descendant` controls (`layout/corpus/src/controls/clearance_nested.rs`) put a block with `clear` below a 143 px float, a child with no padding or border inside it, and a grandchild with a negative top margin. With 7 px padding on the cleared box and a margin of −97 or −179 px, the pinned browser places the grandchild at the float's edge (143 px) and leaves the child at the cleared box's content edge (150 px), 12 px tall; the engine places both at 143 px. The eight controls (two directions, two prior heights, two margins) are named in the test. Every grandchild that stays below the floor keeps its margin in both.

## A flex item's bars after an outer scroller gains one

The `scrollbar-offer-change` controls put an `overflow: auto` item, 50 px tall with 80 px of content, in a grid or flex container inside a 100 px `overflow: auto` scroller that overflows. Both scrollers gain a vertical bar in the first round; the outer gutter then narrows the item. The pinned browser keeps the item's bars as its first layout chose them: no horizontal bar, even where its content now overflows its narrower scrollport. The ten grid controls match through the host's measured-item rule. In the five flex controls whose content overflows after narrowing, the host adds a horizontal bar, because a flex item is laid out rather than measured and the host has no measurement to keep. They are named in the test.

## Writing modes, grid constraints and sticky geometry

The product schema has no vertical writing mode. Of 152 captured vertical controls the former solvers accepted 150 and matched 53. Vertical layout is a withdrawn capability. A participating vertical box or a vertical offer refuses at job dispatch as `UnsupportedWritingMode`. The block-axis min-content offer survives cache normalization. Two equally flexible rows with unequal bases keep their bases under this offer. The generated horizontal parent controls agree with the browser under both track keywords.

A sticky box publishes its in-flow fragment. Its host can request the accepted layout's physical sticky constraints and resolve offsets against the owning scroller without another layout. Tables, fragmented column contexts and nested sticky boxes within one scrollport are outside that projection. The 11 recorded sticky fixtures compare rectangles at their individual scroll positions. Seven source relations have no captured rectangle and retain their named refusal.

## Clamping, button contents, grid names and length math

- The pinned browser lays out the legacy clamp spelling and ignores the
  standard property. The generated family's legacy documents (437 of 500 in
  each half) match; its standard-spelling documents refuse by `line-clamp`.
  The integer product property is compared against the recording's paragraph
  measurements. A measured browser departure keeps its verdict. To judge a
  difference by the recording alone, removing one limit must restore a line
  on that turn. The disputed node must be that paragraph or a box whose
  geometry changes when those lines return. All 88 recording-only cases differ on the disputed field. Intrinsic width uses the kept lines in shrink-to-fit,
  floating, positioned and flex-row controls. The browser fairness sample
  excludes turns on which the paragraph actually loses a line.
- Replay refuses compound labels requiring independent formatting, column buttons in fragmented or item contexts, and hidden controls in mixed fragmented recordings. A reset button takes its content font from the host. Generated documents supply the inherited 0.6em advance and a 1.2em line height. Two recorded text controls supply their own measurer’s advance. Their observed edges agree and other edges remain unrecorded. Block buttons centre content that fits, flex and grid buttons keep their formatting contexts, and a column button fits its outer track widths. A native button with an unknown control font still refuses text and inline struts by `button-text-font`.
- **Departures** are written by the browser's attribution (below).
- Grid line names, area names and their implicit lines lower to numeric
  placement. The 195 recorded `justify-items-from-style` cases are laid out
  with block and positioned inline alignment: 146 match and 49 are partial
  (unrecorded edges). A positioned box holds at the start on overflow only
  for a `safe` in its own `justify-self`, which reconciles the two capture
  sets.
- The adapter reads bounded linear or comparison lengths. Two recorded
  cases that formerly reached `calc` are recorded under `multicol`, the
  next refusal they reach. A comparison's terms are evaluated in single
  precision, as the pinned browser does (`max(2px, 53% + 5px)` at 800 px is
  429 px minus one unit); both halves of the generated family match.

LLP 1177.010 W2 suspends the source ceiling verdict until M2. The piece check prints the current counts when run with its ignored ceiling test.
