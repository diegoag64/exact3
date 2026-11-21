"""Check what a Linux browser asks the kernel to keep for the byte store."""

import os
import re
import subprocess
import sys
import tempfile
from collections import Counter, defaultdict, deque
from dataclasses import dataclass
from pathlib import Path

from calibration_trace import SYNCS, WRITES, backing_files, missing, read_calls, read_operations, record, within


# The raw files the fixture flushes: the two slots and the five pool files the host hands
# out. Every name is made at the first open: the two slots and the module's pool.
FLUSHED = set(range(7))


@dataclass(frozen=True)
class Entry:
    number: int
    path: str
    opening: object
    index_writes: tuple


@dataclass(frozen=True)
class Write:
    enter: int
    exit: int
    path: str
    offset: int
    size: int


def index_entries(engine, calls, operations, openings):
    entries = {}
    for op in operations:
        if op.name != "create":
            continue
        opening = openings[op.file]
        if engine == "chromium":
            # The origin and path mappings both have to survive to reach a file.
            updates = [call for call in calls if call.exit <= op.stop and re.search(
                r"/(?:Origins|Paths)/\d+\.log$", call.paths[-1]
            )]
        else:
            updates = [call for call in within(calls, op.start, op.stop)
                       if call.paths[-1].endswith("/metadata.sqlite")]
        latest = {call.paths[-1]: call for call in updates if call.name in WRITES and call.result > 0}
        entries[op.file] = Entry(op.file, opening.paths[-1], opening, tuple(latest.values()))
    return entries


def issued_writes(calls, paths):
    positions = {}
    writes = []
    for call in calls:
        path = call.paths[-1]
        if path not in paths or call.result < 0:
            continue
        if call.name == "pwrite64":
            requested, offset = map(int, call.args.rsplit(", ", 2)[-2:])
        elif call.name in {"lseek", "write", "close"}:
            descriptor = (path, call.args.split("<", 1)[0])
            if call.name == "lseek":
                positions[descriptor] = call.result
                continue
            if call.name == "close":
                positions.pop(descriptor, None)
                continue
            if descriptor not in positions:
                raise ValueError(f"unpositioned backing-file write on {path}")
            offset = positions[descriptor]
            requested = int(call.args.rsplit(", ", 1)[1])
            positions[descriptor] += call.result
        elif call.name in WRITES:
            raise ValueError(f"unrecognized write shape {call.name} on {path}")
        else:
            continue
        if call.result > requested:
            raise ValueError(f"invalid write size on {path}")
        writes.append(Write(call.enter, call.exit, path, offset, call.result))
    return writes


def failures(operations, entries, writes, calls):
    errors = []
    syncs = [call for call in calls if call.name in SYNCS and call.result == 0]
    by_path = defaultdict(deque)
    for write in writes:
        by_path[write.path].append(write)
    pending = defaultdict(list)
    named = set()
    for op in operations:
        if op.name in {"create", "remove"} and op.request != "first-open":
            # The host makes its names at the first open and holds numbered files in them.
            errors.append(f"{op.name} of file {op.file} in {op.request}, after the first open")
        if op.name not in {"write", "flush"}:
            continue
        if op.result != 0:
            errors.append(f"{op.name} {op.file} refused in {op.request}")
            continue
        entry = entries[op.file]
        pieces = by_path[entry.path]
        if op.name == "write":
            start, size = op.args
            offset, issued = start, None
            while offset < start + size and pieces:
                part = pieces[0]
                if part.enter < op.start or part.offset != offset or not 0 < part.size <= start + size - offset:
                    break
                pieces.popleft()
                if offset != start and offset % 4096:
                    errors.append(f"write {op.file} split inside a 4096-byte unit at {offset}")
                offset += part.size
                issued = max(issued or 0, part.exit)
            pending[op.file].append(issued if offset == start + size else None)
            continue

        # A sync must return inside the import, on the numbered backing file itself.
        sync = next((call for call in reversed(within(syncs, op.start, op.stop))
                     if call.paths == (entry.path,)), None)
        if sync is None:
            errors.append(f"flush {op.file} has no completed file sync")
        elif any(issued is None or issued > sync.enter for issued in pending[op.file]):
            errors.append(f"write {op.file} was unissued at flush")
        pending[op.file].clear()

        if op.file not in named:
            # The fixture's flushed files are the two slots and the pool files the
            # host handed out, all named at the first open. Check both links to each name.
            named.add(op.file)
            parent = entry.path.rsplit("/", 1)[0]
            if not any(call.paths == (parent,) for call in within(syncs, entry.opening.exit, op.stop)):
                errors.append(f"name {op.file} lacks a backing-directory sync")
            if not entry.index_writes or any(
                not any(call.paths == update.paths for call in within(syncs, update.exit, op.stop))
                for update in entry.index_writes
            ):
                errors.append(f"name {op.file} lacks a name-index sync")

    for file, issued in pending.items():
        if None in issued:
            errors.append(f"write {file} was never issued")
    for path, pieces in by_path.items():
        if pieces:
            errors.append(f"{len(pieces)} unexplained kernel writes to {path}")
    return errors


def names(entries, pool):
    # The first open makes the two slots and the module's pool, and nothing else.
    if len(entries) != 2 + pool:
        return [f"{len(entries)} names were made for the two slots and a pool of {pool}"]
    return []


def check(directory, engine, pool):
    calls = read_calls(directory)
    operations, replies = read_operations(directory, calls)
    openings = backing_files(calls, operations)
    entries = index_entries(engine, calls, operations, openings)
    writes = issued_writes(calls, {entry.path for entry in entries.values()})
    flushed = {op.file for op in operations if op.name == "flush" and op.result == 0}
    # The store's one write of 1,050,664 bytes at 8,240 is a pool file's bytes from 12,336,
    # which the host issues as a piece ending on a unit boundary and the rest. A write in a
    # pool file's first 4,096 bytes is the pool's own, the unit of the reply's one step.
    split_probe = [op.args for op in operations
                   if op.request == "split-large" and op.name == "write" and op.args[0] >= 4096]
    if (flushed != FLUSHED or not any(op.name == "truncate" for op in operations) or
            split_probe != [(12336, 1048528), (1060864, 2136)]):
        raise ValueError(f"incomplete fixture coverage: flushed files {sorted(flushed)}, large write {split_probe}")
    errors = failures(operations, entries, writes, calls) + names(entries, pool)
    counts = Counter(op.name for op in operations)
    print(f"{engine} calibration checked {counts['flush']} flushes, {counts['write']} file-layer writes, "
          f"{len(writes)} kernel writes, and {len(flushed)} flushed names of {len(entries)}", flush=True)
    for error in errors:
        print(f"{engine}: {error}", flush=True)
    return errors


ENGINES = ("chromium", "firefox")


def hourly(required=(), missing=missing, record=record, check=check):
    # The engines a run must have are the unit's row's (`EXACT_STORE_ENGINES`): a required
    # engine that did not run is a failure, with why and the command that installs it.
    # Any other missing browser is a skipped reading. A launched browser has to satisfy
    # the rules, even if its build was previously observed to violate one.
    errors = []
    ran = []

    def fail(engine, message):
        print(f"error: {message}", flush=True)
        errors.append((engine, message))

    for engine in required:
        if engine not in ENGINES:
            fail(engine, f"EXACT_STORE_ENGINES names {engine}, which is none of {ENGINES}")
    with tempfile.TemporaryDirectory(prefix="exact-store-calibration-") as directory:
        for engine in ENGINES:
            try:
                reason = missing(engine)
                if reason and engine in required:
                    fail(engine, f"{engine} is required (EXACT_STORE_ENGINES) and did not run: {reason}")
                elif reason:
                    print(f"{engine} calibration did not run: {reason}", flush=True)
                if reason:
                    continue
                path = Path(directory) / engine
                reading = record(path, engine, "check")
                ran.append(f"{engine} ({reading['version']})")
                errors.extend((engine, error) for error in check(path, engine, reading["pool"]))
            except (OSError, ValueError, subprocess.SubprocessError) as error:
                message = f"{engine} calibration failed: {error}"
                print(message, flush=True)
                errors.append((engine, message))
    print(f"byte store calibration: ran {', '.join(ran) or 'no engine'}; "
          f"required {', '.join(required) or 'none'}", flush=True)
    if errors:
        # Every name the fixture flushes is made at the first open; a later one is its own failure.
        if all(error.startswith("name ") for _, error in errors):
            print("error: the recorded syncs leave the first open's names unverified", flush=True)
        return 1
    return 0 if ran else 77


if __name__ == "__main__":
    sys.exit(hourly(tuple(filter(None, os.environ.get("EXACT_STORE_ENGINES", "").split(",")))))
