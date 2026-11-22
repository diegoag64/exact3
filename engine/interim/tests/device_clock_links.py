"""Check the five device link maps against an earlier device build."""

import argparse
from collections import Counter
import json
from pathlib import Path
import re
import subprocess


PRODUCTS = {
    "hello": "hello",
    "notes": "notes",
    "images": "apple-images",
    "navigation": "apple-navigation",
    "list": "apple-list",
}
# Clockless is the type parameter of ordinary HTTP bookkeeping.
CLOCK = re.compile(r"clock(?!less)|deadline|timer|(?:^|::|_)wake", re.IGNORECASE)


def read_map(path):
    text = None
    live = False
    symbols = []
    for line in path.read_text(errors="replace").splitlines():
        fields = line.split()
        if len(fields) == 4 and fields[2:] == ["__TEXT", "__text"]:
            offset, size = (int(field, 16) for field in fields[:2])
            text = (offset, size)
        if line.startswith("# ") and line.endswith(":"):
            live = line == "# Symbols:"
        if not live or not line.startswith("0x"):
            continue
        address, size, symbol = line.split("\t", 2)
        if text and text[0] <= int(address, 16) < text[0] + text[1]:
            name = symbol.split("]", 1)[1].strip()
            symbols.append((name, int(size, 16)))
    assert text and symbols, f"{path} needs a live __TEXT,__text map"
    names = subprocess.run(
        ["rustfilt"], input="\n".join(name for name, _ in symbols),
        text=True, check=True, stdout=subprocess.PIPE,
    ).stdout.splitlines()
    assert len(names) == len(symbols), f"demangling lost symbols from {path}"
    routines = Counter()
    for name, (_, size) in zip(names, symbols):
        name = re.sub(r"\.llvm\.[0-9A-Fa-f]+$", "", name)
        routines[name] += size
    return text[1], routines


def new_clock_routines(before, after):
    return {name: size for name, size in after.items()
            if size and CLOCK.search(name) and not before[name]}


def inspect(control, lane, seed):
    failures = []
    plans = json.loads((lane / "products.json").read_text())
    for name, product in PRODUCTS.items():
        timers = plans[name]["timers"]
        path = Path(f"device-{product}-release") / "link.map"
        before_size, before = read_map(control / path)
        after_size, after = read_map(lane / path)
        if seed and product == "apple-images":
            after["Interim::clock_step::seed"] = 4
        new = new_clock_routines(before, after)
        print(f"{product} ({timers} timers) text: {before_size} -> {after_size} ({after_size - before_size:+})")
        for name, size in sorted(after.items()):
            if size and CLOCK.search(name):
                source = "added" if name in new else f"was {before[name]}"
                print(f"  {size:>6} {name} ({source})")
        if not timers and new:
            failures.append(f"{product} links new clock routines: {new}")
    return failures


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("control", type=Path)
    parser.add_argument("lane", type=Path)
    parser.add_argument("--seed", action="store_true")
    options = parser.parse_args()
    failures = inspect(options.control, options.lane, options.seed)
    if failures:
        raise SystemExit("\n".join(failures))
