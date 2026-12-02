"""Capture two eight-group readings of the forest or the 64,000-cube cells."""
from array import array
import math
import argparse
import hashlib
import json
import subprocess
import time
from pathlib import Path
from statistics import median

from frame_gate import METRICS, PATHS, QUOTED, Measure
from frames import MODES, agreement, load, record, samples, sequence

ONES = tuple(bin(byte).count("1") for byte in range(256))


def capture(directory, name, command):
    output = directory / (name + ".txt")
    with output.open("w") as out, (directory / (name + ".log")).open("w") as err:
        subprocess.run(command, stdout=out, stderr=err, check=True)
    return output


def forest_probe(path, name):
    rows, pixels, projections = [], [], []
    coverage = bytearray()
    poses = {tick: array("f") for tick in (100, 101, 400)}
    with path.open() as lines:
        for line in lines:
            kind, *row = line.split()
            if kind == "equal_pixels":
                pixels.extend(map(int, row))
            elif kind == "pose":
                tick, slot = map(int, row[:2])
                values = list(map(float, row[2:]))
                if tick not in poses or slot != len(poses[tick]) // 10 or len(values) != 10 or not all(map(math.isfinite, values)):
                    raise ValueError("invalid submitted pine pose")
                poses[tick].extend(values)
            elif kind == "projection":
                matrix = list(map(float, row[1:]))
                if len(matrix) != 16 or not all(map(math.isfinite, matrix)):
                    raise ValueError("invalid submitted colour projection")
                projections.append((int(row[0]), *matrix))
            elif kind == "coverage":
                if len(row) != 1 or len(row[0]) != 320:
                    raise ValueError("need every pixel of the field scanline")
                coverage.extend(bytes.fromhex(row[0]))
            elif kind == "field":
                tick, retained, camera, *cascades = map(int, row)
                if retained != 250_000 or len(cascades) != 3 or not all(0 < n <= retained for n in [camera, *cascades]):
                    raise ValueError(f"invalid draw counts at tick {tick}")
                if name in ("base", "unopted") and any(n != retained for n in [camera, *cascades]):
                    raise ValueError(f"the unopted field omitted a pine at tick {tick}")
                if name in ("opted", "pass1") and (camera > 5000 or sum(cascades) > 15000):
                    raise ValueError(f"field draw ceiling exceeded at tick {tick}: {camera}, {sum(cascades)}")
                rows.append((tick, camera, *cascades))
            else:
                raise ValueError(f"unexpected probe line in {path}")
    sequence(rows)
    if name in ("opted", "pass1") and pixels != [1280 * 720]:
        raise ValueError("need the complete target to agree with keep_all")
    if [p[0] for p in projections] != list(range(100, 401)) or any(len(p) != 250000 * 10 for p in poses.values()):
        raise ValueError("need all submitted poses at ticks 100, 101 and 400 and every measured colour projection")
    if len(coverage) != 1280 * 720 // 8 or not 0 < sum(ONES[b] for b in coverage) < 1280 * 720:
        raise ValueError("need the foreground coverage of every scanline")
    return {"max_camera": max(r[1] for r in rows), "max_cascades": max(sum(r[2:]) for r in rows),
            "poses": poses, "projection": projections, "coverage": coverage}


def forest_agreement(reference, sample):
    for a, b in zip(reference["projection"], sample["projection"]):
        if any(abs(x-y) > 0.00003 for x,y in zip(a,b)):
            raise ValueError(f"field projection differs at tick {a[0]}: {a} / {b}")
    a, b = reference["coverage"], sample["coverage"]
    if a != b:
        differences = sum(ONES[x ^ y] for x, y in zip(a, b))
        raise ValueError(f"field silhouette differs at {differences} pixels")
    for tick in (100, 101, 400):
        a, b = reference["poses"][tick], sample["poses"][tick]
        for i in range(0, len(a), 10):
            p, q = a[i:i+10], b[i:i+10]
            sign = -1 if sum(p[j]*q[j] for j in range(3,7)) < 0 else 1
            if any(abs(x - y * (sign if 3 <= j < 7 else 1)) > 0.0001 for j,(x,y) in enumerate(zip(p,q))):
                raise ValueError(f"submitted pine {i//10} differs at tick {tick}: {list(p)} / {list(q)}")


def cell(directory, paths, forest):
    directory.mkdir()
    evidence = {}
    for name, command in paths.items():
        path = capture(directory, name + "-probe", command(True))
        evidence[name] = forest_probe(path, name) if forest else record(path)
    if forest:
        for name in paths:
            forest_agreement(evidence["predecessor"], evidence[name])
        print(directory.name, {k: (v["max_camera"], v["max_cascades"]) for k,v in evidence.items()}, flush=True)
    else:
        for path in list(paths)[1:]:
            agreement(64000, directory.name, evidence["predecessor"], evidence[path])

    groups, loads = [], []
    limit = 4 if forest else 6
    for j in range(1, 9):
        group = {}
        before = load()
        deadline = time.monotonic() + 600
        while before >= limit:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                print(directory, "group", j, "load stayed above admission", before, flush=True)
                (directory / "load-refusal.json").write_text(json.dumps({"group": j, "load": before}))
                break
            time.sleep(min(5, remaining))
            before = load()
        if before >= limit:
            break
        order = list(paths) if j % 2 else list(reversed(paths))
        for repeat in [False, True]:
            for name in order:
                suffix = "repeat" if repeat else "primary"
                f = capture(directory, f"{name}-{j}-{suffix}", paths[name](False))
                group[name, repeat] = tuple(map(median, samples(record(f)["sample"])))
        groups.append(group)
        loads.append([before, load()])
        (directory / "loads.json").write_text(json.dumps(loads))
        print(directory.name, "group", j, "load", loads[-1], flush=True)

    if not groups:
        return {}
    results = {}
    pairs = [(b, h) for b in ["predecessor", "base"] for h in ["opted", "unopted"]]
    pairs.append(("unopted", "opted"))
    if "pass1" in paths:
        pairs.append(("pass1", "opted"))
    for base, head in pairs:
        groups_for_gate = [dict(g) for g in groups]
        for g in groups_for_gate:
            for repeat in [False, True]:
                g[PATHS[0], repeat] = g[base, repeat]
        for clock in QUOTED:
            m = Measure(groups_for_gate, head, clock, "robust")
            result = {"reasons": list(m.reasons), "groups": len(groups)}
            if len(groups) != 8:
                result["reasons"].append("incomplete_groups")
            if not m.below:
                result.update(ratio=float(m.pair.median), span=list(map(float, m.pair.full)),
                              middle=list(map(float, m.pair.interval)), ms=[median(v)/1e6 for v in m.primary])
            results[f"{head}/{base} {METRICS[clock]}"] = result
    (directory / "qualification.json").write_text(json.dumps(results, indent=2))
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cell", choices=["forest", "cubes"])
    parser.add_argument("target", type=Path)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--pass1", type=Path, help="opted forest binary from the previous reading")
    parser.add_argument("--base", type=Path, required=True, help="release comparison binary from the starting commit")
    args = parser.parse_args()
    forest = args.cell == "forest"
    bins = {"predecessor": args.target / "compare-frame-exact2", "opted": args.target / "compare-frame-exact3-release"}
    bins.update(base=args.base, unopted=bins["opted"])
    if forest and args.pass1:
        bins["pass1"] = args.pass1
    args.archive.mkdir()
    hashes = {name: hashlib.sha256(path.read_bytes()).hexdigest() for name, path in bins.items()}
    (args.archive / "builds.json").write_text(json.dumps(hashes, indent=2))
    readings = []
    for reading in [1, 2]:
        directory = args.archive / str(reading)
        directory.mkdir()
        result = {}
        for mode in (["0", "16"] if forest else MODES):
            def command(name, probe):
                if forest:
                    option = ["unopted"] if name in ("base", "unopted") else []
                    return [bins[name], "field-250k-forest", mode, "probe" if probe else "samples", *option]
                lighting = [] if name == "predecessor" else ["lit-cull" if name == "opted" else "lit"]
                return [bins[name], "draw-probe" if probe else "draw-samples", "64000", mode, *lighting]
            paths = {name: lambda probe, n=name: command(n, probe) for name in bins}
            result[mode] = cell(directory / mode, paths, forest)
        readings.append(result)
    qualify(readings, forest)


def qualify(readings, forest):
    passed = True
    for mode, measures in readings[0].items():
        for name, a in measures.items():
            b = readings[1][mode].get(name)
            if b is None:
                passed = False
                print(mode, name, "second reading incomplete")
                continue
            qualifies = not (a["reasons"] or b["reasons"]) and 0.9 <= b["ratio"]/a["ratio"] <= 1.1
            if forest and name.startswith("opted/predecessor "):
                ceiling = 0.5 if "CPU" in name else 1.0
                qualifies = qualifies and max(a["ratio"], b["ratio"]) <= ceiling
            if forest and name.startswith("opted/pass1 "):
                qualifies = qualifies and max(a["ratio"], b["ratio"]) <= 1.1
            passed &= qualifies
            print(mode, name, "qualified" if qualifies else "unqualified", a, b)

    if any(not measures or any(m["groups"] != 8 for m in measures.values())
           for reading in readings for measures in reading.values()):
        raise SystemExit("load admission left an incomplete reading")

    if not passed:
        raise SystemExit("paired readings did not qualify")


if __name__ == "__main__":
    main()
