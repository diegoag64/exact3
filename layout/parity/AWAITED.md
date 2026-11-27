# Generated layout parity awaiting support

## Reference dispute

- Descendant border origin. Both modes of random seed `00000055`, turns 26 and 27, first differ at node 1's padding-origin right endpoint. Reduce to a 5.5 px wide absolute block at x = 0 with 4 px left padding, 5 px top padding and no border. Its absolute text child starts at x = 24, y = 25 relative to the padding origin, has width 68% of 9.5 px and a 3 px left border, and contains `10:42` on a 19.2 px line. Five 9.6 px advances reach 48 px from the child's padding origin. The kernel publishes 24 + 48 = 72 px. CSS Overflow 3 §2.2 includes the translated scrollable overflow of boxes for which the block is the containing block, so the endpoint is 24 + 3 + 48 = 75 px. The fragment reaches 75.015625 px after quantization. Chrome with 12 px Ahem and −2.4 px letter spacing measures 48.015625 px of text and reports a scroll width of 75 px. A reference that includes the child's 3 px border in translation closes the discrepancy.

## Sub-unit differences in generated worlds

Generated worlds compare exactly, as their source does. Of 1,512 differing generated rows, 1,126 first differ by at most 1/64 px. The reference publishes `f32` lengths off the 1/64 grid; the solver stores `LayoutUnit`. In 889 the solver's value is the reference truncated to a sixty-fourth: `panes/00000584` turn 31 resolves a 66% child of a 4 px padding box to 2.64 px, 168.96 units, which the solver truncates to 168 (2.625 px), so its right edge publishes 6.625 against 6.64. In 205 the solver's value is the next sixty-fourth up, a length taken as the remainder after a truncated part. In 32 the reference lies on the grid and the solver is one unit away, two truncations summed. These stay differences; closing them needs the reference to publish on the layout-unit grid or the solver to carry sub-unit remainders, neither of which this ledger decides.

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
