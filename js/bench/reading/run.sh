#!/usr/bin/env bash
# The Linux reading: the timed series, peak memory, the VM's counts and the
# snapshot sizes. It fails on a refused or missing leg, not on a missed bar:
# bars.py checks each bar against the results this leaves.
set -euo pipefail
ulimit -c 0

scratch=${EXACT_JS_READING_DIR:-target/js-reading}
mkdir -p "$scratch"
scratch=$(cd "$scratch" && pwd)
printf '%s\n' "$scratch"
# Preparation refuses an input inside the results directory before this removes it.
python3 js/bench/reading/prepare.py "$scratch"
rm -rf "$scratch/results"
status=0
python3 js/bench/reading/measure.py "$scratch" target/release/exact-js-bench "$scratch/results" || status=$?
python3 js/bench/reading/memory.py "$scratch" target/release/exact-js-bench "$scratch/results" || status=$?
python3 js/bench/reading/counts.py "$scratch" target/js-counts/release/exact-js-bench "$scratch/results" || status=$?
{
    printf '{'
    separator=
    for fixture in j8-512 j8-1400; do
        bytecode=$(wc -c < "$scratch/input/$fixture.bc")
        snapshot=$(wc -c < "$scratch/input/$fixture.snapshot")
        brotli_bytes=$(brotli -q 11 -c "$scratch/input/$fixture.snapshot" | wc -c)
        printf '%s"%s": {"bytecode": %s, "snapshot": %s, "brotli": %s}' \
            "$separator" "$fixture" "$bytecode" "$snapshot" "$brotli_bytes"
        separator=', '
    done
    printf '}\n'
} > "$scratch/results/sizes.json"
cat "$scratch/results/sizes.json"
for bar in throughput seam launch snapshot-size memory; do
    python3 js/bench/reading/bars.py "$bar" "$scratch/results" || true
done
exit "$status"
