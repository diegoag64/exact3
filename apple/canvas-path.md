# From a Canvas 2D drawer to the surface

The current web publisher refuses drawing surfaces. The web reference is
the JavaScript host at `9d95ed765`. Its generated binding calls `c2` in
`host/web-js/pieces.js` with the surface name, evaluated arguments, their
types where known, and any authored argument names. After the commit applies,
`host/web-js/canvas2d.js` records the mount or argument change and calls
Caltrain's Rust data module through `exact_logic_draw`. The browser supplies
the content box in CSS pixels and device scale through `ResizeObserver`.
The request also carries the backing size in pixels, clock and draw cause,
resolved drawing style, canvas lifetime, size generation and sequence.

The first draw waits for geometry and the data module. The host draws again
on changed arguments, backing size or scale, and relevant style or asset
changes. Animation ticks require a frame request from the drawer. Caltrain's
`map` clears the full box, fills up to two rectangles and requests no frame.
Its one-second clock changes an argument. `exact_logic_draw` returns ordered
binary command lists, a frame request bit and any draw error. The web glue
replays the lists into the matching lifetime and generation's retained
`CanvasRenderingContext2D`, on a drawing leaf below the ordinary children.
The bitmap and context persist across lists in the same generation.
For `map`, the full clear and explicit fill colors make each drawing
independent of the previous bitmap and context state.

The copied runner evaluates surface arguments in the committing turn. A
`SurfaceUpdate` carries a kernel view ID, surface name, named or positional
mode, argument names and values. With the 2D engine linked, `publish_surfaces`
routes updates for names in `DataSource::canvas_surfaces` to its drawer;
`take_surface_updates` drains the remainder for GPU consumers. The 2D result
is `take_canvas_lists`: a view, lifetime, size generation, draw sequence,
backing parameters and ordered command bytes. It has no scene revision.

The resident iOS path has no draw completion. Its carrier invokes
`DataSource::query` and returns a value checked against `plan.sources`.
Caltrain registers `map` in `canvas_surfaces` and implements it in `draw_2d`.
The path that can call it already has a shared codec in `logic/abi/src/draw.rs`.
A native carrier needs a selected draw request and completion through the
engine door using that codec. The engine needs to bind the completion to
the committed node, arguments and box that issued it. The runner's size
generation and sequence alone allow a parked reply to land after an argument
change at the same size. Retire superseded draws and their recorder state.
Accept current lists with the scene revision that carries the canvas record.
