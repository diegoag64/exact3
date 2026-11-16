#!/usr/bin/env python3
"""Fifteen local cold and warm starts without Rust or source-tree access."""
import ctypes
import functools
import http.server
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parent.parent

# The probe is copied into the sandbox. Its Python is measurement machinery;
# neither the bootstrap nor the toolchain requires Python at run time.
PROBE = r'''
import json, os, pathlib, shutil, subprocess, sys, time
root = pathlib.Path(sys.argv[1]); config = json.loads((root / "config.json").read_text())
app = root / config["app"]; cache = root / "cache"; stages = {}; results = {}
def run(stage, argv):
    start = time.perf_counter()
    try:
        p = subprocess.run(argv, cwd=app, text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=60)
        results[stage] = {"exit": p.returncode, "stdout": p.stdout, "stderr": p.stderr}
    except subprocess.TimeoutExpired:
        results[stage] = {"exit": 124, "stdout": "", "stderr": "stage exceeded 60 seconds"}
    stages[stage] = time.perf_counter() - start
    return results[stage]
start = time.perf_counter()
assert all(shutil.which(name) is None for name in ("rustc", "cargo", "cc"))
bootstrap = root / "exact-bootstrap"
fetch = run("fetch_verify_unpack", [str(bootstrap), str(app), config["origin"], str(cache), "--", "version", "--json"])
bundle = cache / config["hash"]; bins = bundle / "bin"
if fetch["exit"] == 0:
    t = time.perf_counter()
    for src in (bundle / "examples/hello").iterdir(): shutil.copyfile(src, app / src.name)
    manifest = json.loads((app / "app.json").read_text()); manifest["toolchain"] = "sha256:" + config["hash"]
    (app / "app.json").write_text(json.dumps(manifest))
    stages["copy_hello"] = time.perf_counter() - t
    os.environ["PATH"] = str(bins) + os.pathsep + os.environ["PATH"]
    assert all(shutil.which(name) is None for name in ("rustc", "cargo", "cc"))
    run("open", [str(bins / "exact"), "open", "/", "--json"])
    run("verify", [str(bins / "exact"), "verify", "--json"])
    run("web_build", [str(bins / "exact-static-web"), "build", str(app), "--out", str(root / (config["app"] + "-page")), "--json"])
    run("close", [str(bins / "exact"), "close", "--json"])
    page = root / (config["app"] + "-page/index.html")
    results["page"] = {"exists": page.is_file(), "hello": page.is_file() and "Hello world" in page.read_text()}
stages["total"] = time.perf_counter() - start
(root / (config["app"] + "-result.json")).write_text(json.dumps({"stages": stages, "results": results}))
'''

def sandbox(root):
    """Deny checkout reads, while allowing only this run and system runtime files."""
    libc = ctypes.CDLL(None, use_errno=True)
    create, add, restrict = 444, 445, 446  # Linux x86_64 Landlock syscalls.
    handled = (1 << 13) - 1
    readonly = (1 << 0) | (1 << 2) | (1 << 3)
    class Rules(ctypes.Structure):
        _fields_ = [("handled", ctypes.c_uint64)]
    class Beneath(ctypes.Structure):
        _pack_ = 1
        _fields_ = [("allowed", ctypes.c_uint64), ("parent", ctypes.c_int32)]
    def checked(result):
        if result < 0:
            raise OSError(ctypes.get_errno(), "Landlock is required for the empty-machine reading")
        return result
    checked(libc.prctl(38, 1, 0, 0, 0))
    rules = Rules(handled)
    fd = checked(libc.syscall(create, ctypes.byref(rules), ctypes.sizeof(rules), 0))
    allowed = [(root, handled)]
    allowed += [(Path(p), readonly) for p in ("/usr/lib", "/usr/lib64", "/usr/local/lib", "/lib", "/lib64", "/etc", "/proc", "/sys")]
    allowed += [(Path("/dev"), handled)]
    allowed += [(Path(p).resolve(), (1 << 0) | (1 << 2)) for p in (sys.executable, "/usr/bin/strace", "/bin/cat")]
    for path, access in allowed:
        if not path.exists():
            continue
        parent = os.open(path, os.O_PATH | os.O_CLOEXEC)
        rule = Beneath(access, parent)
        checked(libc.syscall(add, fd, 1, ctypes.byref(rule), 0))
        os.close(parent)
    checked(libc.syscall(restrict, fd, 0))
    os.close(fd)

class Origin(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        self.server.requests += 1
        path = Path(self.translate_path(self.path))
        if path.is_file():
            self.server.transferred += path.stat().st_size
        super().do_GET()
    def log_message(self, *args):
        pass

def summary(values):
    return {"p50_s": statistics.median(values), "min_s": min(values), "max_s": max(values)}

def main():
    if len(sys.argv) != 3:
        raise SystemExit("Use python3 toolchain/reading.py ORIGIN HASH")
    origin = Path(sys.argv[1]).resolve(); digest = sys.argv[2]
    if digest == "packed":
        digest = json.loads((origin / "pack.json").read_text())["hash"]
    if len(digest) != 64 or any(c not in "0123456789abcdef" for c in digest):
        raise SystemExit("toolchain.pin-invalid: pass the archive's lowercase SHA-256 hash")
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Origin, directory=str(origin)))
    server.transferred = 0
    server.requests = 0
    thread = threading.Thread(target=server.serve_forever, daemon=True); thread.start()
    url = f"http://127.0.0.1:{server.server_port}"
    output = {"runs": {"cold": [], "warm": []}, "origin": "loopback HTTP", "strace": True,
              "checkout_denied": True, "compiler_execs": 0, "stage_failures": {}}
    try:
        for repeat in range(15):
            with tempfile.TemporaryDirectory(prefix="exact-toolchain-reading-") as tmp:
                root = Path(tmp)
                for directory in ("home", "minimal-bin", "tmp"):
                    (root / directory).mkdir()
                env = {"HOME": str(root / "home"), "PATH": str(root / "minimal-bin"),
                       "TMPDIR": str(root / "tmp"), "LANG": "C.UTF-8"}
                assert all(shutil.which(name, path=env["PATH"]) is None for name in ("rustc", "cargo", "cc"))
                copied = time.perf_counter()
                shutil.copyfile(origin / "exact-bootstrap", root / "exact-bootstrap")
                (root / "exact-bootstrap").chmod(0o755)
                bootstrap_s = time.perf_counter() - copied
                (root / "probe.py").write_text(PROBE)
                canary = subprocess.run(["/bin/cat", str(ROOT / "Cargo.toml")], env=env, capture_output=True,
                                        preexec_fn=lambda: sandbox(root), timeout=10)
                if canary.returncode == 0 or b"Permission denied" not in canary.stderr:
                    raise RuntimeError("checkout isolation canary failed")
                (root / "home/canary").write_text("allowed")
                positive = subprocess.run(["/bin/cat", str(root / "home/canary")], env=env, capture_output=True,
                                          preexec_fn=lambda: sandbox(root), timeout=10)
                if positive.returncode or positive.stdout != b"allowed":
                    raise RuntimeError("sandbox denies its own working files")
                for mode, app_name in (("cold", "app-a"), ("warm", "app-b")):
                    app = root / app_name; app.mkdir()
                    (app / "app.json").write_text(json.dumps({"name": "Hello", "toolchain": "sha256:" + digest}))
                    (root / "config.json").write_text(json.dumps({"app": app_name, "hash": digest, "origin": url}))
                    trace = root / f"{mode}.trace"
                    before_bytes, before_requests = server.transferred, server.requests
                    subprocess.run(["/usr/bin/strace", "-f", "-e", "trace=execve,openat", "-o", str(trace),
                                    sys.executable, str(root / "probe.py"), str(root)], env=env, cwd=root,
                                   preexec_fn=lambda: sandbox(root), check=True, timeout=180,
                                   stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
                    result = json.loads((root / f"{app_name}-result.json").read_text())
                    executed = [line for line in trace.read_text().splitlines() if "execve(" in line]
                    forbidden = [line for line in executed if any(f'/{name}"' in line for name in ("cargo", "rustc", "cc", "gcc", "clang", "rustup"))]
                    if forbidden:
                        raise RuntimeError(f"compiler executed: {forbidden}")
                    result.update(http_bytes=server.transferred-before_bytes, http_requests=server.requests-before_requests,
                                  exec_count=len(executed), compiler_execs=len(forbidden))
                    result["stages"]["bootstrap_copy"] = bootstrap_s if mode == "cold" else 0
                    result["stages"]["total"] += result["stages"]["bootstrap_copy"]
                    if mode == "warm" and (result["http_bytes"] or result["http_requests"]):
                        raise RuntimeError("the second app fetched an already cached pin")
                    if result["results"]["fetch_verify_unpack"]["exit"]:
                        raise RuntimeError(result["results"]["fetch_verify_unpack"])
                    for stage, value in result["results"].items():
                        if value.get("exit", 0):
                            key = mode + ":" + stage
                            output["stage_failures"][key] = output["stage_failures"].get(key, 0) + 1
                    output["runs"][mode].append(result)
            print(f"reading {repeat + 1}/15", file=sys.stderr, flush=True)
    finally:
        server.shutdown(); server.server_close(); thread.join()
    output["summary"] = {}
    for mode, readings in output["runs"].items():
        output["summary"][mode] = {stage: summary([r["stages"][stage] for r in readings]) for stage in readings[0]["stages"]}
    archive_bytes = (origin / f"{digest}.tar.gz").stat().st_size
    output["archive_bytes"] = archive_bytes
    output["fetch_20_mbps_s"] = archive_bytes * 8 / 20_000_000
    output["verified_hello"] = not output["stage_failures"] and all(r["results"].get("page", {}).get("hello") for mode in output["runs"].values() for r in mode)
    output["web_60s_bar"] = output["verified_hello"] and output["summary"]["cold"]["total"]["p50_s"] <= 60
    (origin / "reading.json").write_text(json.dumps(output, indent=2) + "\n")
    print(json.dumps({k: v for k, v in output.items() if k != "runs"}, indent=2))
    if not output["verified_hello"]:
        raise SystemExit(1)

if __name__ == "__main__":
    main()
