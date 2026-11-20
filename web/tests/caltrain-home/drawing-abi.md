# Standalone rectangle drawers

The document buffers the newest accepted row per canvas while the carrier loads.
After a presented frame, the document requests the carrier and starts one
streaming compilation for each module the latest accepted view needs.
The carrier passes the compiled module to the worker when an attached
surface needs a draw. A retired surface is discarded before packing or
replay. The carrier holds the worker source, layout writer, geometry
observer and reply stamps. The bundle address hashes the carrier and the
ordered modules, which have numbered paths at that address.

An app declares its drawer in `web_drawers` under its surface name, with an
app-local Wasm path, fixed size in 64 KiB `memory_pages`, and positional
argument shapes. The same declaration
generates the browser's writer and Rust's borrowed argument layout. The
artifact exports `memory`, `__heap_base`, `draw_layout() -> u32` and
`draw_run(input_ptr, input_len, output_ptr) -> u32`. The layout identifier
covers the ABI version and the positional shapes.

The input begins with width, height and scale as three little-endian f64s.
Numbers and booleans each occupy eight bytes. Text and lists occupy eight
bytes containing an offset from the start of the input and a byte or element
count. Record fields follow declaration order in consecutive cells. A list
holds consecutive instances of its element layout. The Rust side borrows the
input and lends out a typed slice for a list and a string slice for text.
Each input buffer is bounded at 1 MiB.

The output is at most three rectangle records. Each is four little-endian
f64s, a packed RGBA u32 and a u32 operation (0 clear, 1 fill). The exported
function returns the number of records. The worker clears all three records
before each call. A trap refuses the call.

Only an accepted turn releases arguments. A box or scale change reuses the
last accepted arguments. An argument kind or record length mismatch ends the
canvas generation. A non-finite value, input over 1 MiB or trap reports once
for the refused input and waits for different accepted arguments. A trap
from a superseded call also reports. The canvas keeps its last good pixels.

An author of a second drawer declares, for example,
`"memory_pages": 18, "args": [["r","n","b"],["l","s"]]`, compiles the generated layout with their
Rust body, and reads `args.a0.f0`, `args.a0.f1` and the slice at `args.a1`.
Supported scalars are number (`n`), text (`s`) and boolean (`b`).
A flat positional record (`r`) or list (`l`) may contain those scalars,
and a list may instead contain flat records. Nested lists, nested records,
options and unknown shapes have named refusals identifying the argument.
Two same-typed fields can be swapped in the call's record while still
matching the sequence of storage cells. The compiler must carry the
declared ordered field identities in the surface call's plan and check
them against the drawer declaration before publishing.

At startup with D drawing rows and M distinct attached module indices, the
document makes at most D attachment checks, one carrier request, M module
requests and M compilations. Each module index is fetched and compiled at
most once per document, including a failed load. The worker takes one posted
call at a time and retains one newest queued input per canvas. A 2,000 ms
deadline begins when a call is posted. A timeout or retirement of the active
canvas terminates the worker and resubmits the latest inputs of its surviving
canvases. A persisted return scans the module slots through the highest
drawer index the carrier has used and expires each in-flight call. Each
recovery makes at most one submission per surviving
canvas of an affected module. Other modules stay active. The last canvas of
a module closes its worker once, and the last canvas in the document removes
one resolution listener. Mounting again reuses the compiled module.

For an accepted turn with P patch rows and D drawing rows, the document
makes P draw-presence checks and coalesces the D rows by canvas. The carrier
compares arguments for each canvas in that batch. A comparison stops at an
identical value and visits at most the cells of a submitted argument. On a
settled module, a quiet turn visits no canvases and sends no messages. One
changed canvas costs at most five attachment checks and one message at one,
eight and sixty-four mounted canvases. Packing an accepted submission visits
each occupied cell once and encodes its text once. Each result checks at most
three commands. Retirement visits the detached subtree, and worker recovery
visits the mounted canvases of the affected module. Geometry observes only
affected canvases or, for a scale change, mounted drawing owners.
A refused pack or trap reports once and produces no additional submission
for those same accepted arguments. A late trap compares at most the cells
of the refused arguments and can release at most one queued submission for
the canvas's newer arguments.


## Shared drawing body

The Caltrain body accepts an exact-size iterator of borrowed station ids, the
borrowed selected id, an iterator of departure times, the clock, the em size,
logical width and height, and a callback taking a rectangle, packed RGBA and
a fill flag. The fixture uses a fixed-capacity writer as that callback.

The native door can keep its positional `Value` arguments. To share the source,
its existing adapter can lend station ids and departure times to the body and
translate each callback to the native recorder. The host test compiles the
same body and checks its rectangles against the native door over twelve input
sets. Keep the two adapters and put the drawing body beside the drawer's
authored source when the interface owners adopt the typed path.
