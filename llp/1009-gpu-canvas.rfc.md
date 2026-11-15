# LLP 1009: The GPU canvas

**Type:** RFC
**Status:** Stub; public text pending

An app draws with the GPU through a `canvas` leaf node whose content it renders in Rust against wgpu, the same code on every host. That code lives in a separate per-app module, loaded the first time a canvas is on screen, so an app without one carries none of its cost.

Its public text has not been written. Cite it by number, and do not rely on content it does not yet have.
