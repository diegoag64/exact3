"""Packaged Linux toolchain acceptance through a signed origin and a clean PATH."""
import fcntl
import gzip
import json
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys
import tarfile
import tempfile
import time
import unittest

from https_test import hosted
from publish_test import (
    BINS, FIXTURE_CRYPTO, Slice, command, passed, refused_naming, sha, snapshot, synced_before,
    at_trace, names_rename, traced, waits_for_lock, write,
)

PACK = os.environ.get("EXACT_TOOLCHAIN_TEST_PACK")
CHECKOUT = Path(__file__).resolve().parents[2]
CLEAN_PATH = "/usr/bin:/bin"


def timed(label, argv, **kwargs):
    start = time.monotonic()
    result = subprocess.run(argv, capture_output=True, text=True, timeout=90, **kwargs)
    print(f"{label}: {(time.monotonic() - start) * 1000:.1f} ms, exit {result.returncode}")
    if result.stdout and not result.stdout.startswith("{"):
        print(result.stdout.strip())
    if result.stderr:
        print(result.stderr.strip())
    return result


def examine_pack(pack):
    record = json.loads((pack / "pack.json").read_bytes())
    revision, tree = passed(command("git", "rev-parse", "HEAD", "HEAD^{tree}", cwd=CHECKOUT)).splitlines()
    assert (record["commit"], record["tree"]) == (revision, tree), record
    assert json.loads((pack / "commits" / f"{revision}.json").read_bytes()) == record
    bootstrap = pack / "exact-bootstrap"
    assert record["target"] == "x86_64-unknown-linux-gnu"
    assert record["reproducible"]
    assert sha(bootstrap.read_bytes()) == record["bootstrap_sha256"]
    assert bootstrap.stat().st_size == record["bootstrap_bytes"]
    assert " INTERP " not in passed(command("readelf", "-lW", bootstrap))
    assert set(record["parts"]) == {"javascript", "browser"}
    print(f"pack {record['commit']}, bootstrap {record['bootstrap_bytes']} bytes {record['bootstrap_sha256']}")
    required = {
        "core": {"bin/exact", "docs/REFERENCE.md", "examples/hello/app.contract",
                 "examples/hello/app.json", "examples/notes/app.contract",
                 "examples/notes/app.json", "examples/notes/app.forma"},
        "javascript": {"bin/bun"},
        "browser": {"session/web/helper.mjs", "tools/browser/app.schema.json", "plan/tables/format.json"},
    }
    for component, row in {"core": record, **record["parts"]}.items():
        filename = pack / f"{row['hash']}.tar.gz"
        assert sha(filename.read_bytes()) == row["hash"] and filename.stat().st_size == row["archive_bytes"]
        with gzip.open(filename) as raw:
            assert sum(map(len, iter(lambda: raw.read(1024 * 1024), b""))) == row["raw_bytes"]
        with tarfile.open(filename) as archive:
            members = archive.getmembers()
            assert {m.name: m.size for m in members} == {name: sizes[0] for name, sizes in row["files"].items()}
            assert len(members) == len(row["files"]) and all(m.isfile() for m in members)
            assert required[component] <= set(archive.getnames())
            manifest = json.load(archive.extractfile("manifest.json"))
            assert (manifest["commit"], manifest["component"], manifest["target"]) == (
                record["commit"], component, record["target"])
            if component == "core":
                assert manifest["parts"] == {
                    name: {"sha256": part["hash"], "archive_bytes": part["archive_bytes"]}
                    for name, part in record["parts"].items()
                }
        print(f"{component}: {row['archive_bytes']} gzip bytes, {row['raw_bytes']} tar bytes, {row['hash']}")
    return record


def flip_byte(path):
    with path.open("r+b") as file:
        offset = path.stat().st_size // 2
        file.seek(offset)
        byte = file.read(1)
        assert len(byte) == 1
        file.seek(offset)
        assert file.write(bytes([byte[0] ^ 1])) == 1


def invalidate_signature(path):
    data = bytearray(path.read_bytes())
    assert data[-1:] == b"\n" and data[-2] in b"0123456789abcdef"
    data[-2] = ord("0") if data[-2] != ord("0") else ord("1")
    path.write_bytes(data)


def check_pages(name, output, report):
    files = {row["file"]: row for row in report["result"]["files"]}
    assert report["exit_code"] == 0 and not report["findings"], report["findings"]
    assert "index.html" in files
    document = (output / "index.html").read_bytes()
    actual = document.decode()
    assert actual.startswith("<!doctype html>") and actual.endswith("</body></html>")
    if name == "hello":
        from tomllib import loads

        limits = loads((CHECKOUT / "web/ratchets/hello.toml").read_text())["hello"]
        assert "Hello world" in actual and actual.count("<script") == limits["script"] == 0
        index = files["index.html"]
        assert index["raw"] == len(document) <= limits["raw"]
        assert 0 < index["brotli"] <= limits["brotli"]
        published = json.loads((CHECKOUT / "web/tests/control-differential/published-release.json").read_bytes())
        digest = sha(document)
        assert digest == published["apps/hello"]["index.html"], f"Hello index.html SHA-256 differs: {digest}"
    else:
        fallback = (output / "404.html").read_text()
        assert 'data-testid="list"' in actual and "https://notes.example/notes" in actual
        assert 'data-testid="not-found-title"' in fallback and "Page not found</h1>" in fallback
        assert {"index.html", "404.html", "routes.json"} <= files.keys()
        routes = json.loads((output / "routes.json").read_bytes())
        assert any(row.get("pattern") == "/" and row["document"] == "index.html" for row in routes), routes
        detail, = [row for row in routes if row.get("pattern") == "/notes/:id"]
        assert (output / detail["document"]).is_file() and 'aria-label="Title"' in (
            output / detail["document"]).read_text()
    print(f"{name} web artifacts: " +
          ", ".join(f"{filename} {row['raw']}/{row['brotli']} bytes" for filename, row in files.items()))


def clean_build(root, bootstrap, env, app, origin, cache, out, *, airgapped=False, verify=False, trace=False):
    args = [bootstrap, app, origin, cache, *(["--airgapped-origin"] if airgapped else []),
            *(["--verify"] if verify else []), "--",
            "--static-web", "build", app, "--out", out, "--json"]
    logfile = root / "strace"
    if trace:
        args = ["/usr/bin/strace", "-f", "-qq", "-yy", "-s", "512", "-o", logfile, "-e",
                "trace=execve,execveat,open,openat,openat2,rename,renameat,renameat2", *args]
    result = timed(f"{bootstrap.name} --static-web build {out.name}", args, cwd=root, env=env)
    if trace:
        return result, logfile.read_text().splitlines()
    return result


def assert_execs(log, *programs):
    assert not [line for line in log if f'"{CHECKOUT}/' in line or f"<{CHECKOUT}/" in line]
    calls = [line for line in log if re.search(r"\bexecve(at)?\(", line)]
    assert len(calls) == len(programs), calls
    assert all(f'execve("{path}",' in call and call.endswith("= 0")
               for path, call in zip(programs, calls)), calls


def expired_timestamp(timestamp, key, root):
    now = int(time.time())
    return signed_with_dates(timestamp, key, root, now - 60, now - 30)


def signed_with_dates(source, key, root, issued_at, expires_at):
    payload, separator, _ = source.read_text().partition("\n---\n")
    assert separator
    payload = re.sub(r"(?m)^issued_at \d+$", f"issued_at {issued_at}", payload)
    payload = re.sub(r"(?m)^expires_at \d+$", f"expires_at {expires_at}", payload)
    message = root / "expired-message"
    message.write_text(payload)
    signature = passed(command("bun", "-e", FIXTURE_CRYPTO, "sign", key, message))
    public = passed(command("bun", "-e", FIXTURE_CRYPTO, "public", key))
    return f"{payload}{separator}sig {sha(bytes.fromhex(public))} {signature}\n".encode()


def enrollment_checks(test, root, release, root1, root_key, env, app_copy):
    def enroll(app, path):
        return command(release, "trust-root", app, path, cwd=root, env=env)

    app = app_copy("hello", "enrollment-refusals")
    config = app / "app.json"
    original = config.read_bytes()
    before = snapshot(app)
    linked = root / "linked-roots"
    linked.symlink_to(root1.parent, target_is_directory=True)
    for path in (linked / root1.name, Path(linked.name) / root1.name):
        refused_naming(enroll(app, path), "toolchain.trust-refused", linked.name)
        assert snapshot(app) == before
    forged = root / "forged-root.txt"
    forged.write_bytes(root1.read_bytes())
    invalidate_signature(forged)
    refused_naming(enroll(app, forged), "toolchain.trust-refused", "InsufficientSignatures")
    assert snapshot(app) == before

    fifo = root / "app-pipe"
    os.mkfifo(fifo)
    refused_naming(enroll(fifo, root1), "toolchain.app-invalid", "use a real directory")
    fifo.unlink()

    config.write_bytes(original + b" " * (1024 * 1024))
    before = snapshot(app)
    argv = [release, "trust-root", app, root1]
    result, log = traced(root, argv, env, cwd=root, calls=",openat,flock")
    refused_naming(result, "toolchain.app-invalid", "1048576")
    lock, = [i for i, line in enumerate(log) if line.startswith("flock(") and line.endswith("= 0")]
    opens = [i for i, line in enumerate(log) if line.startswith("openat(") and 'app.json"' in line]
    assert opens and all(i > lock for i in opens), log
    assert snapshot(app) == before

    minimal = json.dumps(dict(json.loads(original), padding=""), separators=(",", ":")).encode()
    padding = b"x" * (1024 * 1024 - len(minimal))
    config.write_bytes(minimal.replace(b'"padding":""', b'"padding":"' + padding + b'"'))
    assert config.stat().st_size == 1024 * 1024
    before = snapshot(app)
    refused_naming(enroll(app, root1), "toolchain.app-invalid", "after stamping")
    assert snapshot(app) == before

    config.write_bytes(original)
    result, log = traced(root, argv, env, cwd=root)
    passed(result)
    state = app / ".exact/trust-state.json"
    directory = state.parent
    syncs = [line for line in log if line.startswith("fsync(")]
    sync, = [i for i, line in enumerate(syncs, 1) if f"<{directory}>" in line]
    app_sync = max(i for i, line in enumerate(syncs, 1) if f"<{app}>" in line)
    rename, = [line for line in log if enrollment_rename(line, config)]
    rename_call = rename.split("(", 1)[0]
    rename_count = sum(line.startswith(f"{rename_call}(") for line in log[:log.index(rename) + 1])
    after_exchange_sync = sum(line.startswith("fsync(") for line in log[:log.index(rename)]) + 1

    with test.subTest(enrollment="retry sync after the app stamp"):
        retry = app_copy("hello", "interrupted-stamp")
        argv = [release, "trust-root", retry, root1]
        result, log = traced(root, argv, env, cwd=root, inject=f"fsync:error=EIO:when={after_exchange_sync}")
        refused_naming(result, "toolchain.durability-uncertain", "app.json")
        assert any(enrollment_rename(line, retry / "app.json") and line.endswith("= 0") for line in log), log
        assert any(f"<{retry}>" in line and "EIO" in line and "(INJECTED)" in line for line in log), log
        assert json.loads((retry / "app.json").read_bytes()) == dict(json.loads(original), toolchainTrustMigrated=True)
        before = snapshot(retry)
        result, log = traced(root, argv, env, cwd=root)
        passed(result)
        assert all(synced_before(log, len(log), directory) for directory in (retry / ".exact", retry)), log
        unchanged = {name: data for name, data in before.items()
                     if not name.startswith((".trust-stage-", ".toolchain-app-exchange.json"))}
        assert snapshot(retry) == unchanged

    with test.subTest(enrollment="removal sync after the durable exchange"):
        removed = app_copy("hello", "removal-sync")
        result, log = traced(root, [release, "trust-root", removed, root1], env, cwd=root,
                             inject=f"fsync:error=EIO:when={app_sync}")
        refused_naming(result, "toolchain.app-cleanup-pending", "pinning sha256:")
        assert any(f"<{removed}>" in line and "EIO" in line and "(INJECTED)" in line for line in log), log
        assert json.loads((removed / "app.json").read_bytes()) == dict(json.loads(original), toolchainTrustMigrated=True)
        passed(enroll(removed, root1))
        assert not list(removed.glob(".trust-stage-*")) and not (removed / ".toolchain-app-exchange.json").exists()

    with test.subTest(enrollment="saved trust after interruption"):
        interrupted = app_copy("hello", "interrupted-enrollment")
        config = interrupted / "app.json"
        original = config.read_bytes()
        state = interrupted / ".exact/trust-state.json"
        argv = [release, "trust-root", interrupted, root1]
        result, log = traced(root, argv, env, cwd=root,
                             inject=f"fsync:error=EINTR:signal=SIGKILL:when={sync}")
        assert result.returncode == -signal.SIGKILL and f"<{state.parent}>" in log[-2], log
        assert any(enrollment_rename(line, state) and line.endswith("= 0") for line in log), log
        assert config.read_bytes() == original
        accepted = state.read_bytes()

        write(state, dict(json.loads(accepted), root_text=forged.read_text()))
        before = snapshot(interrupted)
        refused_naming(enroll(interrupted, forged), "toolchain.trust-refused", "InsufficientSignatures")
        assert snapshot(interrupted) == before

        write(state, dict(json.loads(accepted), root_version=2))
        before = snapshot(interrupted)
        refused_naming(enroll(interrupted, root1), "toolchain.trust-state-invalid", "VersionJump")
        assert snapshot(interrupted) == before
        state.write_bytes(accepted)
        result, log = traced(root, argv, env, cwd=root)
        passed(result)
        stamp, = [i for i, line in enumerate(log) if enrollment_rename(line, config)]
        assert synced_before(log, stamp, state.parent), log
        assert state.read_bytes() == accepted
        assert json.loads(config.read_bytes()) == dict(json.loads(original), toolchainTrustMigrated=True)
        print("root enrollment recovered after SIGKILL between state rename and directory sync")

    with test.subTest(enrollment="manifest changes before confirmation"):
        app = app_copy("hello", "edited-enrollment")
        config = app / "app.json"
        edited = dict(json.loads(config.read_bytes()), concurrentEdit=True)
        state = app / ".exact/trust-state.json"
        def edit_after_state_rename():
            deadline = time.monotonic() + 5
            while not state.is_file() and time.monotonic() < deadline:
                time.sleep(0.005)
            assert state.is_file(), "enrollment did not reach the trust state rename"
            write(config, edited)

        result, log = traced(root, [release, "trust-root", app, root1], env, cwd=root,
                             inject=f"fsync:delay_enter=1s:when={sync}", during=edit_after_state_rename)
        refused_naming(result, "toolchain.app-changed", "unchanged regular app.json")
        assert json.loads(config.read_bytes()) == edited
        assert not any(enrollment_rename(line, config) for line in log), log
        passed(enroll(app, root1.relative_to(root)))
        assert json.loads(config.read_bytes()) == dict(edited, toolchainTrustMigrated=True)

    def at_syscall(call, matches, act):
        at_trace(root, lambda line: line.startswith(f"{call}(") and " = " not in line and matches(line), act)

    with test.subTest(enrollment="workspace moved under lock"):
        app = app_copy("hello", "moved-enrollment")
        replacement = app_copy("hello", "replacement")
        (replacement / ".exact").mkdir()
        (replacement / ".exact/trust-state.json").write_text("replacement state\n")
        before = snapshot(replacement)
        moved = root / "moved-app"

        def move_workspace():
            app.rename(moved)
            replacement.rename(app)

        result, _ = traced(root, [release, "trust-root", app, root1], env, cwd=root,
                           inject="fsync:delay_enter=2s:when=1",
                           during=lambda: at_syscall("fsync", lambda line: f"<{app}/" in line, move_workspace))
        assert snapshot(app) == before
        passed(result)
        assert json.loads((moved / "app.json").read_bytes()) == dict(json.loads(original), toolchainTrustMigrated=True)
        assert (moved / ".exact/trust-state.json").read_bytes() == accepted

    with test.subTest(enrollment="atomic save at the final exchange"):
        app = app_copy("hello", "atomic-save")
        config = app / "app.json"
        saved = app / "editor-save"
        write(saved, dict(json.loads(original), concurrentEdit=True))
        editor_bytes = saved.read_bytes()
        editor_inode = saved.stat().st_ino
        result, log = traced(root, [release, "trust-root", app, root1], env, cwd=root,
                             inject=f"{rename_call}:delay_enter=2s:when={rename_count}",
                             during=lambda: at_syscall(rename_call, lambda line: enrollment_rename(line, config),
                                                       lambda: saved.replace(config)))
        refused_naming(result, "toolchain.app-changed", "unchanged regular app.json")
        assert config.read_bytes() == editor_bytes and config.stat().st_ino == editor_inode
        passed(enroll(app, root1))
        assert json.loads(config.read_bytes()) == dict(json.loads(editor_bytes), toolchainTrustMigrated=True)

    for during_sync in (False, True):
        with test.subTest(enrollment="editor saves after the exchange", during_sync=during_sync):
            app = app_copy("hello", f"post-exchange-save-{during_sync}")
            config, saved = app / "app.json", app / "editor-save"
            write(saved, dict(json.loads(original), concurrentEdit=True))
            editor_bytes, editor_inode = saved.read_bytes(), saved.stat().st_ino

            def edit_after_exchange():
                deadline = time.monotonic() + 5
                while not json.loads(config.read_bytes()).get("toolchainTrustMigrated"):
                    assert time.monotonic() < deadline, "the stamp was never exchanged"
                    time.sleep(0.005)
                if during_sync:
                    at_syscall("fsync", lambda line: f"<{app}>" in line, lambda: saved.replace(config))
                else:
                    saved.replace(config)

            delay = (f"fsync:delay_enter=1s:when={after_exchange_sync}" if during_sync
                     else f"{rename_call}:delay_exit=1s:when={rename_count}")
            result, _ = traced(root, [release, "trust-root", app, root1], env, cwd=root,
                               inject=delay, during=edit_after_exchange)
            refused_naming(result, "toolchain.app-saved", "saved file")
            assert config.read_bytes() == editor_bytes and config.stat().st_ino == editor_inode
            stages = list(app.glob(".trust-stage-*"))
            assert len(stages) == 1 and stages[0].read_bytes() == original

    for in_place in (False, True):
        with test.subTest(enrollment="editor save displaced when the enrollment stops", in_place=in_place):
            app = app_copy("hello", f"stopped-exchange-{in_place}")
            config, saved = app / "app.json", app / "editor-save"
            write(saved, dict(json.loads(original), concurrentEdit=True))
            editor_bytes, editor_inode = saved.read_bytes(), saved.stat().st_ino
            argv = [release, "trust-root", app, root1]
            def stop_after_displacing_editor(tracer):
                at_syscall(rename_call, lambda line: names_rename(line, config), lambda: saved.replace(config))
                deadline = time.monotonic() + 5
                while not json.loads(config.read_bytes()).get("toolchainTrustMigrated"):
                    assert time.monotonic() < deadline, "the stamp was never exchanged"
                    time.sleep(0.005)
                child, = Path(f"/proc/{tracer.pid}/task/{tracer.pid}/children").read_text().split()
                os.kill(int(child), signal.SIGKILL)

            result, trace = traced(
                root, argv, env, cwd=root,
                inject=f"{rename_call}:delay_enter=1s:delay_exit=1s:when={rename_count}",
                tracee_schedule=stop_after_displacing_editor,
            )
            assert result.returncode == -signal.SIGKILL, trace
            assert json.loads(config.read_bytes())["toolchainTrustMigrated"]
            if in_place:
                # The newest save rewrites the stamp's own file: recovery must not take it back.
                stamp_inode = config.stat().st_ino
                newest = json.dumps(dict(json.loads(config.read_bytes()), newestSave=True)).encode() + b"\n"
                with config.open("r+b") as file:
                    file.write(newest)
                    file.truncate()
                refused_naming(enroll(app, root1), "toolchain.app-saved", "saved file")
                assert config.read_bytes() == newest and config.stat().st_ino == stamp_inode
                stage, = app.glob(".trust-stage-*")
                assert stage.read_bytes() == editor_bytes and stage.stat().st_ino == editor_inode
                assert (app / ".toolchain-app-exchange.json").is_file()
                continue
            refused_naming(enroll(app, root1), "toolchain.app-changed", "unchanged regular app.json")
            assert config.read_bytes() == editor_bytes and config.stat().st_ino == editor_inode
            passed(enroll(app, root1))
            assert json.loads(config.read_bytes()) == dict(json.loads(editor_bytes), toolchainTrustMigrated=True)

    with test.subTest(enrollment="write to the displaced file during the sync"):
        app = app_copy("hello", "displaced-write")
        config = app / "app.json"
        late = json.dumps(dict(json.loads(original), lateWrite=True)).encode() + b"\n"
        with config.open("r+b") as held:
            def write_through_the_held_original():
                deadline = time.monotonic() + 5
                while not json.loads(config.read_bytes()).get("toolchainTrustMigrated"):
                    assert time.monotonic() < deadline, "the stamp was never exchanged"
                    time.sleep(0.005)

                def late_write():
                    held.write(late)
                    held.truncate()
                    held.flush()

                at_syscall("fsync", lambda line: f"<{app}>" in line, late_write)

            result, _ = traced(root, [release, "trust-root", app, root1], env, cwd=root,
                               inject=f"fsync:delay_enter=1s:when={after_exchange_sync}",
                               during=write_through_the_held_original)
        refused_naming(result, "toolchain.app-saved", "saved file")
        assert json.loads(config.read_bytes())["toolchainTrustMigrated"]
        stage, = app.glob(".trust-stage-*")
        assert stage.read_bytes() == late
        # The retry puts the late write back as app.json, and the next run stamps it.
        refused_naming(enroll(app, root1), "toolchain.app-changed", "unchanged regular app.json")
        assert config.read_bytes() == late and not list(app.glob(".trust-stage-*"))
        passed(enroll(app, root1))
        assert json.loads(config.read_bytes()) == dict(json.loads(late), toolchainTrustMigrated=True)

    with test.subTest(enrollment="stamped retry while app.json is replaced"):
        app = app_copy("hello", "stamped-retry")
        config = app / "app.json"
        passed(enroll(app, root1))
        argv = [release, "trust-root", app, root1]
        result, log = traced(root, argv, env, cwd=root)
        passed(result)
        syncs = [line for line in log if line.startswith("fsync(")]
        final = max(i for i, line in enumerate(syncs, 1) if f"<{app}>" in line)
        unstamped = app / "unstamped-save"
        unstamped.write_bytes(original)
        result, _ = traced(root, argv, env, cwd=root, inject=f"fsync:delay_enter=1s:when={final}",
                           during=lambda: at_syscall("fsync", lambda line: f"<{app}>" in line,
                                                     lambda: unstamped.replace(config)))
        refused_naming(result, "toolchain.app-changed", "unchanged regular app.json")
        assert config.read_bytes() == original
        passed(enroll(app, root1))
        assert json.loads(config.read_bytes()) == dict(json.loads(original), toolchainTrustMigrated=True)

    with test.subTest(enrollment="checkpoint swapped around its read"):
        app = app_copy("hello", "swapped-checkpoint")
        config, exact = app / "app.json", app / ".exact"
        state = exact / "trust-state.json"
        passed(enroll(app, root1))
        config.write_bytes(original)
        verified = state.read_bytes()
        argv = [release, "trust-root", app, root1]
        result, log = traced(root, argv, env, cwd=root, calls=",openat")
        passed(result)
        config.write_bytes(original)
        opened = next(i for i, line in enumerate(log) if line.startswith("openat(") and '"trust-state.json"' in line)
        opens = sum(line.startswith("openat(") for line in log[:opened + 1])
        syncs = [line for line in log if line.startswith("fsync(")]
        exact_sync = next(i for i, line in enumerate(syncs, 1) if f"<{exact}>" in line)
        # The file at the name before and after the read is one the command never verified.
        unread, read = root / "unread-checkpoint", root / "read-checkpoint"
        write(state, dict(json.loads(verified), root_version=2))
        os.link(state, unread)
        read.write_bytes(verified)
        result, _ = traced(
            root, argv, env, cwd=root, calls=",openat",
            inject=[f"openat:delay_enter=1s:when={opens}", f"fsync:delay_enter=1s:when={exact_sync}"],
            during=lambda: (
                at_syscall("openat", lambda line: '"trust-state.json"' in line, lambda: read.replace(state)),
                at_syscall("fsync", lambda line: f"<{exact}>" in line, lambda: unread.replace(state)),
            ))
        refused_naming(result, "toolchain.trust-state-invalid", "trust checkpoint")
        assert config.read_bytes() == original
        assert json.loads(state.read_bytes())["root_version"] == 2

    for which in ("directory", "checkpoint"):
        with test.subTest(enrollment=f"trust {which} moved after the rename"):
            app = app_copy("hello", f"detached-{which}")
            config, exact = app / "app.json", app / ".exact"
            state = exact / "trust-state.json"
            detached = root / f"held-{which}"

            def detach():
                if which == "directory":
                    exact.rename(detached)
                    exact.mkdir()
                else:
                    state.rename(detached)
                    state.write_text("replacement checkpoint\n")

            result, _ = traced(root, [release, "trust-root", app, root1], env, cwd=root,
                               inject=f"fsync:delay_enter=1s:when={sync}",
                               during=lambda: at_syscall("fsync", lambda line: f"<{exact}>" in line, detach))
            refused_naming(result, "toolchain.trust-state-invalid", "trust checkpoint")
            assert config.read_bytes() == original
            if which == "directory":
                exact.rmdir()
                detached.rename(exact)
            else:
                detached.replace(state)
            passed(enroll(app, root1))

    with test.subTest(enrollment="checkpoint rewritten in place after the rename"):
        app = app_copy("hello", "rewritten-checkpoint")
        config, exact = app / "app.json", app / ".exact"
        state = exact / "trust-state.json"
        verified = {}

        def rewrite_in_place():
            data = state.read_bytes()
            assert data.count(b'"root_version": 1,') == 1, data
            verified.update(data=data, inode=state.stat().st_ino)
            # Same file, mode and length: only the bytes differ from what enrollment verified.
            with state.open("r+b") as file:
                file.write(data.replace(b'"root_version": 1,', b'"root_version": 2,'))

        result, _ = traced(root, [release, "trust-root", app, root1], env, cwd=root,
                           inject=f"fsync:delay_enter=1s:when={sync}",
                           during=lambda: at_syscall("fsync", lambda line: f"<{exact}>" in line, rewrite_in_place))
        refused_naming(result, "toolchain.trust-state-invalid", "trust checkpoint")
        assert config.read_bytes() == original
        assert state.stat().st_ino == verified["inode"] and len(state.read_bytes()) == len(verified["data"])
        assert json.loads(state.read_bytes())["root_version"] == 2
        state.write_bytes(verified["data"])
        passed(enroll(app, root1))

    with test.subTest(enrollment="expiry while waiting for the lock"):
        expiring = root / "expiring-root.txt"
        expiry = int(time.time()) + 3
        expiring.write_bytes(signed_with_dates(root1, root_key, root, expiry - 60, expiry))
        app = app_copy("hello", "expiry-at-lock")
        before = snapshot(app)
        lock = os.open(app, os.O_RDONLY)
        try:
            fcntl.flock(lock, fcntl.LOCK_EX)
            with subprocess.Popen([release, "trust-root", app, expiring], cwd=root, env=env,
                                  stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as pending:
                try:
                    waits_for_lock(pending)
                    assert time.time() < expiry, "the root expired before enrollment reached the lock"
                    time.sleep(expiry - time.time() + 0.1)
                finally:
                    fcntl.flock(lock, fcntl.LOCK_UN)
                out, err = pending.communicate(timeout=10)
                result = subprocess.CompletedProcess(pending.args, pending.returncode, out, err)
        finally:
            os.close(lock)
        refused_naming(result, "toolchain.trust-refused", "RootExpired")
        assert snapshot(app) == before


enrollment_rename = names_rename


class Prebuilt(unittest.TestCase):
    def test_signed_release_builds_without_rust(self):
        assert PACK, "set EXACT_TOOLCHAIN_TEST_PACK to a pack of the current committed revision"
        pack = Path(PACK).resolve()
        assert os.environ.get("EXACT_TOOLCHAIN_TEST_SIGNING_KEY"), "use the fixture signing key pinned by the pack"
        with tempfile.TemporaryDirectory(prefix="exact-prebuilt-") as folder:
            root = Path(folder)
            s = Slice(root, None)
            s.pack = pack
            record = examine_pack(pack)
            digest, revision = record["hash"], record["commit"]
            pin, blob = f"sha256:{digest}", f"{digest}.tar.gz"
            release = root / "exact-bootstrap"
            shutil.copy2(pack / release.name, release)
            dev = root / "development-bootstrap"
            shutil.copy2(CHECKOUT / "target/debug" / release.name, dev)
            assert passed(command(release, "target")).strip() == record["target"]

            keys = [root / name for name in ("root.der", "targets.der", "timestamp.der", "next-root.der")]
            public = passed(command("bun", "-e", FIXTURE_CRYPTO, "public", s.key))
            for key in keys:
                passed(command("bun", "-e", FIXTURE_CRYPTO, "generate", key))
            roots = root / "roots"
            publisher = BINS / "exact-toolchain-publish"
            passed(timed("publish --trust-init", [
                publisher, "--trust-init", roots, "exact.toolchain", "stable", *keys[:3],
            ], env=s.env))
            root1 = roots / "root.1.txt"

            def publish(expected, trusted_root):
                return passed(timed("publish --trust-bridge", [
                    *s.publisher(revision, expected), "--trust-bridge", trusted_root, *keys[1:3],
                ], env=s.env))

            s.qualify(revision, True)
            assert "at sequence 1" in publish("absent", root1)
            trust = s.origin / "trust"
            roles = (s.head, trust / "targets.txt", trust / "timestamp.txt")
            first = [path.read_bytes() for path in roles]
            assert (trust / root1.name).read_bytes() == root1.read_bytes()
            assert all((s.origin / f"{row['hash']}.tar.gz").is_file()
                       for row in [record, *record["parts"].values()])

            env = dict(PATH=CLEAN_PATH, HOME=folder, TMPDIR=folder)
            for binary in ("rustc", "cargo"):
                check = timed(f"which {binary}", ["/usr/bin/which", binary], cwd=root, env=env)
                assert check.returncode == 1 and not check.stdout and not check.stderr

            def app_copy(name, suffix, initial_pin=pin):
                app = root / f"{name}-{suffix}"
                shutil.copytree(CHECKOUT / "apps" / name, app)
                app_file = app / "app.json"
                write(app_file, dict(json.loads(app_file.read_bytes()), toolchain=initial_pin))
                return app

            def enroll(launcher, app, path, clean_env):
                return timed("bootstrap trust-root", [launcher, "trust-root", app, path],
                             cwd=root, env=clean_env)

            def update(launcher, app, origin, cache, clean_env, *flags, airgapped=False):
                return timed("bootstrap update " + " ".join(flags),
                             [launcher, app, origin, cache, *(["--airgapped-origin"] if airgapped else []),
                              "--", "update", *flags],
                             cwd=root, env=clean_env)

            enrollment_checks(self, root, release, root1, keys[0], env, app_copy)
            hello = app_copy("hello", "directory")
            passed(enroll(release, hello, root1, env))

            cache = root / "signed-cache"
            state = hello / ".exact/trust-state.json"
            before = snapshot(hello)
            refused_naming(update(release, hello, s.origin, cache, env), "toolchain.origin-invalid", "--airgapped-origin")
            unopened = root / "unopened-site"
            result, trace = clean_build(root, release, env, hello, s.origin, cache, unopened, trace=True)
            assert result.returncode == 3 and not result.stdout
            assert result.stderr.startswith("toolchain.origin-invalid:") and "--airgapped-origin" in result.stderr
            assert_execs(trace, release)
            assert snapshot(hello) == before and not cache.exists() and not unopened.exists()
            passed(update(release, hello, s.origin, cache, env, airgapped=True))
            assert json.loads(state.read_bytes())["targets_seq_floor"] == 1
            assert json.loads((hello / "app.json").read_bytes())["toolchainRelease"]["sequence"] == 1
            for row in [record, *record["parts"].values()]:
                assert (cache / row["hash"] / ".complete.json").is_file()
                archive = f"{row['hash']}.tar.gz"
                assert (cache / archive).read_bytes() == (s.origin / archive).read_bytes()
            assert not list(root.glob(".update-*.stage"))
            unopened_cache = root / "unopened-cache"
            installed_env = dict(env, EXACT_TOOLCHAIN_ORIGIN=str(s.origin), EXACT_TOOLCHAIN_CACHE=str(unopened_cache))
            before = snapshot(hello)
            refused_naming(command(cache / digest / "bin/exact", "update", cwd=hello, env=installed_env),
                           "toolchain.origin-invalid", "--airgapped-origin")
            assert snapshot(hello) == before and not unopened_cache.exists()
            parts_app = app_copy("hello", "directory-parts")
            parts_cache = root / "parts-cache"
            passed(command(release, parts_app, s.origin, parts_cache, "--airgapped-origin",
                           "--", "version", env=env))
            parts_core = parts_cache / digest
            parts_env = dict(env, EXACT_TOOLCHAIN_ROOT=str(parts_core), CHROME="/bin/false",
                             EXACT_TOOLCHAIN_ORIGIN=str(s.origin), EXACT_TOOLCHAIN_CACHE=str(parts_cache))
            browser = ("open", "web", "/", "--json")
            direct = command(parts_core / "bin/exact", *browser, cwd=parts_app, env=parts_env)
            assert direct.returncode != 0 and "toolchain.origin-invalid" in direct.stdout + direct.stderr
            assert not any((parts_cache / part["hash"]).exists() for part in record["parts"].values())
            authorized = command(release, parts_app, s.origin, parts_cache, "--airgapped-origin",
                                 "--", *browser, env=parts_env)
            assert "toolchain.origin-invalid" not in authorized.stdout + authorized.stderr
            for part in record["parts"].values():
                assert (parts_cache / part["hash"] / ".complete.json").is_file(), authorized
                name = f"{part['hash']}.tar.gz"
                assert (parts_cache / name).read_bytes() == (s.origin / name).read_bytes()

            moved_app = app_copy("hello", "current-move")
            shutil.rmtree(moved_app)
            shutil.copytree(hello, moved_app)
            replacement = root / "replacement-workspace"
            shutil.copytree(hello, replacement)
            replacement_state = replacement / ".exact/trust-state.json"
            replacement_state.write_bytes(b"replacement checkpoint\n")
            parked = root / "parked-workspace"
            current = [release, moved_app, s.origin, cache, "--airgapped-origin", "--", "update", "--core-only"]
            # The static bootstrap's C library opens with `open`, a dynamic one with `openat`.
            result, log = traced(root, current, env, cwd=root, calls=",open,openat", strings=4096)
            passed(result)
            def core_manifest(line):
                return line.startswith(("open(", "openat(")) and str(cache / digest / "manifest.json") in line
            index = next(i for i, line in enumerate(log) if core_manifest(line))
            call = log[index].split("(", 1)[0]
            opened = sum(line.startswith(f"{call}(") for line in log[:index + 1])
            before_move = snapshot(moved_app)
            before_replacement = snapshot(replacement)

            def rename_workspace():
                moved_app.rename(parked)
                replacement.rename(moved_app)

            result, _ = traced(root, current, env, cwd=root, calls=",open,openat", strings=4096,
                               inject=f"{call}:delay_enter=1s:when={opened}",
                               during=lambda: at_trace(
                                   root, lambda line: core_manifest(line) and " = " not in line,
                                   rename_workspace))
            refused_naming(result, "toolchain.directory-changed", "was replaced while it ran")
            assert snapshot(moved_app) == before_replacement
            assert snapshot(parked) == before_move

            oversized = app_copy("hello", "oversized-manifest")
            config = oversized / "app.json"
            write(config, dict(json.loads(config.read_bytes()), padding="x" * (1024 * 1024)))
            launch = command(release, oversized, s.origin, cache, "--airgapped-origin", "--", "version", env=env)
            passed(launch)
            assert "fetched_bytes=0" in launch.stderr

            for name, app in (("hello", hello), ("notes", app_copy("notes", "directory"))):
                out = root / f"{name}-signed"
                result, trace = clean_build(root, release, env, app, s.origin, cache, out,
                                            trace=True, airgapped=True)
                report = json.loads(passed(result))
                check_pages(name, out, report)
                if name == "hello":
                    different = root / "changed-hello"
                    different.mkdir()
                    emitted = (out / "index.html").read_bytes()
                    changed = emitted.replace(b"<head>", b"<HEAD>", 1)
                    assert changed != emitted and len(changed) == len(emitted)
                    (different / "index.html").write_bytes(changed)
                    with self.assertRaisesRegex(AssertionError, "Hello index.html SHA-256 differs"):
                        check_pages(name, different, report)
                assert_execs(trace, release, cache / digest / "bin/exact")
                payloads = set()
                for component in (record, *record["parts"].values()):
                    installed = component["hash"]
                    payloads.update(cache / installed / path for path in component["files"] if path != "manifest.json")
                    payloads.update(path / f"{installed}.tar.gz" for path in (cache, s.origin))
                opens = [line for line in trace if re.search(r"\bopen(at2?)?\(", line)]
                assert not [line for line in opens if any(f"<{path}>" in line or f'"{path}"' in line
                                                         for path in payloads)], opens
                assert "fetched_bytes=0" in result.stderr
                print(f"{name} warm: two execs, zero archive or payload opens")

            cached = cache / digest / "bin/exact"
            pristine = cached.read_bytes()
            marker = cached.parent.parent / ".complete.json"
            completed = marker.read_bytes()
            times = cached.stat()
            flip_byte(cached)
            refused_out = root / "corrupt-cache"
            second, nanos = divmod(times.st_mtime_ns, 1_000_000_000)
            same_second = second * 1_000_000_000 + (nanos + 500_000_000) % 1_000_000_000
            for verify, modified in ((False, same_second), (True, times.st_mtime_ns)):
                os.utime(cached, ns=(times.st_atime_ns, modified))
                assert cached.stat().st_size == times.st_size and cached.stat().st_mtime_ns == modified
                result, trace = clean_build(root, release, env, hello, s.origin, cache, refused_out,
                                            trace=True, verify=verify, airgapped=True)
                assert result.returncode == 3 and not result.stdout
                assert result.stderr.startswith("toolchain.manifest-mismatch:") and "bin/exact" in result.stderr
                assert_execs(trace, release)
                assert not refused_out.exists()
            assert marker.read_bytes() == completed
            cached.write_bytes(pristine)
            os.utime(cached, ns=(times.st_atime_ns, times.st_mtime_ns))

            dry = app_copy("hello", "corrupt-archive")
            corrupt_origin = root / "corrupt-origin"
            corrupt_origin.mkdir()
            shutil.copy2(s.origin / blob, corrupt_origin / blob)
            flip_byte(corrupt_origin / blob)
            rejected_cache, rejected_out = root / "rejected-cache", root / "rejected-site"
            result, trace = clean_build(root, release, env, dry, corrupt_origin, rejected_cache,
                                        rejected_out, trace=True, airgapped=True)
            assert result.returncode == 3 and not result.stdout
            assert result.stderr.startswith("toolchain.hash-mismatch:") and blob in result.stderr
            assert_execs(trace, release)
            assert not rejected_cache.exists() and not rejected_out.exists()

            assert "at sequence 2" in publish(sha(first[0]), root1)
            passed(update(release, hello, s.origin, cache, env, "--check", airgapped=True))
            assert json.loads(state.read_bytes())["targets_seq_floor"] == 2
            second = [path.read_bytes() for path in roles]
            before = snapshot(hello)
            passed(enroll(release, hello, root1, env))
            assert snapshot(hello) == before
            for path, contents in zip(roles, first):
                path.write_bytes(contents)
            refused_naming(update(release, hello, s.origin, cache, env, "--check", airgapped=True),
                           "toolchain.trust-refused", "TimestampRollback")
            assert snapshot(hello) == before
            for path, contents in zip(roles, second):
                path.write_bytes(contents)
            invalidate_signature(roles[2])
            refused_naming(update(release, hello, s.origin, cache, env, "--check", airgapped=True),
                           "toolchain.trust-refused", "InsufficientSignatures")
            assert snapshot(hello) == before
            roles[2].write_bytes(second[2])
            roles[2].write_bytes(expired_timestamp(roles[2], keys[2], root))
            refused_naming(update(release, hello, s.origin, cache, env, "--check", airgapped=True),
                           "toolchain.trust-refused", "TimestampExpired")
            assert snapshot(hello) == before
            continued = root / "hello-after-expiry"
            check_pages("hello", continued, json.loads(passed(
                clean_build(root, release, env, hello, s.origin, cache, continued, airgapped=True))))
            roles[2].write_bytes(second[2])

            held_state = root / "held-trust-state.json"
            state.rename(held_state)
            try:
                refused_naming(enroll(release, hello, root1, env), "toolchain.trust-downgrade", "restore")
                assert not state.exists()
            finally:
                held_state.rename(state)

            passed(timed("publish --trust-rotate-root", [
                publisher, "--trust-rotate-root", trust, root1, keys[0], keys[3], *keys[1:3],
            ], env=s.env))
            root2 = trust / "root.2.txt"
            assert "at sequence 3" in publish(sha(second[0]), root2)
            for tls, launcher in [(True, release), (False, dev)]:
                with self.subTest(tls=tls), hosted(s, tls=tls) as server:
                    url_env = dict(env, SSL_CERT_FILE=str(root / "tls-ca.pem")) if tls else dict(
                        env, EXACT_TOOLCHAIN_DEV_PUBLIC_KEY_HEX=public)
                    transport = "https" if tls else "http"
                    notes = app_copy("notes", transport, f"sha256:{'0' * 64}")
                    remote_cache = root / f"{transport}-cache"
                    if tls:
                        before_rotation = snapshot(hello)
                        signed_root = root2.read_bytes()
                        invalidate_signature(root2)
                        try:
                            refused_naming(update(launcher, hello, server.url, cache, url_env, "--check"),
                                           "toolchain.trust-refused", "InsufficientSignatures")
                            assert snapshot(hello) == before_rotation
                        finally:
                            root2.write_bytes(signed_root)
                        passed(update(launcher, hello, server.url, cache, url_env, "--check"))
                        assert json.loads(state.read_bytes())["root_version"] == 2
                        refused_naming(enroll(release, hello, root1, env), "toolchain.trust-refused", "already")
                    else:
                        refused_naming(update(release, notes, server.url, remote_cache, env),
                                       "toolchain.origin-invalid", "HTTPS")
                        assert not server.requests and not remote_cache.exists()
                    passed(enroll(launcher, notes, root1, url_env))
                    server.requests.clear()
                    assert not remote_cache.exists()
                    if tls:
                        signed = s.head.read_bytes()
                        before = snapshot(notes)
                        write(s.head, dict(json.loads(signed), core_sha256="0" * 64))
                        refused_naming(update(launcher, notes, server.url, remote_cache, url_env, "--core-only"),
                                       "toolchain.head-signature", "signature does not verify")
                        assert snapshot(notes) == before and not remote_cache.exists()
                        assert server.requests == ["/stream/head.json"]
                        s.head.write_bytes(signed)
                        server.requests.clear()
                    passed(update(launcher, notes, server.url, remote_cache, url_env,
                                  *(["--core-only"] if tls else [])))
                    assert json.loads((notes / ".exact/trust-state.json").read_bytes())["root_version"] == 2
                    applied = json.loads((notes / "app.json").read_bytes())
                    assert applied["toolchain"] == pin and applied["toolchainRelease"]["sequence"] == 3
                    assert server.requests[:5] == [
                        f"/stream/{name}" for name in ("head.json", "trust/root.2.txt", "trust/root.3.txt",
                                                       "trust/timestamp.txt", "trust/targets.txt")]
                    out = root / f"notes-{transport}-signed"
                    check_pages("notes", out, json.loads(passed(
                        clean_build(root, launcher, url_env, notes, server.url, remote_cache, out))))
                    assert (out / "index.html").read_bytes() == (root / "notes-signed/index.html").read_bytes()
                    assert (out / "404.html").read_bytes() == (root / "notes-signed/404.html").read_bytes()
                    assert server.requests[5] == f"/stream/commits/{revision}.json"
                    components = [record] if tls else [record, *record["parts"].values()]
                    archives = [f"/stream/{row['hash']}.tar.gz" for row in components]
                    assert sorted(server.requests[6:]) == sorted(archives), server.requests
                    assert {path.name for path in remote_cache.iterdir() if path.is_dir()} == {
                        row["hash"] for row in components}
                    if tls:
                        copied = root / "notes-current"
                        shutil.copytree(notes, copied)
                        empty = root / "https-current-cache"
                        config = (copied / "app.json").read_bytes()
                        server.requests.clear()
                        assert "is current" in passed(
                            update(launcher, copied, server.url, empty, url_env, "--core-only"))
                        assert (copied / "app.json").read_bytes() == config
                        assert {path.name for path in empty.iterdir() if path.is_dir()} == {digest}
                        assert (empty / digest / ".complete.json").is_file()
                        assert (empty / blob).read_bytes() == (s.origin / blob).read_bytes()
                        assert [path for path in server.requests if path.endswith(".tar.gz")] == [f"/stream/{blob}"]
                        server.requests.clear()
                        assert "is current" in passed(
                            update(launcher, copied, server.url, empty, url_env, "--core-only"))
                        assert not [path for path in server.requests if path.endswith(".tar.gz")]
                    cold = root / f"{transport}-pinned-cache"
                    server.requests.clear()
                    cold_out = root / f"notes-{transport}-cold"
                    result, trace = clean_build(root, launcher, url_env, notes, server.url, cold,
                                                cold_out, trace=True)
                    check_pages("notes", cold_out, json.loads(passed(result)))
                    assert_execs(trace, launcher, cold / digest / "bin/exact")
                    assert any("rename" in line and f'"{cold / digest}"' in line and line.endswith("= 0")
                               for line in trace), trace
                    assert (cold / digest / ".complete.json").is_file()
                    assert f"fetched_bytes={record['archive_bytes']}" in result.stderr
                    assert server.requests == [f"/stream/{blob}"]
