"""Build Rust app data from a local pack without a user compiler."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

CHECKOUT = Path(__file__).resolve().parents[2]


def check_publications(root, cache, record, env, build):
    app = root / "letter counts"
    shutil.copytree(CHECKOUT / "apps/web-fixture/data", app, ignore=shutil.ignore_patterns(".exact"))
    (app / "app.ts").unlink()
    config = json.loads((app / "app.rust.json").read_bytes())
    config["toolchain"] = "sha256:" + record["hash"]
    (app / "app.json").write_text(json.dumps(config) + "\n", encoding="utf-8")
    # The in-tree fixture also serves native builds against checkout-relative SDK paths.
    # A standalone app names the interfaces by version.
    (app / "rust/Cargo.toml").write_text(
        '[workspace]\n[package]\nname="web-fixture-rust-data"\nversion="0.1.0"\nedition="2021"\n'
        '[lib]\ncrate-type=["cdylib"]\n[dependencies]\nexact-logic-abi="0.1"\nexact-data-seam="0.1"\n')
    parts = record["parts"]
    env = dict(env, CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_LINKER=str(root / "missing-system-linker"))
    for mode in ("cold", "warm", "relocated", "edit"):
        if mode == "relocated":
            app = shutil.copytree(app, root / "moved app", ignore=shutil.ignore_patterns(".exact"))
        if mode == "edit":
            source = app / "rust/src/lib.rs"
            original = source.read_text(encoding="utf-8")
            changed = original.replace("count(args, 97)", "count(args, 98)")
            assert changed != original
            source.write_text(changed, encoding="utf-8")
        site = root / ("rust-" + mode)
        output = build(app, site, env)
        fetched = record["archive_bytes"] if mode == "cold" else 0
        assert f"toolchain: fetched_bytes={fetched}" in output.stderr.splitlines(), output.stderr
        report = json.loads(output.stdout)
        assert report["exit_code"] == 0
        answer = 1 if mode == "edit" else 6
        assert f'data-testid="data-answer">{answer}</div>' in (site / "answer/index.html").read_text(encoding="utf-8")
        if mode != "edit":
            module, = (app / ".exact/web-bake/wasm32-unknown-unknown/release").glob("exact_bake_*.wasm")
            if mode == "cold":
                original_wasm = module.read_bytes()
                built_at = module.stat().st_mtime_ns
            elif mode == "warm":
                assert module.stat().st_mtime_ns == built_at, "warm build rewrote the Wasm"
                assert module.read_bytes() == original_wasm, "warm build changed the Wasm"
            else:
                assert module.read_bytes() == original_wasm, "moving the app changed the Wasm"
        selected = {name for name, part in parts.items() if (cache / part["hash"]).exists()}
        assert selected == {"web-bake", "managed-rust"}
        for name in selected:
            fetched = parts[name]["archive_bytes"] if mode == "cold" else 0
            assert f"part={name} fetched_bytes={fetched} " in output.stderr


def check_pack(origin):
    record = json.loads((origin / "pack.json").read_bytes())
    head, tree = subprocess.check_output(
        ["git", "rev-parse", "HEAD", "HEAD^{tree}"], cwd=CHECKOUT, text=True).splitlines()
    assert (record["commit"], record["tree"]) == (head, tree), "pack the current revision"
    release = origin / ("exact-bootstrap.exe" if os.name == "nt" else "exact-bootstrap")
    assert hashlib.sha256(release.read_bytes()).hexdigest() == record["bootstrap_sha256"]
    assert {"managed-rust", "web-bake"} <= record["parts"].keys(), "pack with --managed-rust"
    with tempfile.TemporaryDirectory(prefix="packed-rust-") as folder:
        root = Path(folder).resolve()
        cache = root / "rust-cache"
        env = dict(PATH="", HOME=folder, TMPDIR=folder, TEMP=folder, TMP=folder,
                   CARGO_HOME=str(root / "cargo"), RUSTUP_HOME=str(root / "rustup"),
                   CARGO_NET_OFFLINE="true")
        if os.name == "nt":
            env.update(SystemRoot=os.environ["SystemRoot"], USERPROFILE=folder)

        def build(app, site, clean):
            args = [release, app, origin, cache, "--airgapped-origin", "--",
                    "--static-web", "build", app, "--out", site, "--json"]
            output = subprocess.run(args, cwd=root, env=clean, capture_output=True,
                                    text=True, encoding="utf-8", timeout=120)
            assert output.returncode == 0, (site.name, output.stdout, output.stderr)
            return output

        check_publications(root, cache, record, env, build)


if __name__ == "__main__":
    if len(sys.argv) != 2 or not __debug__:
        raise SystemExit("usage: python -B toolchain/tests/packed_rust.py ORIGIN (assertions required)")
    check_pack(Path(sys.argv[1]).resolve())
    print("PASS packed Rust: cold, warm, relocated and edited publications")
