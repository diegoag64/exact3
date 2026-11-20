"""Read the Linux strace recording of the release worker and its numbered files."""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import time
from collections import Counter
from dataclasses import dataclass
from pathlib import Path


TRACE_CALLS = (
    "%file,close,fcntl,fstat,fsync,fdatasync,ftruncate,lseek,msync,syncfs,"
    "write,writev,pwrite64,pwritev,pwritev2,unshare,seccomp"
)
HEX = r"(?:\\x[\da-f]{2})*"
FD = re.compile(rf"<({HEX})>")
DESCRIPTOR = re.compile(rf"\d+<({HEX})>")
QUOTED = re.compile(rf'"({HEX})"')
RETURN = re.compile(r"^(\w+)\((.*)\) = (-?\d+)(.*?) <([\d.]+)>$")
RESUME = re.compile(r"^<\.\.\. (\w+) resumed>(.*)$")
CHROME_FILES = re.compile(r"Default/File System/\d+/t/\d+/\d+")
FIREFOX_FILES = re.compile(r"storage/default/[^/]+/fs/[A-Z2-7]{2}/[A-Z2-7]{52}")
O_EXCL = "O_CREAT|O_EXCL"
SYNCS = {"fsync", "fdatasync"}
WRITES = {"write", "writev", "pwrite64", "pwritev", "pwritev2"}


def unhex(value):
    return bytes.fromhex(value.replace("\\x", ""))


def ns(stamp):
    whole, _, fraction = stamp.partition(".")
    return int(whole) * 1_000_000_000 + int(fraction.ljust(9, "0"))


@dataclass(frozen=True)
class Call:
    enter: int
    exit: int
    name: str
    paths: tuple
    result: int
    args: str
    # The thread that made the call, and the path `strace -yy` prints for the descriptor the
    # call is made on: empty where its first argument is not a descriptor on a kept path.
    thread: str = ""
    descriptor: str = ""

    def payload(self):
        match = QUOTED.search(self.args)
        if not match or self.args[match.end():].startswith("..."):
            raise ValueError(f"incomplete payload in {self.name} {self.paths}")
        return unhex(match[1])

    def positioned_write(self):
        if self.name != "pwrite64":
            raise ValueError(f"unrecognized write shape {self.name} on {self.paths}")
        data = self.payload()
        size, at = map(int, self.args.rsplit(", ", 2)[-2:])
        if len(data) != size or self.result > size:
            raise ValueError(f"invalid write size in {self.name} {self.paths}")
        return at, data[:self.result]

    def describe(self):
        path = self.paths[-1]
        if self.name == "pwrite64":
            size, at = self.args.rsplit(", ", 2)[-2:]
            return f"{self.name}({path}, {size} B, {at}) = {self.result}"
        if self.name in SYNCS:
            return f"{self.name}({path}) = {self.result}"
        args = QUOTED.sub('"<bytes>"', FD.sub("<fd>", self.args))
        if self.name in {"fstat", "newfstatat", "statx"}:
            args = re.sub(r"\{.*\}", "{…}", args)
        return f"{self.name}({args}) on {' -> '.join(self.paths)} = {self.result}"


@dataclass(frozen=True)
class Operation:
    request: str
    name: str
    file: int
    start: int
    stop: int
    args: tuple
    result: int


def read_calls(directory):
    base = str(directory.resolve())

    def kept(value):
        path = os.fsdecode(unhex(value)).removesuffix(" (deleted)")
        if path.startswith(base + "/"):
            path = path[len(base) + 1:]
        elif path.startswith("/") and "/profile/" in path:
            # Playwright can pass the worktree's symlink spelling to the browser.
            path = os.path.relpath(os.path.realpath(path), base)
        if path == "markers" or path.startswith(("profile/Default/File System", "profile/storage/default/")):
            return path
        return ""

    pending = {}
    calls = []
    with (directory / "trace").open() as lines:
        for line in lines:
            pid, time, raw = line.rstrip().split(" ", 2)
            raw = raw.lstrip()
            enter = ns(time)
            resumed = RESUME.fullmatch(raw)
            if raw.endswith(" <unfinished ...>"):
                pending[pid] = (raw.removesuffix(" <unfinished ...>"), enter)
                continue
            if resumed:
                prefix, enter = pending.pop(pid)
                raw = prefix + resumed[2]
            match = RETURN.fullmatch(raw)
            if not match:
                continue
            name, args, result, tail, duration = match.groups()
            paths = []
            candidates = [*FD.findall(args), *FD.findall(tail)]
            if name not in WRITES | {"read", "pread64"}:
                candidates.extend(QUOTED.findall(args))
            for value in candidates:
                path = kept(value)
                if path and path not in paths:
                    paths.append(path)
            if paths:
                stop = ns(time) if resumed else enter + ns(duration)
                on = DESCRIPTOR.match(args)
                calls.append(Call(enter, stop, name, tuple(paths), int(result), args, pid, kept(on[1]) if on else ""))
    return sorted(calls, key=lambda call: call.enter)


# A name is made asynchronously, and the worker makes several together. A file call is
# synchronous: nothing else the worker does falls between its markers.
NAMING = {"create", "remove"}


def read_operations(directory, calls):
    markers = [call for call in calls if call.name == "write" and call.paths == ("markers",)]
    events = [json.loads(call.payload()) for call in markers]
    if events != [json.loads(line) for line in (directory / "markers").read_text().splitlines()]:
        raise ValueError("strace missed worker markers")
    return pair(markers, events)


# The file calls the worker makes for no request: its own maintenance, after a reply.
OWN = "worker"


def pair(markers, events):
    """Pairs the worker's markers into file calls and names each by its request.

    The page marks a request before it posts it and a reply when it arrives. The worker
    marks its file calls and each reply as it posts it, so its markers are in the order
    it worked. A file call between a request's marker and its `posted` is that request's,
    or maintenance the worker owed before it served the request. One after `posted` is
    the worker's own. The page's markers fall anywhere among the worker's.
    """
    request, posted, begin, naming = None, True, None, {}
    operations, replies = [], {}
    for call, (kind, *event) in zip(markers, events, strict=True):
        key = tuple(event[:2])
        if kind == "request" and request is None:
            request, posted = event[0], False
        elif kind == "posted" and not posted and begin is None and not naming:
            posted = True
        elif kind == "begin" and begin is None and key not in naming:
            if event[0] in NAMING:
                naming[key] = (call, event)
            else:
                begin = (call, event)
        elif kind == "end" and (begin and tuple(begin[1][:2]) == key or begin is None and key in naming):
            start, (name, file, *args) = naming.pop(key) if begin is None else begin
            label = OWN if posted else request
            operations.append(Operation(label, name, file, start.exit, call.enter, tuple(args), event[2]))
            begin = None
        elif kind == "reply" and request == event[0] and posted and event[1]:
            replies[request] = call.enter
            request = None
        else:
            raise ValueError(f"unexpected worker marker {kind} {event}, in {request}")
    if request is not None or begin is not None or naming or not operations or "close-recovered" not in replies:
        raise ValueError("worker script did not reach the final close")
    return operations, replies


def backing_path(path):
    relative = path.removeprefix("profile/")
    return bool(CHROME_FILES.fullmatch(relative) or FIREFOX_FILES.fullmatch(relative))


def within(calls, start, stop):
    return [call for call in calls if start <= call.enter and call.exit <= stop]


# The file calls that make a traced kernel call in both browsers: `fstat` for a length, a
# write, `ftruncate`, and `fdatasync` or `fsync` for a flush. A read's `pread64` or `read`
# is not traced.
TRACED = {"len", "write", "truncate", "flush"}


def own_calls(calls, operation, threads=None):
    """The kernel calls inside a file call that are made on a backing file's descriptor, by these threads or any."""
    return [call for call in within(calls, operation.start, operation.stop)
            if backing_path(call.descriptor) and (threads is None or call.thread in threads)]


def file_threads(calls, operations):
    """The threads that make every descriptor call on a backing file inside some traced file call.

    In Chromium that is the worker's own thread. In Firefox the worker waits while a thread
    of its process's stream transport pool makes the calls, and the pool does not always
    give the same thread. A thread the browser uses for a call of its own falls inside a
    file call only beside one of these, and so is not taken for one.
    """
    threads = set()
    for operation in operations:
        inside = {call.thread for call in own_calls(calls, operation)} if operation.name in TRACED else ()
        if len(inside) == 1:
            threads |= inside
    return threads


def backing_files(calls, operations):
    """Pair each numbered create with its backing file's one O_EXCL open, by the file's descriptor.

    The worker opens its handles together, so the order of the kernel's opens says nothing
    about which name each is for. A file call is synchronous and on one handle, and its
    kernel calls are made on that handle's descriptor by a thread that makes file calls.
    So a file call's own kernel calls are those inside its interval that such a thread
    makes on a descriptor, and the path `strace -yy` prints for that descriptor is the
    name's backing file. A call inside the interval by another thread, or one that names
    a file by path, is the browser's own and pairs nothing.
    """
    threads = file_threads(calls, operations)
    touched, first = {}, {}
    for operation in operations:
        if operation.name in NAMING:
            continue
        first.setdefault(operation.file, operation.start)
        touched.setdefault(operation.file, set()).update(
            call.descriptor for call in own_calls(calls, operation, threads))
    files = {}
    for operation in operations:
        if operation.name != "create":
            continue
        paths = sorted(touched.get(operation.file, ()))
        shared = sorted(file for file, other in touched.items() if file != operation.file and other & set(paths))
        if len(paths) != 1 or shared or operation.file in files:
            raise ValueError(f"cannot pair numbered create {operation.file} with one backing file: "
                             f"its file calls reach {paths}, shared with files {shared}")
        openings = [
            call for call in calls
            if call.name in {"open", "openat", "openat2"} and call.result >= 0 and
            O_EXCL in call.args and call.paths[-1] == paths[0]
        ]
        if len(openings) != 1 or not operation.start <= openings[0].enter or openings[0].exit > first[operation.file]:
            raise ValueError(f"cannot pair numbered create {operation.file} with one backing open")
        files[operation.file] = openings[0]
    return files


def describe(directory):
    calls = read_calls(directory)
    operations, replies = read_operations(directory, calls)
    files = backing_files(calls, operations)
    indexed = Counter((call.name, call.paths[-1].rsplit("/", 1)[-1])
                      for call in calls if call.name in SYNCS and call.result == 0)
    print(f"{len(operations)} file imports and name operations; {len(replies)} worker replies")
    for file, entry in files.items():
        print(f"create {file}: {entry.describe()}")
    for operation in operations:
        path = files[operation.file].paths[-1]
        matches = within(calls, operation.start, operation.stop)
        if operation.name != "create":
            matches = [call for call in matches if path in call.paths and call.name != "close"]
        else:
            matches = [call for call in matches if call.name in SYNCS or call == files[operation.file] or
                       call.name == "write" and any("/Paths/" in path for path in call.paths)]
        if operation.name in {"read", "len"} and operation.request not in {"strict-1", "reopen"}:
            continue
        print(f"{operation.request} {operation.name} {operation.file} {operation.args} -> {operation.result}")
        for call in matches:
            print("  " + call.describe())
    print(f"successful sync calls: {dict(indexed)}")


DRIVER = Path(__file__).with_name("calibration-browser.mjs")


def missing(engine):
    if sys.platform != "linux":
        return "needs Linux"
    if not shutil.which("strace"):
        return "strace is missing"
    if not shutil.which("bun"):
        return "Bun is missing"
    probe = subprocess.check_output(["bun", DRIVER, engine, "--probe"], text=True, timeout=15)
    return json.loads(probe)


def record(directory, engine, mode):
    directory = directory.resolve()
    directory.mkdir()
    env = dict(os.environ)
    env.setdefault("CHROME_NO_SANDBOX", "1")
    command = [
        "strace", "-f", "--kill-on-exit", "-ttt", "-T", "-yy", "-xx", "-s", "65536", "-e", "signal=none",
        "-e", f"trace={TRACE_CALLS}", "-o", directory / "trace", "bun", DRIVER, engine, directory, mode,
    ]
    started = time.monotonic()
    with (directory / "summary").open("w") as summary:
        subprocess.run(command, env=env, stdout=summary, timeout=120, check=True)
    result = json.loads((directory / "summary").read_text())
    result.update({
        "kernel": os.uname().release,
        "blockBytes": os.statvfs(directory).f_frsize,
        "seconds": round(time.monotonic() - started, 3),
    })
    if engine == "chromium":
        result["chromiumSandbox"] = env["CHROME_NO_SANDBOX"] == "0"
    (directory / "summary").write_text(json.dumps(result) + "\n")
    print(json.dumps(result))
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--record", choices=["chromium", "firefox"])
    parser.add_argument("--full", action="store_true", help="exercise intermediate run flushes")
    args = parser.parse_args()
    if args.record:
        reason = missing(args.record)
        if reason:
            print(f"{args.record} calibration did not run: {reason}")
            sys.exit()
        record(args.directory, args.record, "full" if args.full else "short")
    describe(args.directory)
