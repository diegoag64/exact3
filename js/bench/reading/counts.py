"""Divide each workload's warm release time over the work the VM counts for one warm call."""
from collections import defaultdict
import csv
import json
import os
from pathlib import Path
import subprocess
import sys

WORK, COUNTED, RESULTS = (Path(arg).resolve() for arg in sys.argv[1:4])
JOBS = sys.argv[4:] or ["j1-1", "j4", "j5", "j6"]
# Units of work in one call: a J4 call parses 10,000 records, a J5 call runs 10,000 steps.
UNITS = {"j4": ("record", 10_000), "j5": ("step", 10_000)}
cells = json.loads((RESULTS / "summary.json").read_text())["cells"]
counted = {}
for job in JOBS:
    out = subprocess.run([COUNTED, "counts", job], cwd=WORK, text=True, capture_output=True,
                         check=True, env=os.environ | {"EXACT_JS_HEAP_MIB": str(json.loads(
                             (RESULTS / "summary.json").read_text())["heap_mib"])}).stdout
    (RESULTS / f"counts-{job}.csv").write_text(out)
    table = defaultdict(dict)
    for row in csv.reader(out.splitlines()):
        table[row[0]][row[1]] = row[2:]
    counted[job] = table
    ms = cells[f"exact/{job}/warm"]["median"]
    instructions = int(table["count"]["instructions"][0]) + int(table["count"]["reductions"][0])
    routes = ("through a getter", "from native code")
    calls = sum(int(v[0]) for k, v in table["call"].items() if k not in routes)
    allocations = sum(int(v[0]) for v in table["allocation"].values())
    print(f"\n{job}: warm release median {ms:.3f} ms")
    for name, n in (("instruction", instructions), ("call", calls), ("allocation", allocations)):
        print(f"  {n:>12,} {name}s, {ms * 1e6 / max(n, 1):8.2f} ns of the call per {name}")
    if job in UNITS:
        unit, per = UNITS[job]
        print(f"  per {unit}: {instructions / per:,.1f} instructions, {calls / per:,.2f} calls, "
              f"{allocations / per:,.2f} allocations, {ms * 1e6 / per:,.0f} ns")
    print("  calls:", ", ".join(f"{k} {int(v[0]):,}" for k, v in table["call"].items()))
    print("  counts:", ", ".join(f"{k} {int(v[0]):,}" for k, v in table["count"].items()))
    ops = sorted(((int(v[0]), k) for k, v in table["op"].items()), reverse=True)
    print("  leading opcodes:", ", ".join(f"{k} {n:,}" for n, k in ops[:12]))
    allocs = sorted(((int(v[1]), int(v[0]), k) for k, v in table["allocation"].items()), reverse=True)
    print("  allocations by kind (kind, count, bytes):", ", ".join(f"{k} {n:,} {b:,}" for b, n, k in allocs[:8]))
    print("  ", *(l for l in out.splitlines() if l.startswith("peak,")))
    print("  live at peak (kind, records, bytes):",
          ", ".join(f"{k} {v[0]} {v[1]}" for k, v in sorted(table["live"].items(), key=lambda kv: -int(kv[1][1]))[:8]))
    baselines = json.loads((WORK / "baselines.json").read_text())
    for engine, command in (("first", [WORK / "g1-first", job, "10", "source", ".first.mjs", "1", "stats"]),
                            ("hermes", [WORK / "g1-hermes", job, "10", "bytecode", ".hbc", "1", "stats"])):
        if engine not in baselines:
            continue
        stats = subprocess.run(command, cwd=WORK, text=True, capture_output=True, check=True).stdout
        (RESULTS / f"stats-{engine}-{job}.csv").write_text(stats)
        print(f"  {engine}:", ", ".join(f"{r[1]} {r[2]}" for r in csv.reader(stats.splitlines())
                                         if r[2] not in ("0", "")))
(RESULTS / "counts.json").write_text(json.dumps(counted, indent=1) + "\n")
