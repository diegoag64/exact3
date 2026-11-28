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
| `departs` | 1370 |
| `neither` | 254 |
| `solver` | 12 |
| `unattributable` | 327 |

Of 1963 generated rows, 1911 contain a measured disagreement with the recording.

| Why the first field is unattributable | Rows |
|---|---:|
| a box with no client rectangle, whose position the page does not read | 7 |
| an overflow origin, which the page does not read | 44 |
| both values of the differing scroll size fall in the browser's whole-pixel window | 275 |
| the differing scroll sizes cannot be distinguished at the box offset | 1 |

Each world contributes one row per generator mode that departs. The 731 departing worlds include 180 with a first difference of at least 1 px.

The first difference is at most 1/64 px in 1000 departure rows, over 1/64 and under 1 px in 42, 1 to under 4 px in 63, 4 to under 16 px in 79, and at least 16 px in 186. In 662 rows every measured disagreement is at most 1/64 px. In 178 a first difference that small accompanies another measured disagreement of at least 16 px. In 100 unattributable rows the solver agrees throughout and another measured field differs from the recording by at least 16 px.

Of the departure rows, 965 use modelled advances for visible text and 871 change class when the advance changes from 0.6em to 1em. The recording engine makes columns only for views and text and lays out text as a leaf regardless of its flex properties. The first differing node is text in 227 departure rows (203 with flex properties, including 149 with `display:flex`), a block scroll view declaring columns in 10, and another block excluded from columns in 1.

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

The hourly check compares the document's root sizes and placement and
definite absolute insets against a reconstruction from the generated input.
It checks every differing and departing turn, and 300 matched turns across
the generated formatting contexts. It also compares the generated input
nodes with the snapshots in `attribution-inputs.tsv`. The blocking check
redraws those nodes, checks both captures' measuring-script digests, refuses
duplicate case identifiers and checks departure membership in both directions.

The 17 differing fixture observations are in `fixture-attribution.tsv`,
with the disputed field beside each source observation. Fourteen identify a
solver or projection discrepancy. One records a kernel scroll height of
100 against a browser height of 59. Two lack a browser measurement of the
same field. The fixture with the recorded kernel departure is additional to
the generated count above. Its source observation is identified on the fixture row.

### Solver rows

Coordinates and extents are in CSS pixels. Each row identifier is followed by its first differing turn.

| Baseline row and turn | Geometry row and turn | Browser observation and solver result |
|---|---|---|
| `multicol/000000ae/baseline` (14) | `multicol/000000ae/geometry` (14) | The root scrollport is 163.5 high and node 29 starts at y = 157. The solver gives 272.5 and 266. |
| `multicol/00000122/baseline` (1) | `multicol/00000122/geometry` (1) | An overflow column under a definite height extends the root scroll width to 484. The solver gives 395.203125. Nodes 15 and 19 start at y = 27.5 in the browser and 0 in the solver. |
| `multicol/00000156/baseline` (21) | `multicol/00000156/geometry` (21) | The root scroll width is 49. The solver’s extent is 38.40625. |
| `multicol/00000174/baseline` (1) | `multicol/00000174/geometry` (1) | Nodes 10 and 13 start at x = 221.671875 in the third column. The solver places them at 112.328125 in the second. |
| `random/0000002d/baseline` (17) | `random/0000002d/geometry` (15) | Under the definite height, the overflow column occupies a full track. The browser’s scroll width is 644 (320 + 4 + 320). The solver reaches only the child’s edge at 372.015625. |
| `random/00000040/baseline` (10) | `random/00000040/geometry` (10) | Growable flex item 5 contributes its 7.5 px width. The solver uses its 43 px maximum. The browser reports root scroll width 364 and the solver gives 328. |

The columns solver admits the definite-height overflow columns in these controls. Its projection of child overflow omits part of the anonymous track.

Overflow columns contributing to the scroll extents, and a mixed-size
text baseline at rounded ascent plus floored half-leading, are accounts
that fit some of the `neither` cases. The generated capture measures
neither the contributing column fragments nor the baseline.

## Balanced lines with equal squared slack

The `fit-predicate-modes` controls (`layout/corpus/src/controls/every_solver.rs`) balance five 20 px words at 10 px Ahem into three lines in a 50 px offer, at two units over, at and one unit under. Three balances have equal squared slack. The pinned browser lays out `XX XX / XX / XX XX`, with the short line in the middle; the engine's balancer keeps the first optimum it reaches, `XX / XX XX / XX XX`. Both modes agree on fit at every offer of the family (a line one unit over its offer fits, two units over does not). The three controls are named in the test and await a tie rule taken from the browser's balancer.

## A cleared box's adjoining child

The `cleared-nested-negative-descendant` controls (`layout/corpus/src/controls/clearance_nested.rs`) put a block with `clear` below a 143 px float, a child with no padding or border inside it, and a grandchild with a negative top margin. With 7 px padding on the cleared box and a margin of −97 or −179 px, the pinned browser places the grandchild at the float's edge (143 px) and leaves the child at the cleared box's content edge (150 px), 12 px tall; the engine places both at 143 px. The eight controls (two directions, two prior heights, two margins) are named in the test. Every grandchild that stays below the floor keeps its margin in both.

## A flex item's bars after an outer scroller gains one

The `scrollbar-offer-change` controls put an `overflow: auto` item, 50 px tall with 80 px of content, in a grid or flex container inside a 100 px `overflow: auto` scroller that overflows. Both scrollers gain a vertical bar in the first round; the outer gutter then narrows the item. The pinned browser keeps the item's bars as its first layout chose them: no horizontal bar, even where its content now overflows its narrower scrollport. The ten grid controls match through the host's measured-item rule. In the five flex controls whose content overflows after narrowing, the host adds a horizontal bar, because a flex item is laid out rather than measured and the host has no measurement to keep. They are named in the test.

## Clamping, button contents, grid names and length math

- The pinned browser lays out the legacy clamp spelling and ignores the
  standard property. The generated family's legacy documents (437 of 500 in
  each half) match; its standard-spelling documents refuse by `line-clamp`.
  The recorded replay's `line-clamp` is the standard property (the copied
  kernel's paragraph clamp), which the browser ignores, so the replay refuses
  it by that key as the corpus does; no recorded case is laid out with a
  clamp.
- Buttons lay out by one rule in both writers (`button_fits`). The browser
  gives a button's content its control font, for text and for every line
  box's strut, so a button whose content forms lines refuses as
  `button-text-font` in both. (The web host resets a `Pressable`'s button
  with `all: unset`, so its text would inherit; the replay refuses it all
  the same until a corpus control lays out a text button.) The replay lays out button turns whose contents are all boxes.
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

The suspended source ceiling check counts 5,149 / 2,956 lines in
`layout/api`, 4,352 / 2,401 in `layout/block`, 2,631 / 2,500 in
`layout/flex`, 3,820 / 2,606 in `layout/grid`, 17,936 / 4,641 in
`layout/corpus`, 2,027 / 408 in `layout/columns`, 271 / 75 in
`layout/parity` and 5,900 / 4,122 in `text/engine`. LLP 1177.010 W2
suspends the ceiling verdict until M2.
