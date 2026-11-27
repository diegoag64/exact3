# Generated layout parity awaiting support

## Reference dispute

- Descendant border origin. Both modes of random seed `00000055`, turns 26 and 27, first differ at node 1's padding-origin right endpoint. Reduce to a 5.5 px wide absolute block at x = 0 with 4 px left padding, 5 px top padding and no border. Its absolute text child starts at x = 24, y = 25 relative to the padding origin, has width 68% of 9.5 px and a 3 px left border, and contains `10:42` on a 19.2 px line. Five 9.6 px advances reach 48 px from the child's padding origin. The kernel publishes 24 + 48 = 72 px. CSS Overflow 3 §2.2 includes the translated scrollable overflow of boxes for which the block is the containing block, so the endpoint is 24 + 3 + 48 = 75 px. The fragment reaches 75.015625 px after quantization. Chrome with 12 px Ahem and −2.4 px letter spacing measures 48.015625 px of text and reports a scroll width of 75 px. A reference that includes the child's 3 px border in translation closes the discrepancy.

## Solver differences

- A flex fragment's extent omits positioned descendants finalized by its caller. A 40 px wide relative flex container with a 10 px absolute child at a 50 px left inset needs a 60 px endpoint. CSS Overflow 3 §2.2 includes the child's border box. Updating the containing fragment's extent when the caller places the child closes it.
- Flex-end static position uses provisional width. In `the_static_flex_position_still_uses_the_provisional_auto_width`, the 320 px row uses a 125 px provisional width and places the actual 30 px child at x = 195. CSS Flexbox §4.1 aligns the final margin box, at x = 290. Recomputing the static position from that box closes it.
- Percentage quantization differs. In `generated_reference_keeps_its_raw_empty_extent_and_float_percent`, 45% of a 480 px offer gives 216 px in the kernel and 215.984375 px in the fragment. An authored-length boundary that preserves the exact percentage through truncation closes it.
