# LLP 1147: Timers that may wait for a frame, an update, a scroll's end or idle

**Type:** RFC
**Status:** Stub; public text pending

Adds `wait=` to Contract's `every` and `after`, so a timer that has come due may be held until after a frame, an update, the end of a scroll or idle time, with `max=` bounding the wait, so that timer work does not cost a scroll its frames.

Its public text has not been written. Cite it by number, and do not rely on content it does not yet have.
