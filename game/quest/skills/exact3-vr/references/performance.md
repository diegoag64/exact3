# Local performance checks

Use the game's local benchmark entry if available. Keep the reference fixed while iterating. Match device, build profile, refresh rate, eye dimensions, sample count, workload and render path. Compare clocks and thermal conditions where available. Stop if a playtest is active.

Exercise cold entry, moving controllers, a busy scene, repeated UI changes and focus return. Check the rendered state or haptic count so a skipped interaction cannot appear faster. Compare p95, p99 and worst frame with the reference. Investigate repeated changes above noise. Budget in milliseconds is 1000 divided by actual refresh rate.

Keep synchronized offscreen GPU completion separate from CPU submission and live compositor counters. For a real playtest split startup, scene switches, focus loss and sustained play. Report duration, stale frames, tears and sampling limits. Use a per-action benchmark for short hitches that one-second samples can hide.
