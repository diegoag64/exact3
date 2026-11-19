"""Restore Chromium profiles cut from a short release-worker calibration trace."""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
from collections import Counter
from dataclasses import dataclass, field
from pathlib import Path
from urllib.parse import urlsplit

from calibration_trace import DRIVER, SYNCS, WRITES, backing_files, backing_path, read_calls, read_operations


ROOT = "profile/Default/File System"
UNIT = 4096
SECTOR = 512


def put(bytes_, at, data):
    end = at + len(data)
    if end > len(bytes_):
        bytes_.extend(bytes(end - len(bytes_)))
    bytes_[at:end] = data


@dataclass
class File:
    live: bytearray = field(default_factory=bytearray)
    stable: bytes = b""
    pending: list = field(default_factory=list)

    def flushed(self):
        self.stable = bytes(self.live)
        self.pending.clear()


class Image:
    def __init__(self):
        self.live = {}
        self.strict = {}
        self.journal = {}
        self.directories = set()
        self.positions = {}

    def apply(self, call):
        name, path = call.name, call.paths[-1]
        if name in {"open", "openat", "openat2"} and "O_CREAT" in call.args:
            self.live.setdefault(path, File())
            if "O_TRUNC" in call.args:
                self.live[path].live.clear()
                self.live[path].pending.clear()
            self.positions[path, str(call.result)] = len(self.live[path].live) if "O_APPEND" in call.args else 0
        elif name in {"mkdir", "mkdirat"}:
            self.directories.add(path)
        elif name in {"unlink", "unlinkat"}:
            self.live.pop(path, None)
        elif name in {"rename", "renameat", "renameat2"}:
            old, new = call.paths
            self.live[new] = self.live.pop(old)
        elif name in SYNCS:
            if path in self.directories:
                for names in (self.strict, self.journal):
                    for entry in list(names):
                        if str(Path(entry).parent) == path and entry not in self.live:
                            del names[entry]
                    names.update((entry, file) for entry, file in self.live.items() if str(Path(entry).parent) == path)
            elif path in self.live:
                self.live[path].flushed()
                self.journal[path] = self.live[path]
        elif name == "ftruncate":
            size = int(call.args.rsplit(", ", 1)[1])
            file = self.live[path]
            del file.live[size:]
            file.live.extend(bytes(size - len(file.live)))
        elif name in WRITES:
            if name == "pwrite64":
                at, data = call.positioned_write()
            elif name == "write":
                fd = path, call.args.split("<", 1)[0]
                at = self.positions[fd]
                data = call.payload()[:call.result]
                self.positions[fd] += len(data)
            else:
                raise ValueError(f"unhandled {name} in Chromium profile")
            file = self.live[path]
            put(file.live, at, data)
            file.pending.append((call.exit, at, data))
        elif name in {"msync", "syncfs", "truncate", "rmdir"}:
            raise ValueError(f"unhandled {name} in Chromium profile")

    def bytes(self, names, index_live=False):
        result = {path: file.stable for path, file in names.items()}
        if index_live:
            # One survival choice for unflushed browser metadata. The numbered
            # backing entries and their content still follow the selected model.
            result.update((path, bytes(file.live)) for path, file in self.live.items() if not backing_path(path))
        return result


def tears(file):
    _, start, data = file.pending[-1]
    end = start + len(data)
    extent = max(end, len(file.stable))
    whole = bytearray(file.stable)
    put(whole, start, data)
    yield "whole-pending-write", bytes(whole)
    for page in range(start // UNIT * UNIT, end, UNIT):
        zero = bytearray(file.stable)
        zero.extend(bytes(extent - len(zero)))
        length = min(page + UNIT, extent) - page
        zero[page:page + length] = bytes(length)
        yield f"zero-unit-{page}", bytes(zero)
        first, last = max(page, start), min(page + UNIT, end)
        unit = bytearray(file.stable)
        put(unit, first, data[first - start:last - start])
        yield f"keep-unit-{page}", bytes(unit)
        gap = (first // SECTOR + 1) * SECTOR
        if gap + SECTOR < last:
            partial = bytearray(whole)
            old = file.stable[gap:gap + SECTOR]
            partial[gap:gap + SECTOR] = old.ljust(SECTOR, b"\0")
            yield f"old-sector-{gap}", bytes(partial)
    for boundary in range((start // SECTOR + 1) * SECTOR, end, SECTOR):
        prefix = bytearray(file.stable)
        put(prefix, start, data[:boundary - start])
        yield f"stop-sector-{boundary}", bytes(prefix)


def checkpoints(ops, replies):
    points = [
        ("first-open", 0, 0), ("strict-1", 1, 1),
        ("relaxed-1", 1, 2), ("strict-100", 102, 102),
        ("relaxed-100", 102, 202), ("strict-large", 204, 204),
        ("relaxed-tail", 204, 205), *((label, 204, 205) for label in rewrite(ops, replies).values()),
        ("strict-after-publish", 206, 206), ("close-recovered", 206, 206),
    ]
    before = next(op.stop for op in ops if op.request == "strict-large" and op.name == "write")
    return sorted([(replies[label], label, minimum, maximum) for label, minimum, maximum in points]
                  + [(before, "strict-large-before-flush", 102, 204)])


def rewrite(ops, replies):
    """Name the maintenance steps to cut at by what each did, since their numbers follow the layout."""
    steps = [label for label in replies if label.startswith("maintain-")]
    did = {label: {(op.name, op.file < 2) for op in ops if op.request == label and op.name not in {"len", "read"}}
           for label in steps}
    slices = [label for label in steps[1:] if did[label] == {("write", False)}]
    flushed = [label for label in steps[1:] if did[label] == {("flush", False)}]
    published = [label for label in steps[1:] if ("write", True) in did[label]]
    reclaimed = [label for label in steps[1:] if ("truncate", False) in did[label]]
    if len(slices) < 2 or [len(flushed), len(published), len(reclaimed)] != [1, 1, 1]:
        raise ValueError(f"the recording's maintenance is not one freeze, rewrite, publish and reclaim: {did}")
    return {"early": slices[1], "middle": slices[len(slices) // 2], "flushed": flushed[0],
            "published": published[0], "reclaimed": reclaimed[0]}


def install_profiles(recording, output):
    calls = read_calls(recording)
    operations, replies = read_operations(recording, calls)
    openings = backing_files(calls, operations)
    number = {call.paths[-1]: file for file, call in openings.items()}
    # The names in the order the browser made their backing files, whichever the worker asked for first.
    order = sorted(openings.values(), key=lambda call: call.enter)
    rank = {call.paths[-1]: position for position, call in enumerate(order)}
    mutations = iter(sorted((call for call in calls if call.result >= 0 and call.paths[-1].startswith(ROOT + "/")),
                            key=lambda call: call.exit))
    next_call = next(mutations, None)
    image = Image()
    cases = []
    seen = set()
    # The browser's name index as the first open left it. The host makes no name after.
    aged = None

    def save(model, variant, state):
        key = label, model, tuple(sorted(state.items()))
        if key in seen:
            return
        seen.add(key)
        profile = output / str(len(cases))
        shutil.copytree(recording / "profile", profile, symlinks=True)
        subtree = profile / ROOT.removeprefix("profile/")
        shutil.rmtree(subtree)
        for path, data in state.items():
            file = profile / path.removeprefix("profile/")
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_bytes(data)
        cases.append({"point": label, "model": model, "variant": variant, "minimum": minimum, "maximum": maximum})

    steps = rewrite(operations, replies)
    for time, label, minimum, maximum in checkpoints(operations, replies):
        while next_call and next_call.exit <= time:
            image.apply(next_call)
            next_call = next(mutations, None)
        strict = image.bytes(image.strict)
        journal = image.bytes(image.journal)
        indexed = image.bytes(image.journal, index_live=True)
        save("strict", "drop-unsynced", strict)
        save("journal", "drop-unsynced", journal)
        save("journal", "keep-index", indexed)
        if label == "first-open":
            aged = {path: bytes(file.live) for path, file in image.live.items() if not backing_path(path)}
        # The first open's names taken as durable: every backing file with its synced bytes
        # alone, under the index of that moment.
        save("aged", "first-open-names",
             {**{path: file.stable for path, file in image.live.items() if backing_path(path)}, **aged})
        if label in {"strict-1", steps["middle"], steps["published"], "close-recovered"}:
            live = {path: bytes(file.live) for path, file in image.live.items()}
            save("control", "keep-live", live)
            if label == "strict-1":
                # Raw file 2 is pool file `p0`, which holds the first log after the host's unit.
                log = next(path for path, file in number.items() if file == 2)
                save("seed", "drop-acknowledged-record", {**live, log: live[log][:2 * UNIT]})
        if label in {steps["middle"], "close-recovered"}:
            # The first open's names reaching the disk in the order they were made, and only
            # some of them: the path log as it stood when the next backing file was made, and
            # the backing files made by then.
            for last, following in enumerate(order[1:]):
                state = {path: data for path, data in live.items() if rank.get(path, 0) <= last}
                for path in state:
                    if re.search(r"/Paths/\d+\.log$", path):
                        state[path] = image.live[path].stable + b"".join(
                            data for exit, at, data in image.live[path].pending if exit <= following.enter)
                save("names", f"first-{last + 1}", state)
        pending = [(path, file) for path, file in image.live.items()
                   if path in number and path in indexed and file.pending]
        if pending:
            path, file = max(pending, key=lambda entry: entry[1].pending[-1][0])
            for variant, data in tears(file):
                save("journal", f"file-{number[path]}-{variant}", {**indexed, path: data})
    # The syscall replay has to reconstruct the actual on-disk OPFS subtree.
    while next_call:
        image.apply(next_call)
        next_call = next(mutations, None)
    real = {str(path.relative_to(recording)): path.read_bytes()
            for path in (recording / ROOT).rglob("*") if path.is_file()}
    replayed = {path: bytes(file.live) for path, file in image.live.items()}
    if real != replayed:
        difference = sorted(path for path in real.keys() | replayed.keys() if real.get(path) != replayed.get(path))
        raise ValueError(f"OPFS replay does not match the clean shutdown: {difference}")
    print(f"clean shutdown byte comparison matched {len(real)} OPFS backing and index files", flush=True)
    return cases


def run(recording, output):
    recording, output = recording.resolve(), output.resolve()
    summary = json.loads((recording / "summary").read_text())
    if summary["engine"] != "chromium" or summary["rows"] != 206:
        raise ValueError("use a short Chromium calibration recording")
    output.mkdir()
    cases = install_profiles(recording, output)
    (output / "plan.json").write_text(json.dumps({"port": urlsplit(summary["origin"]).port, "cases": cases}))
    env = dict(os.environ)
    env.setdefault("CHROME_NO_SANDBOX", "1")
    with (output / "results.jsonl").open("w") as log:
        subprocess.run(["bun", DRIVER, "chromium", output, "replay"], stdout=log, env=env, check=True, timeout=180)
    outcomes = [json.loads(line) for line in (output / "results.jsonl").read_text().splitlines()]
    if len(outcomes) != len(cases):
        raise ValueError("the browser did not reopen every profile")
    seeds = [case for case in outcomes if case["model"] == "seed"]
    if len(seeds) != 1 or (seeds[0]["status"], seeds[0].get("rows")) != ("lost", 0):
        raise ValueError(f"recovery oracle missed the deleted acknowledged record: {seeds}")
    print("seed: deleted acknowledged record yielded zero rows, refused by recovery oracle")
    clean = True
    for model in ("strict", "journal", "names", "control", "aged"):
        counts = Counter(case["status"] for case in outcomes if case["model"] == model)
        print(f"{model}: {dict(counts)}")
        first = next((case for case in outcomes if case["model"] == model and
                      (case["status"] not in {"whole", "missing-file"} or
                       model in {"control", "aged"} and case["status"] != "whole")), None)
        if first:
            print(f"{model} first failure: {json.dumps(first)}")
            clean = False
    return clean


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("recording", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    sys.exit(0 if run(args.recording, args.output) else 1)
