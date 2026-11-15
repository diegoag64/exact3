# LLP 1044: Markdown reader scrolling, measured

**Type:** Research
**Status:** Stub; public text pending

An investigation of scroll hitches in a long Markdown document on macOS. It finds the cost is where the work runs and how much of it repeats, not throughput: list updates ran synchronously on the main thread inside the frame callback, the scroll view was forced off concurrent scrolling, and text was measured and settled redundantly.

Its public text has not been written. Cite it by number, and do not rely on content it does not yet have.
