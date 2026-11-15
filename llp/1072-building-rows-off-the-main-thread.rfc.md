# LLP 1072: Building list rows off the main thread

**Type:** RFC
**Status:** Stub; public text pending

Moves the Rust runtimes and decoding to one owner thread, which holds every runtime in the process for its whole life. The main thread keeps UIKit, Core Animation, the presenter and the apply.

Its public text has not been written. Cite it by number, and do not rely on content it does not yet have.
