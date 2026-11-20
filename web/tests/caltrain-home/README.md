# Caltrain Home

Build the optional evaluator, publish both modes into a fresh directory, then run the browser comparison.

```sh
CARGO_INCREMENTAL=0 cargo build --locked -p exact-web-bake
export EXACT_WEB_BAKE="$PWD/target/debug/exact-web-bake"
export EXACT_CALTRAIN_SITE=$(mktemp -d)
CARGO_INCREMENTAL=0 cargo test --locked -p exact-static-web --test caltrain-home -- --include-ignored
bun test --concurrent web/tests/caltrain-home/*.test.mjs
bun web/tests/caltrain-home/mobile.mjs
```

The runner boots the native Caltrain app. The fixture stages a Rust crate with four fixed answers from that app's timetable for the publication evaluator. Each release and development document has its own ceiling. The mobile lab uses 11 interleaved cold navigations in each mode at 390 × 844, 4× CPU slowdown, 150 ms latency, 1,600 kb/s down and 750 kb/s up. It records the first animation frame with a visible northbound countdown.

The Rust parity checks compile both Home contracts and compare their presented boards and station searches. The full-day check opens every station at midnight, then samples both directions every minute and every second from 05:00 through 05:59:59. The departure-boundary seed drops the on-time train one millisecond early.
