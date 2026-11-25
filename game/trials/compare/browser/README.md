# Browser frame readings

`bun game/trials/compare/browser/check.mjs` builds a check-only page and runs
cubes and sprites at 8,000 and 64,000 instances, with all, one percent and no
instances turning, plus four stationary cells. The camera moves in the first
twelve cells. Nothing here is a delivery
game. It uses the delivery compiler and flags, the ordinary session exports,
the ring, a worker and the repository's browser launcher.

Each of five fresh browser processes runs every cell, rotating their order.
Each cell warms 60 frames and measures 120. The output gives medians of the
five run medians, in microseconds: advance, the wasm frame call, the remaining
ring call and their whole. GPU completion and reply draining are outside those
timings. Isolation headers enable the browser's finer timer. Load accompanies
each run. Timings are readings, never pass/fail assertions.

`--against <built page>` interleaves an earlier page with this one, reversing
their order on alternate runs. `--reuse <built page>` measures without building.
The JSON report names the page directory and keeps every sample. `--output`
sets its destination; `--cell 3` selects 64,000 moving cubes. `--idle` keeps the
warm-up and then calls the live clock with no tick due, while still requesting
frames, so it is distinct from the camera-moving still cell.

The stationary cells (12 to 15: cubes then sprites, each at both sizes) keep
the camera fixed. They run the ordinary worker's turn, draw and scheduling
decisions, read from its source, over 120 turns after warmup. The report gives
submitted frames, scheduled callbacks and turn time; at rest both counts must
be zero. The 120 µs frame bar applies only when a frame is drawn. Their camera
bytes must stay identical. The turn time is one block of 120 turns divided by
120: individual resting turns fall below the browser timer's resolution.
`--seed force-draw --cell 12 --runs 1` must fail
the submission count, through this same browser acceptance.

`--seed skip-advance --runs 1 --frames 1 --warm 1 --cell 0` must fail the tick
count check. Every GPU refusal or fault also fails the reading. The frame timer
is inserted only in the check's copy of the ring; no timer enters a delivery.

`bun game/trials/compare/browser/profiles.mjs <output directory>` measures the
eight deliveries and 64,000 moving cubes with each hot package at level 3,
alone and in every combination. Each setting's five runs are interleaved with
the retained z page. Additional arguments select settings, such as
`render-core:s` or `render-core:3,store:3`. The build uses the same settings via
`EXACT_GAME_WEB_SPEED`. A setting is diagnostic until its bytes and time justify
making it the delivery default. Each build retains its log, refusal and byte
reading; a failed page is never reported as qualified.

`sample.mjs <built page> <named wasm> <output profile> [cell]` samples the
worker after setup. It prints self and inclusive samples by function, keeping
names only in that temporary page. The profiler changes timings; use the main
reading for costs. Remove this directory's `target` and `dist` after measuring.
