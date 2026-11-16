#!/usr/bin/env python3
"""Build and pack one clean local commit; never publish it (LLP 1172.025 A1)."""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent
TARGET = "x86_64-unknown-linux-gnu"

def command(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()

def clean():
    if command("git", "status", "--porcelain"):
        raise SystemExit("toolchain.dirty-tree: commit the tree before packing it")

def main():
    if len(sys.argv) != 2:
        raise SystemExit("Use python3 toolchain/pack.py LOCAL_ORIGIN_DIRECTORY")
    clean()
    commit = command("git", "rev-parse", "HEAD")
    origin = Path(sys.argv[1]).resolve()
    origin.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, CARGO_BUILD_JOBS="48")
    subprocess.run(["cargo", "build", "--target-dir", str(ROOT / "target"), "--locked", "--release", "-p", "exact-cli", "--bins",
                    "-p", "exact-static-web"], cwd=ROOT, env=env, check=True)
    subprocess.run(["cargo", "build", "--target-dir", str(ROOT / "target"), "--locked", "--release", "--target", "x86_64-unknown-linux-musl",
                    "--config", 'target.x86_64-unknown-linux-musl.linker="rust-lld"',
                    "-p", "exact-toolchain", "--bin", "exact-bootstrap"], cwd=ROOT, env=env, check=True)
    clean()
    if commit != command("git", "rev-parse", "HEAD"):
        raise SystemExit("toolchain.tree-moved: retry packing the committed tree")
    stage = ROOT / "target/toolchain-stage"
    if stage.exists():
        shutil.rmtree(stage)
    (stage / "bin").mkdir(parents=True)
    for name in ("exact", "exact-session", "exact-static-web"):
        shutil.copyfile(ROOT / "target/release" / name, stage / "bin" / name)
        (stage / "bin" / name).chmod(0o755)
    # Web sessions run the browser helper in Bun; static builds measure Brotli in process.
    bun = shutil.which("bun")
    if not bun:
        raise SystemExit("toolchain.bun-missing: install Bun before packing")
    shutil.copyfile(bun, stage / "bin/bun")
    (stage / "bin/bun").chmod(0o755)
    # Keep module-relative imports intact. The session's absolute lookup still
    # needs relocation by its owner; the reading reports that limit explicitly.
    pending = [ROOT / "session/web/helper.mjs"]
    copied = set()
    tracked = set(command("git", "ls-files").splitlines())
    while pending:
        path = pending.pop().resolve()
        if path in copied:
            continue
        name = path.relative_to(ROOT).as_posix()
        if name not in tracked:
            raise SystemExit(f"toolchain.runtime-input: untracked dependency {name}")
        copied.add(path)
        destination = stage / name
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, destination)
        text = path.read_text()
        for spec in re.findall(r'''(?:from\s*|import\s*\(\s*|import\s*)['"]([^'"]+)['"]''', text):
            if spec.startswith("."):
                dependency = (path.parent / spec).resolve()
                if not dependency.is_file():
                    raise SystemExit(f"toolchain.runtime-input: missing dependency {spec}")
                pending.append(dependency)
    # The browser helper's manifest reader loads this data relative to its module.
    data = "tools/browser/app.schema.json"
    shutil.copyfile(ROOT / data, stage / data)
    for app in ("hello", "notes"):
        destination = stage / "examples" / app
        destination.mkdir(parents=True)
        for path in sorted((ROOT / "apps" / app).iterdir()):
            if path.suffix in (".contract", ".json", ".forma"):
                shutil.copyfile(path, destination / path.name)
    (stage / "docs").mkdir()
    shutil.copyfile(ROOT / "cli/REFERENCE.md", stage / "docs/REFERENCE.md")
    bootstrap = ROOT / "target/x86_64-unknown-linux-musl/release/exact-bootstrap"
    shutil.copyfile(bootstrap, origin / "exact-bootstrap")
    (origin / "exact-bootstrap").chmod(0o755)
    arguments = [str(bootstrap), "pack", str(stage), commit, TARGET, str(origin)]
    first = json.loads(subprocess.check_output(arguments, text=True))
    second = json.loads(subprocess.check_output(arguments, text=True))
    if first != second:
        raise SystemExit("toolchain.not-reproducible: two packs of the same prepared tree differ")
    first.update(commit=commit, target=TARGET, bootstrap_bytes=bootstrap.stat().st_size,
                 reproducible=True, rust=command("rustc", "--version"), bun=command(bun, "--version"))
    (origin / "pack.json").write_text(json.dumps(first, indent=2) + "\n")
    print(json.dumps(first, indent=2))

if __name__ == "__main__":
    main()
