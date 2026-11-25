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
sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().with_name("tests")))
from tls_fixture import configure_tls

REPEATS = 15
MODES = ("hostless_cold", "hostless_warm", "browser_cold", "browser_warm")

def counts_qualify(counts):
    return set(counts) == set(MODES) and all(n == REPEATS for n in counts.values())

# The probe is copied into the sandbox. Its Python is measurement machinery;
# neither the bootstrap nor the toolchain requires Python at run time.
PROBE = r'''
import json, os, pathlib, re, shutil, subprocess, sys, time
root = pathlib.Path(sys.argv[1]); config = json.loads((root / "config.json").read_text())
app = root / config["app"]; cache = root / "cache"; stages = {}; results = {}
bootstrap = root / "exact-bootstrap"
def run(stage, words):
    start = time.perf_counter()
    try:
        p = subprocess.run([str(bootstrap), str(app), config["origin"], str(cache), "--", *words, "--json"], cwd=app, text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=60)
        results[stage] = {"exit": p.returncode, "stdout": p.stdout, "stderr": p.stderr}
        for name, size, elapsed in re.findall(r"part=(\w+) fetched_bytes=(\d+) elapsed_ns=(\d+)", p.stderr):
            stages["part_" + name] = int(elapsed) / 1e9
    except subprocess.TimeoutExpired:
        results[stage] = {"exit": 124, "stdout": "", "stderr": "stage exceeded 60 seconds"}
    stages[stage] = time.perf_counter() - start
    return results[stage]
start = time.perf_counter()
assert all(shutil.which(name) is None for name in ("rustc", "cargo", "cc"))
fetch = run("fetch_verify_unpack", ["version"])
bundle = cache / config["hash"]
if fetch["exit"] == 0:
    t = time.perf_counter()
    for src in (bundle / ("examples/" + config["example"])).iterdir(): shutil.copyfile(src, app / src.name)
    manifest = json.loads((app / "app.json").read_text()); manifest["toolchain"] = "sha256:" + config["hash"]
    (app / "app.json").write_text(json.dumps(manifest))
    stages["copy_app"] = time.perf_counter() - t
    opened = run("open", ["open", "web", config["url"]] if config["browser"] else ["open", "/"])
    run("verify", ["verify"])
    if not config["browser"]:
        page = root / (config["app"] + "-page")
        run("web_build", ["--static-web", "build", str(app), "--out", str(page)])
        index = page / "index.html"
        results["page"] = {"matches": index.is_file() and "Hello world" in index.read_text()}
    if config["browser"] and opened["exit"] == 0:
        shown = run("show", ["show", "web", *([config["test_id"]] if config["test_id"] else [])])
        result = json.loads(shown["stdout"])
        results["shown_text"] = {"matches": config["text"] in result.get("result", {}).get("texts", [])}
    run("close", ["close"])
    if not config["browser"]:
        installed = {p.name for p in cache.iterdir() if p.is_dir()}
        results["core_only"] = {"matches": installed == {config["hash"]}}
stages["total"] = time.perf_counter() - start
(root / (config["app"] + "-result.json")).write_text(json.dumps({"stages": stages, "results": results}))
'''

def sandbox(root):
    """Deny checkout reads, while allowing only this run and system runtime files."""
    libc = ctypes.CDLL(None, use_errno=True)
    create, add, restrict = 444, 445, 446  # Linux x86_64 Landlock syscalls.
    refer = 1 << 13  # The bootstrap commits an archive from staging to its cache.
    handled = refer | (refer - 1)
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
    allowed += [(Path(p), readonly) for p in ("/usr", "/lib", "/lib64", "/etc", "/proc", "/sys")]
    allowed += [(Path("/dev"), handled & ~refer)]
    # A present browser is a platform prerequisite, outside the toolchain.
    chrome = os.environ.get("CHROME")
    if chrome:
        allowed.append((Path(chrome).resolve().parent, readonly))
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
    if len(sys.argv) not in (3, 4) or (len(sys.argv) == 4 and sys.argv[3] != "notes-control"):
        raise SystemExit("Use python3 toolchain/reading.py ORIGIN HASH")
    control = len(sys.argv) == 4
    ps = shutil.which("ps")
    if not ps:
        raise SystemExit("toolchain.ps-missing: install the platform ps command for process lease identity")
    curl = shutil.which("curl")
    if not curl:
        raise SystemExit("toolchain.origin-downloader: install a TLS-enabled curl")
    origin = Path(sys.argv[1]).resolve(); digest = sys.argv[2]
    if digest == "packed":
        digest = json.loads((origin / "pack.json").read_text())["hash"]
    if len(digest) != 64 or any(c not in "0123456789abcdef" for c in digest):
        raise SystemExit("toolchain.pin-invalid: pass the archive's lowercase SHA-256 hash")
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Origin, directory=str(origin)))
    with tempfile.TemporaryDirectory() as tls:
        certificate = configure_tls(server, Path(tls)).read_bytes()
    server.transferred = 0
    server.requests = 0
    thread = threading.Thread(target=server.serve_forever, daemon=True); thread.start()
    url = f"https://127.0.0.1:{server.server_port}"
    output = {"browser_example": "notes" if control else "hello", "runs": {mode: [] for mode in MODES}, "origin": "loopback HTTPS", "strace": True,
              "checkout_denied": True, "compiler_execs": 0, "stage_failures": {}}
    # Session socket claims append a PID and nanoseconds; keep their parent short.
    working = Path.home() / ".etr"
    working.mkdir(parents=True, exist_ok=True)
    try:
        for repeat in range(REPEATS):
          for leg in ("hostless", "browser"):
            with tempfile.TemporaryDirectory(prefix="r-", dir=working) as tmp:
                root = Path(tmp)
                for directory in ("home", "minimal-bin", "tmp"):
                    (root / directory).mkdir()
                ca = root / "tls-cert.pem"
                ca.write_bytes(certificate)
                env = {"HOME": str(root / "home"), "PATH": str(root / "minimal-bin"),
                       "TMPDIR": str(root / "tmp"), "LANG": "C.UTF-8", "CURL_CA_BUNDLE": str(ca)}
                if os.environ.get("CHROME"):
                    env["CHROME"] = str(Path(os.environ["CHROME"]).resolve())
                assert all(shutil.which(name, path=env["PATH"]) is None for name in ("rustc", "cargo", "cc"))
                (root / "minimal-bin/curl").symlink_to(Path(curl).resolve())
                if leg == "browser":
                    shutil.copyfile(ps, root / "minimal-bin/ps")
                    (root / "minimal-bin/ps").chmod(0o755)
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
                move_canary = ("import os\n"
                               "os.rename('home/canary', 'tmp/canary')\n"
                               "print(open('tmp/canary').read(), end='')")
                positive = subprocess.run([sys.executable, "-c", move_canary], cwd=root, env=env,
                                          capture_output=True, preexec_fn=lambda: sandbox(root), timeout=10)
                if positive.returncode or positive.stdout != b"allowed":
                    raise RuntimeError("sandbox denies a rename between its own working directories")
                for mode, app_name in (("cold", "app-a"), ("warm", "app-b")):
                    app = root / app_name; app.mkdir()
                    (app / "app.json").write_text(json.dumps({"name": "Hello", "toolchain": "sha256:" + digest}))
                    (root / "config.json").write_text(json.dumps({"app": app_name, "hash": digest, "origin": url,
                        "browser": leg == "browser", "example": "notes" if leg == "browser" and control else "hello",
                        "url": "/missing" if leg == "browser" and control else "/",
                        "test_id": "not-found-title" if control else None, "text": "Page not found" if control else "Hello world"}))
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
                                  exec_count=len(executed), compiler_execs=len(forbidden),
                                  platform_ps_execs=sum('/minimal-bin/ps"' in line and '= -1' not in line for line in executed))
                    result["stages"]["bootstrap_copy"] = bootstrap_s if mode == "cold" else 0
                    result["stages"]["total"] += result["stages"]["bootstrap_copy"]
                    if mode == "warm" and (result["http_bytes"] or result["http_requests"]):
                        raise RuntimeError("the second app fetched an already cached pin")
                    if result["results"]["fetch_verify_unpack"]["exit"]:
                        raise RuntimeError(result["results"]["fetch_verify_unpack"])
                    for stage, value in result["results"].items():
                        if value.get("exit", 0) or not value.get("matches", True):
                            key = leg + "_" + mode + ":" + stage
                            output["stage_failures"][key] = output["stage_failures"].get(key, 0) + 1
                    if leg == "hostless" and not result["results"].get("core_only", {}).get("matches"):
                        raise RuntimeError("a hostless run fetched an unused part")
                    if leg == "browser" and not result["results"].get("shown_text", {}).get("matches"):
                        key = leg + "_" + mode + ":show"
                        output["stage_failures"][key] = output["stage_failures"].get(key, 0) + 1
                    output["runs"][leg + "_" + mode].append(result)
            print(f"reading {repeat + 1}/{REPEATS}", file=sys.stderr, flush=True)
    finally:
        server.shutdown(); server.server_close(); thread.join()
    output["summary"] = {}
    output["accepted_runs"] = {mode: sum(all(v.get("exit", 0) == 0 and v.get("matches", True) for v in r["results"].values()) and (not mode.startswith("browser") or r["results"].get("shown_text", {}).get("matches", False)) for r in readings) for mode, readings in output["runs"].items()}
    for mode, readings in output["runs"].items():
        output["summary"][mode] = {stage: summary([r["stages"][stage] for r in readings]) for stage in readings[0]["stages"]}
    archive_bytes = (origin / f"{digest}.tar.gz").stat().st_size
    output["archive_bytes"] = archive_bytes
    output["fetch_20_mbps_s"] = archive_bytes * 8 / 20_000_000
    pack = json.loads((origin / "pack.json").read_text())
    output["parts"] = {name: {"bytes": part["archive_bytes"], "fetch_20_mbps_s": part["archive_bytes"] * 8 / 20_000_000} for name, part in pack["parts"].items()}
    for mode, readings in output["runs"].items():
        output["summary"][mode]["http_bytes"] = summary([r["http_bytes"] for r in readings])
        output["summary"][mode]["total_at_20_mbps"] = summary([r["stages"]["total"] + r["http_bytes"] * 8 / 20_000_000 for r in readings])
    output["accepted_run_floor"] = REPEATS
    output["reading_passed"] = not output["stage_failures"] and counts_qualify(output["accepted_runs"])
    output["verified_hello"] = output["reading_passed"] and not control
    output["web_60s_bar"] = output["verified_hello"] and output["summary"]["browser_cold"]["total"]["p50_s"] <= 60
    (origin / ("reading-notes-control.json" if control else "reading.json")).write_text(json.dumps(output, indent=2) + "\n")
    print(json.dumps({k: v for k, v in output.items() if k != "runs"}, indent=2))
    if not output["reading_passed"]:
        raise SystemExit(1)

if __name__ == "__main__":
    main()
