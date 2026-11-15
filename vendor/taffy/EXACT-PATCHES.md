# Exact’s Taffy copy

This is Taffy 0.14.0 with Exact’s layout and storage changes. The upstream
MIT licence is in `LICENSE`. LLP 1177 §3 and LLP 1172.004 E1 govern this copy.

The kernel’s recorded Chrome geometry, paint-order cases and
`layout_equality` tests are the integration oracle. Taffy’s own unit and
documentation tests also run. See `kernel/ORACLES.md` from the repository root
for commands and browser prerequisites.

Changes cover sparse layout writes, caller-proven boundary replay, content
measurement, CSS sizing and cache invalidation. Patch numbers in source comments
identify the following rules. Earlier patches establish the shared layout
record, node measurement and sizing interfaces used by these rules.

| Patch | Rule |
|---|---|
| 1 | used cross sizes and intrinsic cache entries |
| 2 | first baseline from measured leaves |
| 3 | allocation-free unfrozen set |
| 4 | pooled FlexItem scratch buffer |
| 5 | replaced-element ratio constraints and overflow |
| 6 | intrinsic items exclude their container's inset |
| 7 | final-measure height proof |
| 8 | the automatic minimum is measured only where used |
| 9 | sparse layout writes and caller-proven boundary replay (S6) |
| 10 | percentage padding and border resolve against the inline size |
| 11 | the layout cache is keyed on every layout input |
| 12 | sizing through `aspect-ratio` as CSS does |
| 13 | `TaffyTree` resolves `calc()` through a caller's function |
| 14 | a flex item's intrinsic contribution clamps before its margin |
| 15 | a node's style is shared |
| 16 | a replaced element that holds children is sized as a leaf |
| 17 | a replaced element never stretches to a grid area or its insets |
| 18 | one solver for an absolutely positioned box |
| 19 | a root is a block-level box in its offer |
| 20 | `Position::Static` and the CSS containing block |
| 21 | table-marked containers shrink to fit in block flow |
| 25 | available space excludes the child's margins |
| 26 | block `align-content` moves absolute children's static positions |
| 27 | a multi-column container's flow thread |
| 28 | a column item's main size is measured at its fit-content cross size |
| 29 | a marked subtree's layout, replayed from one like it |
| 30 | a multi-column container's resolved height bounds |
| 31 | allocate tree-owned layout caches when first used |
| 32 | release node contexts with their primary nodes |
| 33 | a flex item's length in its container's main size is clamped by its maximum |
| 34 | invalidate row-layout memo after environment changes |
| 35 | allocate a node's rounded layout when rounding first writes it |
| 36 | compress cyclic replaced-element contributions in block layout |
| 37 | preserve replaced ratios through flexing and min/max constraints |
| 38 | retain padding and transferred minima in replaced content probes |
| 39 | retain the ratio's inset in flex sizing and intrinsic floors |
| 40 | retain the definite height in absolute shrink-to-fit probes |
| 41 | restrict intrinsic flex stretching to eligible items |
| 42 | a recorded call is looked up among its own box's calls |
| 43 | keep height bounds indefinite during intrinsic flex sizing |
| 44 | distinguish a flex row's used height from a definite height |
| 45 | size an automatic flex column height from its longest line |
| 46 | include automatic item minima in flex line contributions |
| 47 | measure a capped row's max-content width without wrapping |
| 48 | measure a wrapping row's min-content contributions |
| 49 | resolve percentage heights against a changed final stretch size |
| 50 | include the definite height in a ratio box's automatic width minimum |
| 51 | use a definite flex basis in a row's intrinsic contribution |
| 52 | keep flex cross-axis auto margins nonnegative |
| 53 | preserve flex-start in overflowing distribution fallbacks |
| 54 | derive a flex column item's ratio width after flexing |
| 55 | floor stretched flex sizes before cross-axis alignment |
| 56 | transfer incoming dimensions in flex and grid content measurement |
| 57 | preserve the inline content minimum beyond a ratio height cap |
| 58 | preserve grid ratio minima and bound track contributions |
| 59 | let automatic ratio heights contain content above a width cap |
| 60 | a cache's measure slots are allocated as they are used |
| 61 | transfer an intrinsic flex container's resolved width through its ratio |
| 62 | allocate rare style fields only when needed |
| 63 | calculated lengths participate in automatic grid repetition |
| 64 | retain transferred height caps in ratio leaf content probes |
| 65 | measure stretched items at a ratio row's definite height |
| 66 | justify in-flow block children |
| 67 | a scroll container's end padding extends its children's margin boxes |
| 68 | a stretched item in a single-line column of known width is not measured for its width |
| 69 | where a grid placed an item from, for its caller |
| 70 | a grid container may raise its highest line |
| 71 | Styles own their opaque calculation handles |
| 72 | keep every size answer used during a pass |
| 73 | aspect-ratio size answers match the requested axis |
| 74 | keep the offer beside an indefinite known size |
| 75 | native clearance narrows the absolute containing block |
| 76 | fractional flex factors share the space beside the gaps |

When updating this copy, retain the public tree and measurement interfaces and
run both its own tests and the kernel’s browser and layout-equality tests. A
recorded browser answer changes only after recapturing the corresponding case.
