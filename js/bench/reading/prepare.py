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
ARCHIVE = os.environ.get("EXACT_JS_FIRST_ARCHIVE")
SOURCE = ROOT / "target/g1-first-src"
BUILD = ROOT / "target/g1-first"
HERMES_SOURCE = Path(os.environ["EXACT_HERMES_SOURCE"]).resolve()
HERMES_TREE = ROOT / "target/g1-hermes-src"
HERMES_BUILD = ROOT / "target/g1-hermes-build"
# The directory js/hermes-sys reads (EXACT_HERMES_THIN_DIR), in its layout.
HERMES_THIN = ROOT / "target/g1-hermes-thin"
HERMES_PATCH = ROOT / "js/hermes-sys/patches/external-memory-cap.patch"
JOBS = os.environ.get("CARGO_BUILD_JOBS", "1")
# What preparation deletes, and the stamp of the configuration a kept build was made with.
REMOVED = (SOURCE, BUILD, HERMES_TREE, HERMES_BUILD, HERMES_THIN, WORK / "results")
HERMES_STAMP = HERMES_BUILD / "exact-configure.json"
# Variables a compiler or CMake reads from the environment; the builds never inherit them.
INHERITED = ("CC", "CXX", "CFLAGS", "CXXFLAGS", "CPPFLAGS", "LDFLAGS", "CMAKE_C_FLAGS",
             "CMAKE_CXX_FLAGS", "CMAKE_GENERATOR", "CMAKE_TOOLCHAIN_FILE", "CMAKE_BUILD_TYPE")
BUILD_ENV = {k: v for k, v in os.environ.items() if k not in INHERITED}

# The first baseline as the reading uses it; a build that differs is refused.
FIRST = {
    "archive_sha256": "4e917eea3bb6051a0551fdd3aac45199ff705fa08920c15b824a08c5fbb032e4",
    "version": "0.10.1",
    "build_type": "Release",
    "library_flags": "-O3 -DNDEBUG",
    "assertions": "off",
    "allocator": "system malloc",
}
# Hermes as js/hermes-sys links it, in the profile built for speed: the patched
# lean VM without Intl, compiled -O3. A build that differs is refused.
HERMES = {
    "source_sha256": "75355d74ca00d7e2ed16d0d1965db271d30ac2055c85ff0596709cd9ad84ffdc",
    "profile": "o3-nointl",
    "build_type": "Release",
    "library_flags": "-O3 -DNDEBUG",
    "cmake_cxx_flags": "-O3 -DNDEBUG",
    "exception_on_oom": "on",
    "intl": "off",
}
# The settings js/hermes-sys documents for its archive, and the targets it links.
HERMES_CONFIGURE = ["-DCMAKE_BUILD_TYPE=Release", "-DHERMES_ENABLE_INTL=OFF",
                    "-DHERMESVM_EXCEPTION_ON_OOM=ON", "-DHERMES_ENABLE_DEBUGGER=OFF",
                    "-DHERMES_ENABLE_CORE_EXTENSIONS=OFF", "-DHERMES_ENABLE_TEST_SUITE=OFF",
                    "-DHERMES_SLOW_DEBUG=OFF", "-DCMAKE_EXPORT_COMPILE_COMMANDS=ON",
                    # The compiler flags are the harness's alone, and configuring never downloads.
                    "-DCMAKE_C_FLAGS=", "-DCMAKE_CXX_FLAGS=", "-DCMAKE_C_FLAGS_RELEASE=-O3 -DNDEBUG",
                    "-DCMAKE_CXX_FLAGS_RELEASE=-O3 -DNDEBUG", "-DFETCHCONTENT_FULLY_DISCONNECTED=ON"]
HERMES_LIBRARIES = {"hermesvmlean_a": "lib", "jsi": "jsi",
                    "boost_context": "external/boost/boost_1_86_0/libs/context"}
# The product's compiler flags (js/hermes/src/lower.rs).
HERMESC_FLAGS = ["-O", "-emit-binary", "-Xes6-block-scoping", "-emit-async-break-check"]
# The fixed wrappers around a workload's one body: Exact calls a module's
# exports; the first baseline and Hermes read its entry points from the global
# object, the first from a module and Hermes from a strict function.
EXPORTS = "\nexport {{ {} }};\n"
SCRIPT_PREFIX = '"use strict";\n(function () {\n'
SCRIPT_SUFFIX = "})();\n"


def run(*cmd, cwd=ROOT, **kwargs):
    return subprocess.run(cmd, cwd=cwd, check=True, **({"env": BUILD_ENV} | kwargs))


def refuse_overlap(inputs, work):
    """Refuse, before anything is deleted, an input that lies inside or holds a directory preparation
    removes, and a reading directory inside one."""
    for label, given in inputs.items() | {("the reading directory", work)}:
        path = Path(os.path.realpath(given))
        for removed in map(Path, map(os.path.realpath, REMOVED)):
            holds = path in removed.parents and given is not work
            if path == removed or removed in path.parents or holds:
                raise SystemExit(
                    f"refused: {label}={given} overlaps {removed.relative_to(ROOT) if ROOT in removed.parents else removed}, "
                    "which preparation removes; move the input outside target/ and the reading directory")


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
        "-DCMAKE_EXPORT_COMPILE_COMMANDS=ON", "-DCMAKE_C_FLAGS=", "-DCMAKE_C_FLAGS_RELEASE=-O3 -DNDEBUG",
        "-DFETCHCONTENT_FULLY_DISCONNECTED=ON")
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


def source_files(root):
    """The tree's files and links in path order, without repository metadata (any `.git`)."""
    return [p for p in sorted(root.rglob("*")) if ".git" not in p.relative_to(root).parts
            and (p.is_symlink() or p.is_file())]


def tree_digest(root):
    """SHA-256 over every source file's path and content digest (a link's path and target), in path order."""
    h = hashlib.sha256()
    for path in source_files(root):
        name = str(path.relative_to(root)).encode()
        if path.is_symlink():
            h.update(b"L" + name + b"\0" + os.readlink(path).encode() + b"\0")
        elif path.is_file():
            h.update(b"F" + name + b"\0" + hashlib.sha256(path.read_bytes()).digest())
    return h.hexdigest()


def hermes_baseline():
    """Patch a fresh copy of the pinned source, build what js/hermes-sys links, lay it out as
    that crate reads it, build the crate against it, and return its compiler and libraries."""
    if tree_digest(HERMES_SOURCE) != HERMES["source_sha256"]:
        raise SystemExit(f"{HERMES_SOURCE}: digest differs from the pinned Hermes source "
                         "(js/bench/README.md says how to obtain it)")
    shutil.rmtree(HERMES_TREE, ignore_errors=True)
    # Only the digested files are copied, and the copy is digested again before it is built.
    # Copies keep their times, so the kept build recompiles only what the patch touches.
    for path in source_files(HERMES_SOURCE):
        target = HERMES_TREE / path.relative_to(HERMES_SOURCE)
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(path, target, follow_symlinks=False)
    if tree_digest(HERMES_TREE) != HERMES["source_sha256"]:
        raise SystemExit(f"{HERMES_SOURCE}: changed while it was copied")
    run("patch", "-p1", "--forward", "--batch", "--quiet", "-i", HERMES_PATCH, cwd=HERMES_TREE)
    # A kept build configured with other settings or another compiler is started afresh.
    stamp = json.dumps({"configure": HERMES_CONFIGURE, "compilers": [shutil.which("cc"), shutil.which("c++")],
                        "cmake": run("cmake", "--version", capture_output=True, text=True).stdout.split()[2]})
    if not HERMES_STAMP.is_file() or HERMES_STAMP.read_text() != stamp:
        shutil.rmtree(HERMES_BUILD, ignore_errors=True)
    run("cmake", "-S", HERMES_TREE, "-B", HERMES_BUILD, "-G", "Ninja", *HERMES_CONFIGURE,
        stdout=subprocess.DEVNULL)
    HERMES_STAMP.write_text(stamp)
    run("cmake", "--build", HERMES_BUILD, "-j", JOBS, "--target", "hermesc", *HERMES_LIBRARIES)
    (command,) = [c["command"] for c in json.loads((HERMES_BUILD / "compile_commands.json").read_text())
                  if c["file"].endswith("/lib/VM/Runtime.cpp")]
    flags = command.split()
    cache = (HERMES_BUILD / "CMakeCache.txt").read_text()
    built = {
        "source_sha256": HERMES["source_sha256"],
        "patch_sha256": digest(HERMES_PATCH.read_bytes()),
        "profile": HERMES["profile"],
        "build_type": re.search(r"^CMAKE_BUILD_TYPE:\w+=(.*)$", cache, re.M)[1],
        "library_flags": " ".join(f for f in flags if re.fullmatch(r"-O\w*|-DNDEBUG|-UNDEBUG|-g\w*", f)),
        "cmake_cxx_flags": " ".join(re.search(rf"^CMAKE_CXX_FLAGS{s}:\w+=(.*)$", cache, re.M)[1]
                                    for s in ("", "_RELEASE")).strip(),
        "exception_on_oom": "on" if "-DHERMESVM_EXCEPTION_ON_OOM" in flags else "off",
        "intl": "on" if any(f.startswith("-DHERMES_ENABLE_INTL") for f in flags) else "off",
    }
    (WORK / "hermes-build.json").write_text(json.dumps(built, indent=1) + "\n")
    differs = {k: (built[k], HERMES[k]) for k in HERMES if built[k] != HERMES[k]}
    if differs:
        raise SystemExit(f"Hermes differs from the pinned build: {differs}")
    print("hermes", json.dumps(built))
    shutil.rmtree(HERMES_THIN, ignore_errors=True)
    include = HERMES_THIN / "include"
    for source, target in (("API/hermes", "hermes"), ("public/hermes/Public", "hermes/Public"),
                           ("API/jsi/jsi", "jsi")):
        (include / target).mkdir(parents=True, exist_ok=True)
        for header in (HERMES_TREE / source).glob("*.h"):
            shutil.copy2(header, include / target)
    (HERMES_THIN / "bin").mkdir()
    shutil.copy2(HERMES_BUILD / "bin/hermesc", HERMES_THIN / "bin")
    libraries = HERMES_THIN / f"linux-x86_64-{HERMES['profile']}"
    libraries.mkdir()
    for name, directory in HERMES_LIBRARIES.items():
        shutil.copy2(HERMES_BUILD / directory / f"lib{name}.a", libraries)
    run("cargo", "build", "--locked", "--offline", "--release", "-p", "exact-hermes-sys",
        env=BUILD_ENV | {"EXACT_HERMES_THIN_DIR": str(HERMES_THIN), "EXACT_HERMES_PROFILE": HERMES["profile"]})
    # What the crate resolved, from its build script's kept output: the script reruns only when
    # its inputs change, and its output file outlives the run.
    found = set()
    for output in (ROOT / "target/release/build").glob("exact-hermes-sys-*/output"):
        env = dict(line.removeprefix("cargo:rustc-env=").split("=", 1)
                   for line in output.read_text().splitlines() if line.startswith("cargo:rustc-env="))
        if env.get("EXACT_HERMES_PROFILE") == HERMES["profile"] and \
                Path(env.get("EXACT_HERMES_LIB_DIR", "/")).is_relative_to(HERMES_THIN):
            found.add((env["EXACT_HERMES_HERMESC_PATH"], env["EXACT_HERMES_LIB_DIR"]))
    if len(found) != 1:
        raise SystemExit(f"js/hermes-sys build output names {len(found)} resolutions in {HERMES_THIN}: {found}")
    ((compiler, libraries),) = found
    return Path(compiler), Path(libraries)


refuse_overlap({"EXACT_HERMES_SOURCE": HERMES_SOURCE} | ({"EXACT_JS_FIRST_ARCHIVE": ARCHIVE} if ARCHIVE else {}),
               WORK)
WORK.mkdir(parents=True, exist_ok=True)
# The first baseline runs when its archive is named; Hermes always runs.
baselines = ["first", "hermes"] if ARCHIVE else ["hermes"]
(WORK / "baselines.json").write_text(json.dumps(baselines) + "\n")
if not ARCHIVE:
    (WORK / "g1-first").unlink(missing_ok=True)
if ARCHIVE:
    ARCHIVE = Path(ARCHIVE).resolve()
    tree = first_baseline()
    run("c++", "-std=c++20", "-O3", "-DNDEBUG", "-I", tree,
        HERE / "native.cc", BUILD / "libqjs.a", "-ldl", "-pthread", "-lm", "-o", WORK / "g1-first")
compiler, libraries = hermes_baseline()
run(compiler, "-version")
run("c++", "-std=c++20", "-O3", "-DNDEBUG", "-DHERMES",
    "-ffunction-sections", "-fdata-sections", "-Wl,--gc-sections",
    "-I", HERMES_THIN / "include", HERE / "native.cc", "-L", libraries,
    "-Wl,-Bstatic,--start-group", *(f"-l{name}" for name in HERMES_LIBRARIES),
    # Without Intl, the VM's Unicode layer on Linux still calls the system ICU.
    "-Wl,--end-group,-Bdynamic", "-licui18n", "-licuuc", "-ldl", "-pthread", "-lm",
    "-o", WORK / "g1-hermes")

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
    run(compiler, *HERMESC_FLAGS, "-out", inputs / (job + ".hbc"), inputs / (job + ".hermes.js"))
for job in ("j4", "j5", "j8-512", "j8-1400") if ARCHIVE else ():
    run(WORK / "g1-first", "compile", inputs / (job + ".first.mjs"), inputs / (job + ".qbc"), cwd=WORK)
for job in ("j4", "j5"):
    run(exact, "compile", job, cwd=WORK)
