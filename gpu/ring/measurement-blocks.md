The comparison times the shipped wasm submission path and the release ring's direct
encoder-token path. An untimed census counts both implementations before warmup:
steady makes 19 WebGPU calls on ring and 21 on wasm because wasm scopes the write
and pass separately, while ring scopes the frame once. Every draw workload makes
2*draws+10 calls on each implementation (46, 410, 4,010 and 40,010).

Wasm's timed work includes input copying, checksum, decode and shared validation.
Ring's direct path includes one bounded reading of command fields, but neither
whole-frame decode nor shared validation. Development builds validate under
LLP 1183 D1. Encoding is outside both, including ring's isolated wasm instance
for each token. The shared worker's message entry preflights external bytes;
that path is not measured here. These readings do not isolate validation's cost.

Both measure synchronous submit, synchronous poll/pending and traced microtasks.
Reply decoding, waits and GPU completion remain outside. Instant trace events
have zero recorded duration; their counts are retained. The direct loop is a
measured call floor with its own loop and timing overhead, not a universal bound.

## Earlier block measurement

All readings are microseconds per frame: median [Q1, Q3]; least. Includes submit, poll and deferred callback CPU.

| Process / workload | Ring | Web | Floor | Ring minus web |
|---|---:|---:|---:|---:|
| P1 / steady | 14.92 [12.77, 17.59]; 10.52 | 25.04 [23.05, 27.02]; 22.62 | — | -10.12 |
| P1 / 18 | 12.50 [10.60, 12.63]; 8.50 | 14.68 [12.76, 14.93]; 10.74 | — | -2.18 |
| P1 / 200 | 22.68 [22.54, 24.65]; 18.50 | 44.64 [42.72, 44.72]; 42.60 | — | -21.96 |
| P1 / 2,000 | 152.61 [150.62, 153.16]; 148.66 | 330.78 [329.19, 332.70]; 326.72 | 92.50 [91.90, 93.38]; 90.30 | -178.17 |
| P1 / 20,000 | 3187.80 [3113.08, 3264.92]; 2964.72 | 3391.43 [3357.15, 3453.69]; 3213.08 | 3143.19 [3047.12, 3216.52]; 2956.54 | -203.63 |
| P2 / steady | 14.74 [12.86, 17.42]; 9.52 | 24.11 [23.38, 25.85]; 21.32 | — | -9.37 |
| P2 / 18 | 14.33 [11.06, 33.50]; 7.08 | 15.45 [13.37, 42.24]; 11.10 | — | -1.12 |
| P2 / 200 | 24.65 [22.80, 26.62]; 20.60 | 44.79 [42.90, 44.93]; 40.76 | — | -20.14 |
| P2 / 2,000 | 156.70 [156.61, 158.89]; 152.56 | 332.66 [330.71, 332.80]; 328.64 | 92.55 [92.39, 94.48]; 90.42 | -175.96 |
| P2 / 20,000 | 3034.12 [3004.94, 3074.90]; 2942.98 | 3250.55 [3211.42, 3281.23]; 3195.62 | 2961.10 [2950.69, 2999.66]; 2918.90 | -216.43 |
| P3 / steady | 13.08 [12.31, 18.64]; 8.92 | 24.51 [23.32, 30.12]; 21.40 | — | -11.43 |
| P3 / 18 | 13.01 [10.92, 15.62]; 6.80 | 15.36 [13.44, 37.83]; 11.12 | — | -2.35 |
| P3 / 200 | 22.74 [22.60, 24.65]; 20.50 | 42.94 [42.80, 44.82]; 40.74 | — | -20.20 |
| P3 / 2,000 | 159.64 [158.58, 160.97]; 154.56 | 333.38 [332.68, 335.07]; 328.74 | 94.44 [92.53, 94.72]; 88.40 | -173.74 |
| P3 / 20,000 | 3126.99 [3081.10, 3192.03]; 2985.18 | 3342.43 [3307.75, 3391.07]; 3205.64 | 3089.68 [3008.07, 3129.13]; 2950.72 | -215.44 |
| Overall / steady | 14.72 [12.77, 18.59]; 8.92 | 24.93 [23.26, 27.15]; 21.32 | — | -10.21 |
| Overall / 18 | 12.66 [10.89, 15.11]; 6.80 | 14.87 [13.23, 17.15]; 10.74 | — | -2.21 |
| Overall / 200 | 22.83 [22.62, 24.73]; 18.50 | 44.64 [42.80, 44.87]; 40.74 | — | -21.81 |
| Overall / 2,000 | 156.66 [152.76, 159.37]; 148.66 | 332.68 [330.72, 333.32]; 326.72 | 92.58 [92.42, 94.51]; 88.40 | -176.02 |
| Overall / 20,000 | 3110.07 [3047.40, 3190.81]; 2942.98 | 3331.74 [3264.54, 3396.22]; 3195.62 | 3047.00 [2970.85, 3130.57]; 2918.90 | -221.67 |

100 warmup frames per workload and implementation; 40 alternating pairs of 50 consecutive submissions. performance.now brackets the complete synchronous submit loop. Replies drain only between blocks; synchronous poll+pending time is added. DevTools RunMicrotasks active wall durations on the page thread between block marks add deferred executor callback time, without timer waits or GPU completion. Trace durations are recorded in microseconds; instant events have zero recorded duration and their counts are retained. Quartiles use linear interpolation at (n-1)*p. Preparation, encoding, reply decoding, verification and scope waiting are excluded. The hand-written floor repeats the ring WebGPU calls and arguments without decoding; its scope callbacks are included. Tracing is enabled equally for all implementations; no per-draw timing wrappers remain.

Steady: PASS; 2,000 draws: PASS.

## Session fix measurement

The same 100 warmups, 40 interleaved blocks of 50 submissions and three fresh
browser processes apply. The steady and 2,000-draw bars each pass in all three
processes and in the pool of 120 blocks. Thresholds are unchanged. All readings
are microseconds per frame: median [Q1, Q3]; least.

| Process / workload | Ring | Web | Floor | Ring minus web |
|---|---:|---:|---:|---:|
| P1 / steady | 14.55 [12.65, 16.68]; 10.68 | 24.91 [22.85, 27.12]; 20.70 | — | -10.36 |
| P1 / 18 | 13.08 [10.65, 14.68]; 8.58 | 14.80 [13.18, 15.00]; 12.70 | — | -1.72 |
| P1 / 200 | 28.56 [26.68, 28.75]; 23.06 | 46.86 [46.71, 48.79]; 44.68 | — | -18.30 |
| P1 / 2,000 | 219.28 [216.90, 223.07]; 206.84 | 386.01 [378.99, 393.61]; 365.34 | 100.51 [96.57, 103.01]; 92.46 | -166.73 |
| P1 / 20,000 | 3325.35 [3271.23, 3420.66]; 3160.96 | 3812.39 [3760.28, 3906.60]; 3643.02 | 3259.75 [3188.01, 3307.34]; 3076.50 | -487.04 |
| P2 / steady | 15.05 [14.65, 16.92]; 10.54 | 25.06 [23.06, 27.61]; 20.72 | — | -10.01 |
| P2 / 18 | 12.68 [12.56, 14.60]; 10.50 | 14.90 [14.82, 16.78]; 12.68 | — | -2.22 |
| P2 / 200 | 28.50 [26.62, 28.69]; 22.72 | 46.85 [46.70, 48.71]; 44.68 | — | -18.35 |
| P2 / 2,000 | 203.97 [201.05, 205.68]; 198.60 | 360.94 [358.94, 363.63]; 356.70 | 167.52 [165.95, 168.52]; 90.70 | -156.97 |
| P2 / 20,000 | 3174.04 [3138.08, 3232.95]; 3007.42 | 3629.22 [3586.67, 3690.51]; 3517.72 | 3072.72 [3018.33, 3134.27]; 2960.64 | -455.18 |
| P3 / steady | 16.15 [12.94, 25.45]; 10.84 | 27.18 [25.08, 38.37]; 22.14 | — | -11.03 |
| P3 / 18 | 14.90 [12.90, 16.69]; 10.90 | 17.15 [15.26, 18.00]; 13.16 | — | -2.25 |
| P3 / 200 | 26.71 [24.83, 28.59]; 24.56 | 46.81 [46.62, 46.94]; 42.72 | — | -20.10 |
| P3 / 2,000 | 200.60 [198.15, 202.72]; 194.68 | 360.73 [358.86, 362.03]; 356.72 | 166.74 [165.91, 168.46]; 94.44 | -160.13 |
| P3 / 20,000 | 3101.99 [3067.41, 3155.91]; 2992.94 | 3577.51 [3529.64, 3602.60]; 3463.12 | 3020.76 [2992.21, 3058.17]; 2938.84 | -475.52 |
| Overall / steady | 14.84 [12.84, 18.64]; 10.54 | 25.16 [23.13, 29.08]; 20.70 | — | -10.32 |
| Overall / 18 | 14.00 [12.61, 14.94]; 8.58 | 15.09 [14.80, 16.94]; 12.68 | — | -1.09 |
| Overall / 200 | 26.81 [26.60, 28.68]; 22.72 | 46.82 [46.69, 48.73]; 42.72 | — | -20.01 |
| Overall / 2,000 | 204.73 [200.88, 218.02]; 194.68 | 362.87 [360.64, 379.48]; 356.70 | 166.38 [100.53, 168.44]; 90.70 | -158.14 |
| Overall / 20,000 | 3186.10 [3113.88, 3298.05]; 2992.94 | 3647.83 [3579.33, 3781.82]; 3463.12 | 3093.72 [3018.77, 3206.22]; 2938.84 | -461.73 |

Ring steady changes from 14.72 to 14.84 µs (+0.12). At 2,000 draws it changes
from 156.66 to 204.73 µs (+48.07); wasm changes from 332.68 to 362.87 µs (+30.19).
The ring's median synchronous submit changes from 154 to 200 µs, poll stays at
2 µs, and microtasks change from 0.68 to 0.80 µs. Medians of components do not
sum to the median total. Publication now runs after execution, and publication
and applied-work accounting are inside submit. This cross-run comparison does
not isolate the cost of one fix. No runtime tuning follows this measurement.

Ring downloads are 117,492 raw bytes and 34,533 gzip bytes with Bun 1.3.14
node:zlib gzipSync defaults. Bun 1.3.9 and 1.3.12 each produce 34,311 bytes from
the same files: a 222-byte spread and at least 5,467 bytes below the 40,000 bar.
Wasm downloads are 775,501 raw and 192,656 gzip bytes with Bun 1.3.14; the older
two Bun versions each produce 191,614. Raw sizes and SHA-256 digests identify the
runtime independently of compression. The artifacts retain every file's bytes,
digest and compressor version. Only --record writes measurement artifacts.

The current runtime grows by 2,204 raw and 710 gzip bytes versus the earlier
block measurement, recompressing its source with Bun 1.3.14. The executor accounts for 1,856 raw / 482 gzip;
the generated usage mapping accounts for 348 raw / 228 gzip. Fixture, shared
worker/replies and wasm baseline are unchanged.

## Plain-check verification

The plain check repeats the same three-process protocol without recording files.
All four thresholds pass again, and its git-status assertion passes. These are
verification readings; the runtime remains unchanged after the recorded run.

| Process / workload | Ring | Web | Floor | Ring minus web |
|---|---:|---:|---:|---:|
| P1 / steady | 16.70 [14.69, 17.18]; 10.74 | 25.14 [24.35, 28.95]; 21.02 | — | -8.44 |
| P1 / 18 | 14.67 [12.76, 15.52]; 10.62 | 15.11 [14.92, 16.98]; 12.76 | — | -0.44 |
| P1 / 200 | 28.51 [26.56, 28.80]; 22.52 | 46.74 [46.68, 48.70]; 44.62 | — | -18.23 |
| P1 / 2,000 | 216.71 [210.27, 221.17]; 198.58 | 380.75 [371.78, 388.83]; 356.86 | 118.54 [114.16, 120.64]; 96.52 | -164.04 |
| P1 / 20,000 | 3391.96 [3334.26, 3444.59]; 3205.32 | 3936.31 [3888.68, 4043.73]; 3721.46 | 3335.71 [3266.57, 3399.35]; 3154.80 | -544.35 |
| P2 / steady | 12.78 [12.59, 14.67]; 10.48 | 24.62 [22.73, 26.75]; 18.72 | — | -11.84 |
| P2 / 18 | 12.61 [12.46, 14.57]; 8.60 | 14.78 [12.92, 14.88]; 12.70 | — | -2.17 |
| P2 / 200 | 26.74 [26.55, 28.67]; 24.56 | 46.77 [46.70, 48.69]; 44.64 | — | -20.03 |
| P2 / 2,000 | 208.73 [206.22, 220.75]; 200.58 | 372.94 [364.87, 388.80]; 356.70 | 96.73 [92.79, 100.50]; 90.68 | -164.21 |
| P2 / 20,000 | 3291.04 [3243.61, 3403.26]; 3137.38 | 3781.01 [3729.48, 3865.68]; 3509.22 | 3280.67 [3210.80, 3376.99]; 3156.68 | -489.97 |
| P3 / steady | 14.76 [12.72, 16.83]; 10.68 | 25.15 [23.12, 27.21]; 20.96 | — | -10.39 |
| P3 / 18 | 14.58 [12.60, 14.82]; 8.70 | 16.82 [14.97, 17.07]; 12.64 | — | -2.24 |
| P3 / 200 | 30.95 [29.02, 31.10]; 26.98 | 53.26 [51.09, 57.08]; 48.88 | — | -22.31 |
| P3 / 2,000 | 226.14 [217.02, 239.24]; 208.82 | 407.24 [392.93, 432.27]; 376.84 | 180.63 [162.36, 190.03]; 92.56 | -181.10 |
| P3 / 20,000 | 3310.23 [3206.08, 3396.56]; 3096.98 | 3828.00 [3715.68, 3929.64]; 3603.50 | 3244.97 [3146.28, 3307.43]; 3010.94 | -517.77 |
| Overall / steady | 14.69 [12.70, 16.84]; 10.48 | 24.97 [23.06, 27.21]; 18.72 | — | -10.28 |
| Overall / 18 | 14.51 [12.58, 14.75]; 8.60 | 15.00 [14.76, 16.92]; 12.64 | — | -0.49 |
| Overall / 200 | 28.68 [26.63, 30.76]; 22.52 | 48.70 [46.72, 51.04]; 44.62 | — | -20.02 |
| Overall / 2,000 | 217.00 [208.82, 225.11]; 198.58 | 387.14 [372.74, 397.45]; 356.70 | 117.46 [97.00, 163.97]; 90.68 | -170.14 |
| Overall / 20,000 | 3343.17 [3254.87, 3423.36]; 3096.98 | 3865.84 [3746.02, 3947.57]; 3509.22 | 3278.92 [3212.09, 3369.12]; 3010.94 | -522.67 |


## Fix round 2 measurement

The same timing code and protocol run on revision `a07d499f`: 100 warmups,
40 interleaved blocks of 50 submissions, and three fresh browser processes.
Both time bars pass in all three processes and in the pooled 120-block median.
Thresholds stay at ring CPU no greater than wasm, at most 40,000 gzip bytes,
and zero binding-generator steps.

| Process / workload | Ring | Web | Floor | Ring minus web |
|---|---:|---:|---:|---:|
| P1 / steady | 15.80 [13.00, 20.73]; 10.86 | 25.80 [23.44, 33.58]; 20.86 | — | -10.00 |
| P1 / 18 | 33.65 [13.12, 36.41]; 9.26 | 42.10 [32.20, 44.10]; 11.26 | — | -8.45 |
| P1 / 200 | 26.77 [26.58, 28.73]; 24.60 | 46.82 [44.93, 47.57]; 44.74 | — | -20.05 |
| P1 / 2,000 | 162.65 [160.61, 164.75]; 158.44 | 360.62 [358.68, 362.63]; 356.56 | 166.70 [166.28, 168.42]; 94.70 | -197.97 |
| P1 / 20,000 | 3009.03 [2988.98, 3027.50]; 2948.74 | 3467.65 [3462.77, 3479.23]; 3452.82 | 2967.57 [2954.55, 2974.53]; 2922.86 | -458.62 |
| P2 / steady | 16.80 [14.73, 31.73]; 10.80 | 26.29 [23.82, 43.99]; 21.32 | — | -9.49 |
| P2 / 18 | 14.87 [12.80, 31.89]; 8.90 | 16.51 [14.97, 39.71]; 11.40 | — | -1.64 |
| P2 / 200 | 28.80 [27.02, 30.81]; 24.64 | 49.02 [48.78, 50.97]; 44.94 | — | -20.22 |
| P2 / 2,000 | 162.78 [160.86, 165.03]; 157.04 | 359.38 [358.86, 362.99]; 356.80 | 166.60 [162.56, 168.36]; 92.56 | -196.60 |
| P2 / 20,000 | 3132.97 [3084.70, 3197.97]; 3022.88 | 3613.38 [3569.48, 3750.34]; 3503.06 | 3066.80 [3016.69, 3146.69]; 2938.60 | -480.41 |
| P3 / steady | 13.99 [10.98, 18.72]; 7.06 | 24.01 [23.12, 32.11]; 21.20 | — | -10.02 |
| P3 / 18 | 31.28 [12.99, 34.33]; 9.02 | 30.36 [13.74, 41.91]; 11.48 | — | 0.92 |
| P3 / 200 | 26.75 [26.58, 28.66]; 22.64 | 46.85 [46.25, 48.66]; 44.72 | — | -20.10 |
| P3 / 2,000 | 162.55 [158.81, 164.57]; 158.52 | 359.23 [358.13, 360.64]; 354.58 | 168.42 [166.45, 170.40]; 90.46 | -196.68 |
| P3 / 20,000 | 3117.84 [3070.30, 3149.40]; 3019.50 | 3579.41 [3536.40, 3629.18]; 3461.08 | 3021.97 [2995.93, 3067.06]; 2950.92 | -461.57 |
| Overall / steady | 15.07 [12.93, 21.56]; 7.06 | 25.18 [23.43, 35.45]; 20.86 | — | -10.11 |
| Overall / 18 | 24.56 [12.98, 35.58]; 8.90 | 34.29 [14.97, 42.26]; 11.26 | — | -9.73 |
| Overall / 200 | 27.21 [26.65, 28.81]; 22.64 | 47.02 [46.70, 48.94]; 44.72 | — | -19.81 |
| Overall / 2,000 | 162.64 [160.58, 164.75]; 157.04 | 360.56 [358.64, 361.34]; 354.58 | 166.90 [166.28, 168.54]; 90.46 | -197.92 |
| Overall / 20,000 | 3075.07 [3022.84, 3142.07]; 2948.74 | 3557.36 [3476.43, 3627.60]; 3452.82 | 3003.79 [2969.95, 3067.06]; 2922.86 | -482.29 |

The counted publication law is visits = creations. At 100 and 1,000 draws,
zero creations produce zero visits and three creations produce three visits.
The retained command-array scan seed makes 205 visits for zero creations at
100 draws and is refused. Count instrumentation is confined to the test copy.

Relative to the preceding recorded fix, the ring median changes by +0.23 µs
for steady frames, -42.09 µs for 2,000 draws and -111.03 µs for 20,000 draws.
The 2,000-draw synchronous median falls from 200 to 160 µs; poll remains 2 µs.
Wasm changes by -2.31 µs on the 2,000-draw workload. The counted scan is removed,
but this comparison does not isolate its time from reader hardening or host variation.

Downloads total 117,634 raw bytes for ring and 775,501 for wasm. Bun 1.3.14
node:zlib gzip defaults report 34,604 and 192,656 bytes. Bun 1.3.9 and 1.3.12
report 34,378 and 191,614 bytes. The largest ring result leaves 5,396 bytes
to the unchanged ceiling. Relative to the preceding fix, ring adds 142 raw
and 71 gzip bytes with Bun 1.3.14. Raw digests and every process/block/trace
remain in `measurement-fix2.json` and its adjacent process and trace records.


## Fix round 2 plain verification

The required plain check repeats the same protocol without writing tracked artifacts.
Both time bars pass in all three processes and overall; bytes remain 34,604 gzip
and binding-generator steps remain zero. Git status is clean after the ring check
and after `bun gpu/web/check.mjs`. This summary is recorded after those checks.

| Process / workload | Ring | Web | Floor | Ring minus web |
|---|---:|---:|---:|---:|
| P1 / steady | 14.53 [12.62, 16.58]; 10.42 | 24.79 [22.82, 26.99]; 20.70 | — | -10.26 |
| P1 / 18 | 12.54 [12.08, 13.30]; 8.72 | 14.73 [12.78, 14.89]; 10.80 | — | -2.19 |
| P1 / 200 | 26.63 [26.50, 28.65]; 20.62 | 46.66 [46.60, 46.76]; 44.60 | — | -20.03 |
| P1 / 2,000 | 175.42 [162.66, 183.21]; 158.66 | 383.25 [360.62, 412.70]; 356.66 | 168.47 [166.54, 181.40]; 100.98 | -207.83 |
| P1 / 20,000 | 3309.13 [3265.83, 3393.02]; 3165.22 | 3839.32 [3794.42, 3924.89]; 3741.28 | 3273.94 [3220.09, 3319.78]; 3138.54 | -530.19 |
| P2 / steady | 12.70 [12.56, 14.75]; 10.48 | 22.84 [22.59, 26.79]; 20.70 | — | -10.14 |
| P2 / 18 | 14.55 [12.68, 15.25]; 10.58 | 15.33 [14.74, 16.92]; 12.72 | — | -0.78 |
| P2 / 200 | 27.68 [26.59, 28.76]; 24.52 | 46.70 [46.62, 48.67]; 44.56 | — | -19.02 |
| P2 / 2,000 | 165.21 [162.56, 171.21]; 156.54 | 373.67 [362.23, 384.56]; 356.90 | 116.45 [112.50, 118.50]; 92.38 | -208.46 |
| P2 / 20,000 | 3291.07 [3260.25, 3340.30]; 3127.22 | 3821.05 [3775.19, 3852.18]; 3657.36 | 3241.00 [3201.45, 3277.33]; 3100.86 | -529.98 |
| P3 / steady | 16.95 [13.03, 33.70]; 10.80 | 26.60 [23.57, 56.26]; 20.96 | — | -9.65 |
| P3 / 18 | 18.19 [12.86, 33.49]; 8.84 | 15.56 [13.57, 41.78]; 11.30 | — | 2.63 |
| P3 / 200 | 26.77 [26.59, 28.72]; 24.64 | 46.89 [46.76, 46.96]; 44.76 | — | -20.12 |
| P3 / 2,000 | 160.62 [158.61, 162.68]; 154.54 | 360.59 [358.62, 360.77]; 354.58 | 170.35 [168.41, 170.48]; 90.62 | -199.97 |
| P3 / 20,000 | 3267.14 [3228.77, 3298.48]; 3068.94 | 3720.60 [3696.55, 3765.42]; 3533.14 | 3220.50 [3187.75, 3252.89]; 3142.64 | -453.46 |
| Overall / steady | 14.54 [12.62, 18.68]; 10.42 | 24.81 [22.79, 27.64]; 20.70 | — | -10.27 |
| Overall / 18 | 13.06 [12.54, 16.62]; 8.72 | 15.00 [13.41, 16.92]; 10.80 | — | -1.94 |
| Overall / 200 | 26.75 [26.56, 28.70]; 20.62 | 46.76 [46.63, 46.96]; 44.56 | — | -20.01 |
| Overall / 2,000 | 163.72 [160.62, 172.75]; 154.54 | 362.80 [358.79, 383.73]; 354.58 | 166.59 [116.52, 170.41]; 90.62 | -199.08 |
| Overall / 20,000 | 3290.89 [3252.87, 3334.41]; 3068.94 | 3792.55 [3743.22, 3850.08]; 3533.14 | 3245.77 [3198.23, 3287.23]; 3100.86 | -501.66 |
