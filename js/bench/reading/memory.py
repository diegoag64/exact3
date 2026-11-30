"""Peak resident memory on the library workloads: every engine, compiled in the measured process
or before it, and Exact at the design's 64 MiB heap limit and at 256 MiB."""
import csv
import json
import os
from pathlib import Path
from statistics import median
import subprocess
import sys

WORK, EXACT, RESULTS = (Path(arg).resolve() for arg in sys.argv[1:4])
CPU = os.environ.get("BENCH_CPU", str(max(os.sched_getaffinity(0))))
FIRST, HERMES = WORK / "g1-first", WORK / "g1-hermes"
BASELINES = json.loads((WORK / "baselines.json").read_text())


def configurations(job):
    """(engine, compile location, Exact heap MiB, command) for one warm call after ten."""
    for heap in (64, 256):
        yield "exact", "in process", heap, [EXACT, job, "10", "1", "source"]
        yield "exact", "before, separately", heap, [EXACT, job, "10", "1", "bytecode"]
    if "first" in BASELINES:
        yield "first", "in process", None, [FIRST, job, "10", "source", ".first.mjs"]
        yield "first", "before, separately", None, [FIRST, job, "10", "bytecode", ".qbc"]
    # The lean VM js/hermes-sys links has no compiler, so Hermes runs bytecode only.
    yield "hermes", "before, separately", None, [HERMES, job, "10", "bytecode", ".hbc"]


def sample(command, heap, cwd=WORK):
    env = os.environ | {"EXACT_JS_HEAP_MIB": str(heap or 64)}
    run = subprocess.run(["taskset", "-c", CPU, *command], cwd=cwd, env=env, text=True,
                         capture_output=True, timeout=300)
    if run.returncode:
        lines = [l for l in run.stderr.splitlines() if l.strip()]
        return None, (lines[-1] if lines else f"status {run.returncode}")[:200]
    return list(csv.reader(run.stdout.splitlines())), None


comparison = RESULTS / "comparison.json"
previous = json.loads(comparison.read_text()) if comparison.exists() else None
SAMPLES = int(os.environ.get("MEMORY_SAMPLES", "11" if previous else "3"))
if SAMPLES < (11 if previous else 1):
    raise SystemExit("a paired memory reading requires at least eleven samples per cell" if previous
                     else "a memory reading requires a positive sample count")
readers = {"exact": (EXACT, WORK), "hermes": (HERMES, WORK)}
if "first" in BASELINES:
    readers["first"] = (FIRST, WORK)
if previous:
    readers["before"] = (Path(previous["runner"]), Path(previous["work"]))
baseline = {}
for engine, (exe, cwd) in readers.items():
    peaks = [int(sample([exe, "empty"], None, cwd)[0][0][3]) for _ in range(SAMPLES)]
    baseline[engine] = median(peaks)
rows = []
print("engine,workload,compiled,heap_limit_mib,completes,peak_kib,above_process_kib,charge_b")
for job in ("j4", "j5"):
    for engine, where, heap, command in configurations(job):
        pair = [engine, "before"] if previous and engine == "exact" else [engine]
        readings = {e: [] for e in pair}
        errors = {}
        for i in range(SAMPLES):
            for e in pair if i % 2 == 0 else reversed(pair):
                if e in errors:
                    continue
                exe, cwd = readers[e]
                out, error = sample([exe, *command[1:]], heap, cwd)
                if error:
                    errors[e] = error
                    continue
                ((kind, _, _, rss, charge),) = out
                if kind != "warm":
                    raise SystemExit(f"{e} {job}: expected a warm row, read {out}")
                readings[e].append((int(rss), int(charge)))
        for e in pair:
            peaks = [rss for rss, _ in readings[e]]
            row = {"engine": e, "job": job, "compiled": where, "heap_mib": heap,
                   "samples": len(peaks), "completes": len(peaks) == SAMPLES, "error": errors.get(e),
                   "peak_kib": median(peaks) if peaks else None,
                   "above_kib": median(peaks) - baseline[e] if peaks else None,
                   "range_kib": [min(peaks), max(peaks)] if peaks else None,
                   "charge": max((charge for _, charge in readings[e]), default=None)}
            rows.append(row)
            print(",".join(str(row[k]) if row[k] is not None else "-" for k in
                           ("engine", "job", "compiled", "heap_mib")) + "," +
                  ("yes" if row["completes"] else f"no ({row['error']})") + "," +
                  ",".join(str(row[k]) if row[k] is not None else "-" for k in
                           ("peak_kib", "above_kib", "charge")), flush=True)
print("process baselines KiB", baseline)
(RESULTS / "memory.json").write_text(json.dumps({"samples": SAMPLES, "baseline": baseline,
                                                 "rows": rows}, indent=1) + "\n")
sys.exit(int(any(not row["completes"] for row in rows)))
