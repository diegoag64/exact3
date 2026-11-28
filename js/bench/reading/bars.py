"""Check one LLP 1189 Linux bar against a completed reading; exit nonzero when it misses.

Usage: bars.py <bar> [results directory, default target/js-reading/results]
Bars: throughput, seam, launch, snapshot-size, memory.
"""
import json
from pathlib import Path
import sys

bar = sys.argv[1]
results = Path(sys.argv[2] if len(sys.argv) > 2 else "target/js-reading/results")
summary = json.loads((results / "summary.json").read_text())
cells, ratios = summary["cells"], summary["ratios"]
misses = []


def cell(engine, label, kind):
    key = f"{engine}/{label}/{kind}"
    if key not in cells:
        raise SystemExit(f"{bar}: the reading lacks {key}")
    return cells[key]["median"]


def floor(name, value, limit):
    print(f"{name}: {value:.4f} against {limit}")
    if value < limit:
        misses.append(name)


if bar == "throughput":
    first, hermes = ratios["first"], ratios["hermes"]
    floor("G1 J1 / first", first["j1"], 1.0)
    floor("G1 J1 / Hermes", hermes["j1"], 0.5)
    for job in ("j3-4", "j7"):
        floor(f"G1 {job} / first", first[job], 0.8)
        floor(f"G1 {job} / Hermes", hermes[job], 0.5)
    floor("G2 mean / first", first["G2"], 1.3)
    for job in ("j1-1", "j1-2", "j1-4", "j3-4", "j4", "j5", "j6", "j7"):
        floor(f"G2 {job} / first", first[job], 0.9)
        floor(f"G2 {job} / Hermes", hermes[job], 0.6)
elif bar == "seam":
    for n in (512, 4096):
        seam = f"j2-{n}-seam-warm"
        for leg in ("in", "out"):
            ms = cell("exact", seam, leg)
            print(f"J2 {n} {leg}: {ms:.3f} ms against 1 ms")
            if ms > 1:
                misses.append(f"J2 {n} {leg}")
        bridge, json_path, host = (cell("exact", seam, "bridge_total"), cell("exact", seam, "json_total"),
                                   cell("hermes", seam, "host_total"))
        print(f"J2 {n} transform: {bridge:.3f} ms, JSON {json_path:.3f} ms, Hermes host objects {host:.3f} ms")
        if not bridge < min(json_path, host):
            misses.append(f"J2 {n} transform")
elif bar == "launch":
    for job in ("j8-512", "j8-1400"):
        snapshot, evaluation = cell("exact", job, "snapshot"), cell("exact", job, "eval")
        bytecode = cell("hermes", job, "bytecode")
        print(f"{job}: snapshot {snapshot:.3f} ms, evaluation {evaluation:.3f} ms, Hermes bytecode {bytecode:.3f} ms")
        if not snapshot < bytecode:
            misses.append(f"{job} snapshot")
        if evaluation > 1.5 * bytecode:
            misses.append(f"{job} evaluation")
elif bar == "snapshot-size":
    for job, sizes in json.loads((results / "sizes.json").read_text()).items():
        print(f"{job}: Brotli {sizes['brotli']} B against {sizes['bytecode']} + 262144 B")
        if sizes["brotli"] > sizes["bytecode"] + 262144:
            misses.append(job)
elif bar == "memory":
    memory = json.loads((results / "memory.json").read_text())
    for job in ("j4", "j5"):
        # Like for like: every engine from bytecode compiled before the measured process,
        # Exact at the design's 64 MiB heap limit.
        row = {r["engine"]: r for r in memory["rows"] if r["job"] == job
               and r["compiled"] == "before, separately" and r["heap_mib"] in (None, 64)}
        exact, hermes = row["exact"], row["hermes"]
        if not exact["completes"]:
            print(f"{job}: Exact does not complete at 64 MiB ({exact['error']})")
            misses.append(job)
            continue
        print(f"{job}: above the process baseline Exact {exact['above_kib']} KiB, Hermes {hermes['above_kib']} KiB")
        if exact["above_kib"] > hermes["above_kib"]:
            misses.append(job)
else:
    raise SystemExit(f"unknown bar {bar}; name throughput, seam, launch, snapshot-size or memory")
print(f"{bar}: {'misses ' + ', '.join(misses) if misses else 'holds'}")
sys.exit(1 if misses else 0)
