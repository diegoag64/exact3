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

## Gross transitions by repair

Each line counts rows whose state changed against the ledger before that repair.

- Flex lines stretch hypothetical cross sizes; block alignment moves the whole flow: 7 differs → partial, 2 differs → unsupported.
- Flex static alignment uses final size; authored percentages round once: 2 differs → partial, 24 differs → unsupported (16 multicolumn, 6 scroll container and 2 button content refusals reached first).
- Flex publishes positioned descendants' overflow in its containing block: 13 differs → unsupported, 7 unsupported → differs.
- Measured leaves in block flow, one replaced classification: 15 differs → partial.
- Standalone flex resolves its absolute descendants: 2 differs → matched.
- Scroll containers publish padding-origin overflow and honour gutters: 444 unsupported → differs, 19 unsupported → partial.
- Unreachable positioned boxes leave scroll geometry unchanged: 4 differs → unsupported.
- Scroll container rows require scroll geometry; generated worlds compare exactly: 48 matched → partial (a scroll container's scrollport and extents are unrecorded in its browser capture), 116 unsupported → differs (a turn within the former 0.01 px tolerance now differs: 69 on a frame field, 47 on a scrollport field).
- A replaced absolutely positioned box keeps its natural size between opposing insets: 17 differs → partial.

## Balanced lines with equal squared slack

The `fit-predicate-modes` controls (`layout/corpus/src/controls/every_solver.rs`) balance five 20 px words at 10 px Ahem into three lines in a 50 px offer, at two units over, at and one unit under. Three balances have equal squared slack. The pinned browser lays out `XX XX / XX / XX XX`, with the short line in the middle; the engine's balancer keeps the first optimum it reaches, `XX / XX XX / XX XX`. Both modes agree on fit at every offer of the family (a line one unit over its offer fits, two units over does not). The three controls are named in the test and await a tie rule taken from the browser's balancer.

## A cleared box's adjoining child

The `cleared-nested-negative-descendant` controls (`layout/corpus/src/controls/clearance_nested.rs`) put a block with `clear` below a 143 px float, a child with no padding or border inside it, and a grandchild with a negative top margin. With 7 px padding on the cleared box and a margin of −97 or −179 px, the pinned browser places the grandchild at the float's edge (143 px) and leaves the child at the cleared box's content edge (150 px), 12 px tall; the engine places both at 143 px. The eight controls (two directions, two prior heights, two margins) are named in the test. Every grandchild that stays below the floor keeps its margin in both.

## A flex item's bars after an outer scroller gains one

The `scrollbar-offer-change` controls put an `overflow: auto` item, 50 px tall with 80 px of content, in a grid or flex container inside a 100 px `overflow: auto` scroller that overflows. Both scrollers gain a vertical bar in the first round; the outer gutter then narrows the item. The pinned browser keeps the item's bars as its first layout chose them: no horizontal bar, even where its content now overflows its narrower scrollport. The ten grid controls match through the host's measured-item rule. In the five flex controls whose content overflows after narrowing, the host adds a horizontal bar, because a flex item is laid out rather than measured and the host has no measurement to keep. They are named in the test.
