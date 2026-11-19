#!/usr/bin/env python3
"""Pack a clean local commit into a core and hash-pinned optional parts."""
import fcntl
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

def copy_browser(root, browser, tracked):
    pending = [root / name for name in (
        "session/web/helper.mjs", "tools/browser/app.schema.json", "plan/tables/format.json")]
    copied = set()
    while pending:
        path = pending.pop().resolve()
        if path in copied:
            continue
        name = path.relative_to(root).as_posix()
        if name not in tracked:
            raise SystemExit(f"toolchain.runtime-input: untracked dependency {name}")
        copied.add(path)
        destination = browser / name
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, destination)
        for spec in re.findall(r'''(?:from\s*|import\s*\(\s*|import\s*)['"]([^'"]+)['"]''', path.read_text()):
            if spec.startswith("."):
                dependency = (path.parent / spec).resolve()
                if not dependency.is_file():
                    raise SystemExit(f"toolchain.runtime-input: missing dependency {spec}")
                pending.append(dependency)

def pack(origin, hourly=False):
    clean()
    commit = command("git", "rev-parse", "HEAD")
    if hourly and commit != command("git", "rev-parse", "main"):
        raise SystemExit("toolchain.not-main: run the hourly pack on the integrated main tree")
    env = os.environ.copy()
    env.setdefault("CARGO_BUILD_JOBS", "48")
    subprocess.run(["cargo", "build", "--target-dir", str(ROOT / "target"), "--locked", "--release",
                    "-p", "exact-cli", "--bin", "exact"], cwd=ROOT, env=env, check=True)
    subprocess.run(["cargo", "build", "--target-dir", str(ROOT / "target"), "--locked", "--release", "--target", "x86_64-unknown-linux-musl",
                    "--config", 'target.x86_64-unknown-linux-musl.linker="rust-lld"',
                    "-p", "exact-toolchain", "--bin", "exact-bootstrap"], cwd=ROOT, env=env, check=True)
    clean()
    if commit != command("git", "rev-parse", "HEAD"):
        raise SystemExit("toolchain.tree-moved: retry packing the committed tree")
    stage = ROOT / "target/toolchain-stage"
    if stage.exists():
        shutil.rmtree(stage)
    core, javascript, browser = [stage / name for name in ("core", "javascript", "browser")]
    for root in (core, javascript, browser):
        root.mkdir(parents=True)
    (core / "bin").mkdir()
    shutil.copyfile(ROOT / "target/release/exact", core / "bin/exact")
    (core / "bin/exact").chmod(0o755)
    # Only the browser session driver runs JavaScript; static builds measure Brotli in process.
    bun = shutil.which("bun")
    if not bun:
        raise SystemExit("toolchain.bun-missing: install Bun before packing")
    (javascript / "bin").mkdir()
    shutil.copyfile(bun, javascript / "bin/bun")
    (javascript / "bin/bun").chmod(0o755)
    copy_browser(ROOT, browser, set(command("git", "ls-files").splitlines()))
    for app in ("hello", "notes"):
        destination = core / "examples" / app
        destination.mkdir(parents=True)
        for path in sorted((ROOT / "apps" / app).iterdir()):
            if path.suffix in (".contract", ".json", ".forma"):
                shutil.copyfile(path, destination / path.name)
    (core / "docs").mkdir()
    shutil.copyfile(ROOT / "cli/REFERENCE.md", core / "docs/REFERENCE.md")
    bootstrap = ROOT / "target/x86_64-unknown-linux-musl/release/exact-bootstrap"
    shutil.copyfile(bootstrap, origin / "exact-bootstrap")
    (origin / "exact-bootstrap").chmod(0o755)
    def component(root, name, parts):
        pins = stage / "parts.json"
        pins.write_text(json.dumps(parts))
        args = [str(bootstrap), "pack", str(root), commit, TARGET, str(origin), name, str(pins)]
        first = json.loads(subprocess.check_output(args, text=True))
        second = json.loads(subprocess.check_output(args, text=True))
        if first != second:
            raise SystemExit("toolchain.not-reproducible: two packs of the same prepared tree differ")
        return first
    parts = {name: component(root, name, {}) for name, root in (("javascript", javascript), ("browser", browser))}
    pins = {name: {"sha256": p["hash"], "archive_bytes": p["archive_bytes"]} for name, p in parts.items()}
    packed = component(core, "core", pins)
    packed.update(commit=commit, tree=command("git", "rev-parse", commit + "^{tree}"),
                  committed_at=int(command("git", "show", "-s", "--format=%ct", commit)),
                  target=TARGET, bootstrap_bytes=bootstrap.stat().st_size, parts=parts,
                  reproducible=True, rust=command("rustc", "--version"), bun=command(bun, "--version"))
    old = records(origin)
    packed["packed_sequence"] = max((r[1]["packed_sequence"] for r in old), default=0) + 1
    (origin / "commits").mkdir(exist_ok=True)
    record = origin / "commits" / f"{commit}.json"
    temporary = record.with_suffix(".new")
    temporary.write_text(json.dumps(packed, indent=2) + "\n")
    temporary.replace(record)
    temporary = origin / ".pack.json"
    temporary.write_text(json.dumps(packed, indent=2) + "\n")
    temporary.replace(origin / "pack.json")
    return packed

def records(origin):
    rows, errors = [], []
    for path in (origin / "commits").glob("*.json"):
        try:
            row = json.loads(path.read_text())
            hashes = [row["hash"], *(p["hash"] for p in row["parts"].values())]
            if row["commit"] != path.stem or not re.fullmatch("[0-9a-f]{40}", row["commit"]) or type(row["packed_sequence"]) is not int or row["packed_sequence"] < 1:
                raise ValueError("invalid commit or packing sequence")
            for digest in hashes:
                if not isinstance(digest, str) or not re.fullmatch("[0-9a-f]{64}", digest) or not (origin / (digest + ".tar.gz")).is_file():
                    raise ValueError("missing or invalid referenced archive")
            rows.append((path, row))
        except (OSError, ValueError, KeyError, TypeError) as error:
            errors.append(f"{path.name}: {error}")
    if errors:
        raise SystemExit("toolchain.record-invalid: " + "; ".join(errors) + "; repair the records and referenced archives before retaining")
    return sorted(rows, key=lambda r: (r[1]["packed_sequence"], r[0].name), reverse=True)

def retain(origin, keep):
    if type(keep) is not int or keep < 1:
        raise SystemExit("toolchain.retention-invalid: keep a positive number of packed commits")
    rows = records(origin)
    hashes = set()
    for _, row in rows[:keep]:
        hashes.add(row["hash"])
        hashes.update(p["hash"] for p in row["parts"].values())
    for path, _ in rows[keep:]:
        path.unlink()
    for path in origin.glob("*.tar.gz"):
        if path.name.removesuffix(".tar.gz") not in hashes:
            path.unlink()

def main():
    hourly = sys.argv[1:] == ["--hourly"]
    if not hourly and len(sys.argv) != 2:
        raise SystemExit("Use pack.py LOCAL_ORIGIN_DIRECTORY or --hourly with EXACT_TOOLCHAIN_PACK_ORIGIN")
    selected = os.environ.get("EXACT_TOOLCHAIN_PACK_ORIGIN") if hourly else sys.argv[1]
    if not selected:
        raise SystemExit("toolchain.origin-missing: set EXACT_TOOLCHAIN_PACK_ORIGIN under your home directory")
    origin = Path(selected).resolve()
    if not origin.is_relative_to(Path.home().resolve()):
        raise SystemExit("toolchain.origin-invalid: keep the local origin under your home directory")
    try:
        keep = int(os.environ.get("EXACT_TOOLCHAIN_KEEP", "3"))
        if keep < 1:
            raise ValueError()
    except ValueError:
        raise SystemExit("toolchain.retention-invalid: set EXACT_TOOLCHAIN_KEEP to a positive integer")
    origin.mkdir(parents=True, exist_ok=True)
    with (origin / ".pack.lock").open("w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        packed = pack(origin, hourly)
        retain(origin, keep)
    print(json.dumps(packed, indent=2))

if __name__ == "__main__":
    main()
