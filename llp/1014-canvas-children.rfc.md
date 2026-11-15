# LLP 1014: Canvas children: laid out by the kernel, over the surface everywhere, through it natively

**Type:** RFC
**Status:** Stub; public text pending

A `canvas` may hold children. The kernel lays them out in the canvas's box as the browser lays out a `layoutsubtree` canvas's children, and every host composites them over the surface. A host that can paint the subtree into a texture may hand it to the surface, which may distort the pixels but never the boxes, so hit-testing and accessibility stay the kernel's.

Its public text has not been written. Cite it by number, and do not rely on content it does not yet have.
