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
SAMPLES = int(os.environ.get("MEMORY_SAMPLES", "3"))
FIRST, HERMES = WORK / "g1-first", WORK / "g1-hermes"


def configurations(job):
    """(engine, compile location, Exact heap MiB, command) for one warm call after ten."""
    for heap in (64, 256):
        yield "exact", "in process", heap, [EXACT, job, "10", "1", "source"]
        yield "exact", "before, separately", heap, [EXACT, job, "10", "1", "bytecode"]
    yield "first", "in process", None, [FIRST, job, "10", "source", ".first.mjs"]
    yield "first", "before, separately", None, [FIRST, job, "10", "bytecode", ".qbc"]
    yield "hermes", "in process", None, [HERMES, job, "10", "source", ".hermes.js"]
    yield "hermes", "before, separately", None, [HERMES, job, "10", "bytecode", ".hbc"]


def sample(command, heap):
    env = os.environ | {"EXACT_JS_HEAP_MIB": str(heap or 64)}
    run = subprocess.run(["taskset", "-c", CPU, *command], cwd=WORK, env=env, text=True,
                         capture_output=True, timeout=300)
    if run.returncode:
        lines = [l for l in run.stderr.splitlines() if l.strip()]
        return None, (lines[-1] if lines else f"status {run.returncode}")[:200]
    return list(csv.reader(run.stdout.splitlines())), None


baseline = {}
for engine, exe in (("exact", EXACT), ("first", FIRST), ("hermes", HERMES)):
    peaks = [int(sample([exe, "empty"], None)[0][0][3]) for _ in range(SAMPLES)]
    baseline[engine] = median(peaks)
rows = []
print("engine,workload,compiled,heap_limit_mib,completes,peak_kib,above_process_kib,charge_b")
for job in ("j4", "j5"):
    for engine, where, heap, command in configurations(job):
        peaks, charges, error = [], [], None
        for _ in range(SAMPLES):
            out, error = sample(command, heap)
            if error:
                break
            ((kind, _, _, rss, charge),) = out
            if kind != "warm":
                raise SystemExit(f"{engine} {job}: expected a warm row, read {out}")
            peaks.append(int(rss))
            charges.append(int(charge))
        row = {"engine": engine, "job": job, "compiled": where, "heap_mib": heap,
               "completes": error is None, "error": error,
               "peak_kib": median(peaks) if peaks else None,
               "above_kib": median(peaks) - baseline[engine] if peaks else None,
               "charge": max(charges) if charges else None}
        rows.append(row)
        print(",".join(str(row[k]) if row[k] is not None else "-" for k in
                       ("engine", "job", "compiled", "heap_mib")) + "," +
              ("yes" if row["completes"] else f"no ({error})") + "," +
              ",".join(str(row[k]) if row[k] is not None else "-" for k in
                       ("peak_kib", "above_kib", "charge")), flush=True)
print("process baselines KiB", baseline)
(RESULTS / "memory.json").write_text(json.dumps({"baseline": baseline, "rows": rows}, indent=1) + "\n")
