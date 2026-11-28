"""Build the baseline adapters from pinned inputs and write every engine's form of each workload."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile

ROOT = Path(__file__).resolve().parents[3]
HERE = Path(__file__).resolve().parent
WORK = Path(sys.argv[1]).resolve()
ARCHIVE = Path(os.environ["EXACT_JS_FIRST_ARCHIVE"]).resolve()
SOURCE = ROOT / "target/g1-first-src"
BUILD = ROOT / "target/g1-first"
VENDOR = ROOT / "target/g1-hermes-bundle"

# The first baseline as the reading uses it; a build that differs is refused.
FIRST = {
    "archive_sha256": "4e917eea3bb6051a0551fdd3aac45199ff705fa08920c15b824a08c5fbb032e4",
    "version": "0.10.1",
    "build_type": "Release",
    "library_flags": "-O3 -DNDEBUG",
    "assertions": "off",
    "allocator": "system malloc",
}
# The fixed wrappers around a workload's one body: Exact calls a module's
# exports; the first baseline and Hermes read its entry points from the global
# object, the first from a module and Hermes from a strict function.
EXPORTS = "\nexport {{ {} }};\n"
SCRIPT_PREFIX = '"use strict";\n(function () {\n'
SCRIPT_SUFFIX = "})();\n"


def run(*cmd, cwd=ROOT, **kwargs):
    return subprocess.run(cmd, cwd=cwd, check=True, **kwargs)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def first_baseline():
    """Unpack the pinned archive into a fresh tree, configure a fresh build, and record what it built."""
    if digest(ARCHIVE.read_bytes()) != FIRST["archive_sha256"]:
        raise SystemExit(f"{ARCHIVE}: SHA-256 differs from the pinned first-baseline archive")
    for path in (SOURCE, BUILD):
        shutil.rmtree(path, ignore_errors=True)
    SOURCE.mkdir(parents=True)
    with tarfile.open(ARCHIVE) as archive:
        archive.extractall(SOURCE, filter="data")
    (tree,) = [p for p in SOURCE.iterdir() if (p / "quickjs.h").is_file()]
    run("cmake", "-S", tree, "-B", BUILD, "-G", "Ninja", "-DCMAKE_BUILD_TYPE=Release",
        "-DCMAKE_EXPORT_COMPILE_COMMANDS=ON")
    run("cmake", "--build", BUILD, "--target", "qjs", "-j", os.environ.get("CARGO_BUILD_JOBS", "1"))
    header = (tree / "quickjs.h").read_text()
    version = ".".join(re.search(rf"#define QJS_VERSION_{part} (\d+)", header)[1]
                       for part in ("MAJOR", "MINOR", "PATCH"))
    cache = (BUILD / "CMakeCache.txt").read_text()
    build_type = re.search(r"^CMAKE_BUILD_TYPE:\w+=(.*)$", cache, re.M)[1]
    (command,) = [c["command"] for c in json.loads((BUILD / "compile_commands.json").read_text())
                  if c["file"].endswith("/quickjs.c")]
    flags = [f for f in command.split() if re.fullmatch(r"-O\w*|-DNDEBUG|-UNDEBUG|-g\w*", f)]
    symbols = run("nm", "-A", BUILD / "libqjs.a", capture_output=True, text=True).stdout
    built = {
        "archive_sha256": FIRST["archive_sha256"],
        "version": version,
        "build_type": build_type,
        "library_flags": " ".join(flags),
        "assertions": "off" if "-DNDEBUG" in flags else "on",
        "allocator": "mimalloc" if re.search(r"\bmi_malloc\b", symbols) else "system malloc",
    }
    (WORK / "first-build.json").write_text(json.dumps(built, indent=1) + "\n")
    differs = {k: (built[k], FIRST[k]) for k in FIRST if built[k] != FIRST[k]}
    if differs:
        raise SystemExit(f"first baseline differs from the pinned build: {differs}")
    print("first baseline", json.dumps(built))
    return tree


def metadata(prefix):
    outputs = VENDOR.glob("debug/build/hermes-lean-sys-*/output")
    values = {
        line.removeprefix(prefix)
        for path in outputs
        for line in path.read_text().splitlines()
        if line.startswith(prefix)
    }
    if len(values) != 1:
        raise ValueError(f"expected one Hermes bundle value for {prefix}: {values}")
    return Path(values.pop())


WORK.mkdir(parents=True, exist_ok=True)
tree = first_baseline()
run("c++", "-std=c++20", "-O3", "-DNDEBUG", "-I", tree,
    HERE / "native.cc", BUILD / "libqjs.a", "-ldl", "-pthread", "-lm", "-o", WORK / "g1-first")
compiler = metadata("cargo:rustc-env=HERMES_LEAN_HERMESC_PATH=")
run(compiler, "-version")
run("c++", "-std=c++20", "-O3", "-DNDEBUG", "-DHERMES",
    "-ffunction-sections", "-fdata-sections", "-Wl,--gc-sections",
    "-I", metadata("cargo::metadata=include_dir="), HERE / "native.cc",
    "-L", metadata("cargo::metadata=lib_root="),
    "-Wl,-Bstatic,--start-group", "-lhermesvm_a", "-ljsi", "-lboost_context",
    "-licui18n", "-licuuc", "-licudata", "-ltinfo",
    "-Wl,--end-group,-Bdynamic", "-ldl", "-pthread", "-lm", "-o", WORK / "g1-hermes")

exact = ROOT / "target/release/exact-js-bench"
run(exact, "generate", cwd=WORK)
inputs = WORK / "input"
run("bun", "js/conformance/benchmarks.mjs", inputs)

# Each workload has one body, and each engine's form is that body between
# fixed wrappers; the digests of the body and of every form are recorded.
bodies = {}
for path in sorted(inputs.glob("*.js")):
    if path.name.endswith((".hermes.js", ".first.js")):
        continue
    job = path.stem
    body = path.read_text()
    names_file = inputs / f"{job}.names"
    names = names_file.read_text().split() if names_file.exists() else ["main"]
    bind = "".join(f"\nglobalThis.{name} = {name};" for name in names) + "\n"
    forms = {
        ".mjs": body + EXPORTS.format(", ".join(names)),
        ".first.mjs": body + bind,
        ".hermes.js": SCRIPT_PREFIX + body + bind + SCRIPT_SUFFIX,
    }
    for suffix, text in forms.items():
        (inputs / (job + suffix)).write_text(text)
    bodies[job] = {"body": digest(body.encode()), "names": names,
                   **{suffix: digest(text.encode()) for suffix, text in forms.items()}}
(WORK / "bodies.json").write_text(json.dumps(bodies, indent=1) + "\n")

for job in bodies:
    run(compiler, "-O", "-emit-binary", "-out", inputs / (job + ".hbc"), inputs / (job + ".hermes.js"))
for job in ("j4", "j5", "j8-512", "j8-1400"):
    run(WORK / "g1-first", "compile", inputs / (job + ".first.mjs"), inputs / (job + ".qbc"), cwd=WORK)
for job in ("j4", "j5"):
    run(exact, "compile", job, cwd=WORK)
