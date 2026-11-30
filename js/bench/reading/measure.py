"""Collect checked samples in rotating engine order, refuse a missing or mislabelled leg, and summarize."""
from collections import defaultdict
import argparse
import csv
import json
import math
import os
from pathlib import Path
from statistics import geometric_mean, median
import subprocess
import sys

parser = argparse.ArgumentParser()
for label in ("work", "exact", "results"):
    parser.add_argument(label, type=Path)
parser.add_argument("jobs", nargs="*")
parser.add_argument("--before", nargs=2, type=Path, metavar=("BINARY", "INPUT_DIR"))
args = parser.parse_args()
WORK, EXACT, RESULTS = (getattr(args, k).resolve() for k in ("work", "exact", "results"))
RESULTS.mkdir()
CPU = os.environ.get("BENCH_CPU", str(max(os.sched_getaffinity(0))))
SAMPLES = int(os.environ.get("BENCH_SAMPLES", "11"))
HEAP_MIB = os.environ.setdefault("EXACT_JS_HEAP_MIB", "64")
if SAMPLES <= 0:
    raise ValueError("BENCH_SAMPLES must be positive")
JOBS = ("empty", "j1-1", "j1-2", "j1-4", "j2-512", "j2-4096", "j3-1", "j3-4",
        "j4", "j5", "j6", "j7", "j8-512", "j8-1400", "package")
BASELINES = tuple(json.loads((WORK / "baselines.json").read_text()))
ENGINES = ("exact", *BASELINES)
if args.before:
    BEFORE, BEFORE_WORK = (p.resolve() for p in args.before)
    ENGINES = ("exact", "before", *BASELINES)
    (RESULTS / "comparison.json").write_text(json.dumps({
        "runner": str(BEFORE), "work": str(BEFORE_WORK)
    }) + "\n")
EXACT_SEAM = (("in", "in"), ("out", "out"), ("json_in", "json_in"), ("json_out", "json_out"),
              ("bridge", "bridge_total"), ("json", "json_total"))
HERMES_SEAM = ("in", "out", "host_total")


def commands(engine, job, mode):
    """(label, command, the kinds its rows must carry, in order)."""
    if engine == "before":
        engine, exe = "exact", BEFORE
    else:
        exe = EXACT if engine == "exact" else WORK / f"g1-{engine}"
    if job == "empty":
        return [(job, [exe, job], ["process", "realm"])]
    if job.startswith("j8-"):
        if engine == "exact":
            return [(job, [exe, job, "0", leg], [kind])
                    for leg, kind in (("eval", "eval"), ("snapshot", "snapshot"))]
        if engine == "hermes":
            # The lean VM js/hermes-sys links runs bytecode and has no compiler.
            return [(job, [exe, job, "0", "bytecode", ".hbc"], ["bytecode"])]
        return [(job, [exe, job, "0", "source", ".first.mjs"], ["eval"]),
                (job, [exe, job, "0", "bytecode", ".qbc"], ["bytecode"])]
    calls = "0" if mode == "cold" else "10"
    seam = job + "-seam-" + mode
    if engine == "exact":
        result = [(job, [exe, job, calls], [mode])]
        if job.startswith("j2-"):
            result += [(seam, [exe, job, calls, leg], [kind]) for leg, kind in EXACT_SEAM]
        return result
    binary = engine == "hermes"
    form = ["bytecode", ".hbc"] if binary else ["source", ".first.mjs"]
    result = [(job, [exe, job, calls, *form], [mode])]
    if binary and job.startswith("j2-"):
        result += [(seam, [exe, "host-seam", job[3:], calls, leg], [leg]) for leg in HERMES_SEAM]
    return result


def expected():
    """Every (engine, label, kind) a complete reading holds."""
    keys = set()
    for job in selected:
        for mode in modes(job):
            for engine in ENGINES:
                for label, _, kinds in commands(engine, job, mode):
                    keys.update((engine, label, kind) for kind in kinds)
    return keys


def modes(job):
    return ("cold",) if job.startswith("j8-") or job == "empty" else ("cold", "warm")


failures = {}
rows = defaultdict(list)
selected = args.jobs or JOBS
print(f"heap limit {HEAP_MIB} MiB for Exact; {SAMPLES} samples a cell on CPU {CPU}", flush=True)
for job in selected:
    for i in range(SAMPLES):
        for mode in modes(job) if i % 2 == 0 else reversed(modes(job)):
            for offset in range(len(ENGINES)):
                engine = ENGINES[(i + offset) % len(ENGINES)]
                for label, command, kinds in commands(engine, job, mode):
                    key = (engine, label, mode, tuple(command))
                    if key in failures:
                        continue
                    try:
                        run = subprocess.run(["taskset", "-c", CPU, *command], cwd=BEFORE_WORK if engine == "before" else WORK,
                                             text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                             timeout=120)
                        if run.returncode:
                            raise RuntimeError(f"status {run.returncode}: {run.stderr.strip()[:1200]}")
                        raw = list(csv.reader(run.stdout.splitlines()))
                        if [r[0] for r in raw] != kinds or any(len(r) != 5 for r in raw):
                            raise ValueError(f"expected rows {kinds}, read {run.stdout.strip()[:400]!r}")
                        for kind, time, load, rss, charge in raw:
                            rows[engine, label, kind].append((float(time), float(load), int(rss), int(charge)))
                        with (RESULTS / f"{engine}-{label}.csv").open("a") as output:
                            output.write(run.stdout)
                    except (RuntimeError, ValueError, subprocess.TimeoutExpired) as err:
                        failures[key] = str(err)
                        print("refused", engine, label, mode, err, flush=True)
    print(f"collected {job}", flush=True)

missing = sorted(k for k in expected() if len(rows.get(k, ())) != SAMPLES)
for key in missing:
    print("incomplete", *key, len(rows.get(key, ())), "of", SAMPLES, flush=True)

summary = {"samples": SAMPLES, "heap_mib": int(HEAP_MIB), "cells": {}, "ratios": {}}
print("engine,workload,leg,n,median_ms,low_ms,high_ms,max_rss_kib,max_charge_b,load_low,load_high")
for key, values in sorted(rows.items()):
    timings, loads, rss, charge = zip(*values)
    summary["cells"]["/".join(key)] = {"median": median(timings), "low": min(timings),
                                       "high": max(timings), "rss": max(rss), "charge": max(charge),
                                       "load": [min(loads), max(loads)]}
    print(",".join(map(str, (*key, len(timings), median(timings), min(timings), max(timings),
                              max(rss), max(charge), min(loads), max(loads)))))
cells = summary["cells"]
for baseline in BASELINES:
    ratios = {}
    for job in JOBS:
        for mode in ("cold", "warm"):
            a, b = cells.get(f"{baseline}/{job}/{mode}"), cells.get(f"exact/{job}/{mode}")
            if a and b:
                ratio = a["median"] / b["median"]
                print(f"{job} {mode} vs {baseline}: {math.floor(ratio * 10000) / 10000:.4f}")
                if mode == "warm":
                    ratios[job] = ratio
    shapes = ("j1-1", "j1-2", "j1-4")
    if all(k in ratios for k in shapes):
        ratios["j1"] = geometric_mean(ratios[k] for k in shapes)
        print(f"j1 warm vs {baseline}: {ratios['j1']:.6f}")
    for name, keys in (("G1 companion", ("j1", "j3-1", "j7")),
                       ("G1", ("j1", "j3-4", "j7")),
                       ("G2", ("j1", "j3-4", "j4", "j5", "j6", "j7"))):
        if all(k in ratios for k in keys):
            ratios[name] = geometric_mean(ratios[k] for k in keys)
            print(f"{name} vs {baseline}: {ratios[name]:.6f}")
        else:
            print(f"{name} vs {baseline}: missing {', '.join(k for k in keys if k not in ratios)}")
    summary["ratios"][baseline] = ratios
(RESULTS / "summary.json").write_text(json.dumps(summary, indent=1) + "\n")
if failures or missing:
    sys.exit(1)
