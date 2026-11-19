"""Exercise the built publisher, bootstrap and update verb against one directory."""
import fcntl
import hashlib
import json
import os
from pathlib import Path
from select import select
import random
import subprocess
import sys
import tempfile
import time
import unittest

TARGET = "x86_64-unknown-linux-gnu"
FIRST, SECOND = "1" * 40, "2" * 40
BINS = Path(sys.argv[1]).resolve()
COUNTS = os.environ.get("EXACT_TOOLCHAIN_TEST_RELEASE") != "1"

FIXTURE_CRYPTO = """
import {createPrivateKey, createPublicKey, generateKeyPairSync, sign} from "node:crypto";
import {readFileSync, writeFileSync} from "node:fs";
const [operation, path, message] = process.argv.slice(1);
if (operation === "generate") {
    const {privateKey} = generateKeyPairSync("ed25519");
    writeFileSync(path, privateKey.export({type: "pkcs8", format: "der"}), {mode: 0o600});
}
const key = createPrivateKey({key: readFileSync(path), type: "pkcs8", format: "der"});
if (key.asymmetricKeyType !== "ed25519") throw new Error("Use an Ed25519 fixture key");
const bytes = operation === "sign"
    ? sign(null, readFileSync(message), key)
    : createPublicKey(key).export({type: "spki", format: "der"}).subarray(-32);
process.stdout.write(bytes.toString("hex"));
"""



def sha(data):
    return hashlib.sha256(data).hexdigest()


def write(path, value):
    path.write_text(json.dumps(value) + "\n")


def command(*args, cwd=None, env=None):
    return subprocess.run(args, cwd=cwd, env=env, capture_output=True, text=True, timeout=10)


def passed(result):
    assert result.returncode == 0, (result.args, result.stdout, result.stderr)
    return result.stdout


def refused(result, code):
    assert result.returncode != 0, (code, result.stdout)
    assert code in result.stdout + result.stderr, (code, result.stdout, result.stderr)
    print(f"refused {code}")


def snapshot(root):
    return {
        str(p.relative_to(root)): (p.stat().st_mode, p.read_bytes() if p.is_file() else None)
        for p in root.rglob("*")
    }


def update_schema():
    ops = json.loads(passed(command(BINS / "exact", "ops", "update", "--json")))
    row, = ops["result"]["operations"]
    return row["output_schema"]["properties"]["result"]["anyOf"][1]


def update_result(output, schema):
    envelope = json.loads(passed(output))
    assert envelope["verdict"] == "pass" and envelope["verb"] == "update"
    assert envelope["findings"] == []
    result = envelope["result"]
    assert set(result) == set(schema["required"]), result
    for name, property_ in schema["properties"].items():
        if "type" in property_:
            assert type(result[name]) is {"integer": int, "string": str}[property_["type"]], result
        else:
            assert result[name] in property_["enum"], result
    return result


def abort_waiting(argv, directory, env):
    lock = os.open(directory, os.O_RDONLY)
    try:
        fcntl.flock(lock, fcntl.LOCK_EX)
        pending = subprocess.Popen(argv, cwd=directory, env=env,
                                   stderr=subprocess.PIPE, text=True)
        try:
            if COUNTS:
                assert select([pending.stderr], [], [], 10)[0], "no pre-lock stage was reached"
                marker = ("toolchain-app-lock" if Path(argv[0]).name == "exact"
                          else "toolchain-read qualification ")
                assert pending.stderr.readline().startswith(marker)
            else:
                # x86-64 Linux's flock syscall. Development uses stage output.
                syscall = Path(f"/proc/{pending.pid}/syscall")
                deadline = time.monotonic() + 3
                while pending.poll() is None and time.monotonic() < deadline:
                    if syscall.read_text().split()[0] == "73":
                        break
                    time.sleep(0.005)
                else:
                    raise AssertionError(f"{argv[0]} did not wait for the directory lock")
        finally:
            pending.terminate()
            assert pending.wait(timeout=10) < 0
            pending.stderr.close()
    finally:
        os.close(lock)


class Slice:
    def __init__(self, root, schema):
        self.schema = schema
        self.app, self.origin, self.pack, self.qual, self.cache = (
            root / name for name in ("app", "origin", "pack", "qualifications", "cache")
        )
        for directory in (self.app, self.origin, self.pack, self.qual, self.pack / "commits"):
            directory.mkdir()
        self.key = Path(os.environ.get("EXACT_TOOLCHAIN_TEST_SIGNING_KEY", root / "signing.der"))
        operation = "public" if self.key.exists() else "generate"
        pub = passed(command("bun", "-e", FIXTURE_CRYPTO, operation, self.key))
        self.env = dict(
            os.environ, EXACT_TOOLCHAIN_ORIGIN=str(self.origin),
            EXACT_TOOLCHAIN_DEV_PUBLIC_KEY_HEX=pub if COUNTS else "0" * 64,
            EXACT_TOOLCHAIN_WORK_COUNTS="1",
        )
        self.head = self.origin / "head.json"
        self.app_file = self.app / "app.json"

    def build(self, commit, size, names):
        parts = {}
        pins_path = self.pack / "pins.json"
        for name, entry in (*names, ("core", "bin/exact")):
            source = self.pack / (commit + name)
            path = source / entry
            path.parent.mkdir(parents=True)
            path.write_text("#!/bin/sh\nprintf 'pinned fixture ran\\n'\n")
            path.chmod(0o755)
            (source / "payload").write_bytes(random.Random(commit + name).randbytes(size))
            pins = parts if name == "core" else {}
            write(pins_path, {n: {"sha256": p["hash"], "archive_bytes": p["archive_bytes"]} for n, p in pins.items()})
            packed = json.loads(passed(command(
                BINS / "exact-bootstrap", "pack", source, commit, TARGET, self.pack, name, pins_path
            )))
            if name != "core":
                parts[name] = packed
        row = dict(packed, commit=commit, target=TARGET, parts=parts, packed_sequence=int(commit[0]))
        write(self.pack / "commits" / f"{commit}.json", row)
        return row

    def qualify(self, commit, green):
        write(self.qual / f"{commit}.json", {
            "schema": 1, "revision": commit, "scope": "default-features/current-host",
            "host_os": "linux", "host_arch": "x86_64", "gate": {"passed": green},
        })

    def publisher(self, commit, expected, pack=None):
        return [BINS / "exact-toolchain-publish", pack or self.pack, self.qual, self.origin, commit, expected, self.key]

    def publish(self, commit, expected):
        return command(*self.publisher(commit, expected), env=self.env)

    def update(self, *args):
        return command(BINS / "exact", "update", "--json", *args, cwd=self.app, env=self.env)

    def bootstrap(self, *args):
        return command(
            BINS / "exact-bootstrap", self.app, self.origin, self.cache, "--", *args, env=self.env
        )

    def reads(self, result, expected):
        if COUNTS:
            assert_reads(result.stderr, expected)

    def check(self, pin):
        before = snapshot(self.app)
        start = time.monotonic()
        output = self.update("--check")
        elapsed = (time.monotonic() - start) * 1000
        result = update_result(output, self.schema)
        head_bytes = self.head.stat().st_size
        assert result["toolchain"] == f"sha256:{pin}" and head_bytes <= 512, (result, head_bytes)
        assert result["status"] in ("available", "current"), result
        assert elapsed <= 250, elapsed
        self.reads(output, {"head": [head_bytes]})
        assert snapshot(self.app) == before
        print(f"check {head_bytes} bytes, {elapsed:.1f} ms")
        return result

    def sign_head(self, values):
        fields = ("sequence", "target", "commit", "record_sha256", "core_sha256")
        message = self.pack / "message"
        message.write_text("exact-toolchain-head-v1\n" + "".join(f"{values[k]}\n" for k in fields))
        signature = passed(command("bun", "-e", FIXTURE_CRYPTO, "sign", self.key, message))
        write(self.head, dict(values, signature=signature))

    def client_refuses(self, code):
        before = snapshot(self.app), snapshot(self.cache), snapshot(self.origin)
        refused(self.update(), code)
        refused(self.bootstrap("update"), code)
        assert before == (snapshot(self.app), snapshot(self.cache), snapshot(self.origin))


def assert_reads(log, expected):
    counts = {}
    for line in log.splitlines():
        if line.startswith("toolchain-read "):
            _, kind, size = line.split()
            counts.setdefault(kind, []).append(int(size))
    assert {kind: sorted(sizes) for kind, sizes in counts.items()} == {
        kind: sorted(sizes) for kind, sizes in expected.items()
    }, (counts, expected)
    print(f"origin reads {counts}")


def check_seeded_extra_read(head):
    head_bytes = len(head.read_bytes())
    try:
        assert_reads(f"toolchain-read head {head_bytes}\ntoolchain-read head {len(head.read_bytes())}", {"head": [head_bytes]})
    except AssertionError as failure:
        assert failure.args[0][0]["head"] == [head_bytes, head_bytes], failure
        print("refused seeded duplicate head read")
    else:
        raise AssertionError("the check accepted an extra record read")


def slice_check(root, size, names, schema):
    s = Slice(root, schema)
    first = s.build(FIRST, size, names)
    second = s.build(SECOND, size, names)
    app = {"name": "kept", "app": {"id": "com.exact.fixture", "name": "kept"}}
    write(s.app_file, dict(app, toolchain=f"sha256:{first['hash']}"))
    s.client_refuses("toolchain.offline")
    s.qualify(FIRST, True)
    s.qualify(SECOND, False)
    initial = s.publish(FIRST, "absent")
    passed(initial)
    s.reads(initial, {
        "qualification": [(s.qual / f"{FIRST}.json").stat().st_size],
        "record": [(s.pack / "commits" / f"{FIRST}.json").stat().st_size],
        "archive": [row["archive_bytes"] for row in (first, *first["parts"].values())],
    })
    old_head = s.head.read_bytes()
    before = snapshot(s.origin)
    refused(s.publish(SECOND, sha(old_head)), f"toolchain.unqualified: {SECOND}")
    assert before == snapshot(s.origin)

    s.qualify(SECOND, True)
    abort_waiting(s.publisher(SECOND, sha(old_head)), s.origin, s.env)
    assert before == snapshot(s.origin)
    print("aborted publisher left the origin unchanged")
    publishers = [subprocess.Popen(
        s.publisher(commit, sha(old_head)), env=s.env, stdout=subprocess.PIPE,
        stderr=subprocess.PIPE, text=True,
    ) for commit in (SECOND, SECOND)]
    results = []
    for p in publishers:
        out, err = p.communicate(timeout=10)
        results.append(subprocess.CompletedProcess(p.args, p.returncode, out, err))
    winner, = [result for result in results if result.returncode == 0]
    loser, = [result for result in results if result.returncode != 0]
    passed(winner)
    refused(loser, "toolchain.head-conflict")
    if COUNTS:
        assert "toolchain-write " not in loser.stderr, loser.stderr
    published = s.head.read_bytes()
    assert json.loads(published)["sequence"] == 2
    record = s.origin / "commits" / f"{SECOND}.json"
    assert record.read_bytes() == (s.pack / "commits" / f"{SECOND}.json").read_bytes()
    blob = s.origin / f"{second['hash']}.tar.gz"
    clean_blob = blob.read_bytes()
    blob.unlink()
    record_bytes = record.read_bytes()
    record.unlink()
    assert s.check(second["hash"])["status"] == "available"
    assert "sha256:" + second["hash"] in passed(s.bootstrap("update", "--check"))
    record.write_bytes(record_bytes)
    blob.write_bytes(clean_blob)
    assert not s.cache.exists()

    original = snapshot(s.app)
    abort_waiting([BINS / "exact", "update"], s.app, s.env)
    assert snapshot(s.app) == original and not s.cache.exists()
    print("aborted update left the pin and cache unchanged")

    head = json.loads(published)
    s.head.write_bytes(published + b" " * 512)
    s.client_refuses("toolchain.head-invalid")
    write(s.head, dict(head, signature="0" * 128))
    s.client_refuses("toolchain.head-signature")
    s.sign_head(dict(head, target="another-target"))
    s.client_refuses("toolchain.head-target")
    s.head.write_bytes(published)
    for archive in (second, *second["parts"].values()):
        path = s.origin / f"{archive['hash']}.tar.gz"
        content = path.read_bytes()
        path.write_bytes(bytes([content[0] ^ 1]) + content[1:])
        s.client_refuses("toolchain.hash-mismatch")
        path.write_bytes(content)
    record.write_bytes(record_bytes + b" ")
    s.client_refuses("toolchain.hash-mismatch")
    record.write_bytes(record_bytes)

    applied = s.update()
    assert update_result(applied, s.schema)["status"] == "updated"
    s.reads(applied, {
        "head": [len(published)], "record": [len(record_bytes)],
        "archive": [row["archive_bytes"] for row in (second, *second["parts"].values())],
    })
    installed = json.loads(s.app_file.read_text())
    assert installed == dict(app, toolchain=f"sha256:{second['hash']}",
                             toolchainRelease={"sequence": 2, "head_sha256": sha(published)})
    assert s.check(second["hash"])["status"] == "current"
    s.head.write_bytes(old_head)
    s.client_refuses("toolchain.head-stale")
    s.sign_head(dict(json.loads(old_head), sequence=2))
    s.client_refuses("toolchain.head-stale")
    s.head.write_bytes(published)

    assert passed(s.bootstrap("version")) == "pinned fixture ran\n"
    first_record = s.pack / "commits" / f"{FIRST}.json"
    clean_record = first_record.read_bytes()
    first_record.write_bytes(clean_record + b" ")
    before = snapshot(s.origin)
    refused(s.publish(FIRST, sha(published)), "toolchain.immutable-conflict")
    assert before == snapshot(s.origin)
    first_record.write_bytes(clean_record)
    passed(command(*s.publisher(FIRST, sha(published), pack=s.origin), env=s.env))
    assert json.loads(s.head.read_text())["sequence"] == 3
    assert s.check(first["hash"])["status"] == "available"
    blob.unlink()
    cached = s.bootstrap("version")
    assert passed(cached) == "pinned fixture ran\n" and "using cached pin" in cached.stderr
    assert "sha256:" + first["hash"] in passed(s.bootstrap("update"))
    assert json.loads(s.app_file.read_text())["toolchain"] == f"sha256:{first['hash']}"
    if COUNTS:
        check_seeded_extra_read(s.head)


class Publication(unittest.TestCase):
    def test_directory_stream(self):
        schema = update_schema()
        javascript = ("javascript", "bin/bun")
        browser = ("browser", "session/web/helper.mjs")
        for names in ((), (javascript,), (browser,), (javascript, browser)):
            for size in (128, 8192):
                with self.subTest(parts=[name for name, _ in names], payload=size):
                    with tempfile.TemporaryDirectory() as folder:
                        slice_check(Path(folder), size, names, schema)


if __name__ == "__main__":
    unittest.main(argv=[sys.argv[0]])
