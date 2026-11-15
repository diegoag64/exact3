# LLP 1016: Asynchronous data settlement: a resource that answers later

**Type:** RFC
**Status:** Stub; public text pending

The runner never does I/O. A data source answers at once or returns a request; the host executes the request and delivers the response on the runner's thread, the data source parses it purely, and the runner settles again as if an action had run. While an answer is out, the resource keeps the value it had.

Its public text has not been written. Cite it by number, and do not rely on content it does not yet have.
