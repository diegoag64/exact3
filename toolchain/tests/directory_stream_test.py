"""Publication and update across directory origins and part selections."""
import json
import subprocess

from publish_test import (
    BINS, COUNTS, FIRST, SECOND, Slice, abort_waiting, absent_origin, check_seeded_extra_read,
    command, launch, passed, refused, sha, signed_message, snapshot, update_result, write,
)


def slice_check(root, size, names, schema):
    s = Slice(root, schema)
    first = s.build(FIRST, size, names)
    second = s.build(SECOND, size, names)
    app = {"name": "kept", "app": {"id": "com.exact.fixture", "name": "kept"}}
    write(s.app_file, dict(app, toolchain=f"sha256:{first['hash']}"))
    s.client_refuses("toolchain.offline")
    s.qualify(FIRST, True)
    s.qualify(SECOND, False)
    draft = s.pack / f"{first['hash']}.tar.gz"
    packed_bytes = draft.read_bytes()
    draft.write_bytes(packed_bytes + b" ")
    invalid_size = s.publish(FIRST, "absent")
    refused(invalid_size, "toolchain.archive-size")
    s.reads(invalid_size, {
        "qualification": [(s.qual / f"{FIRST}.json").stat().st_size],
        "record": [(s.pack / "commits" / f"{FIRST}.json").stat().st_size],
    })
    assert not s.head.exists()
    draft.write_bytes(packed_bytes)
    initial = s.publish(FIRST, "absent")
    passed(initial)
    s.reads(initial, {
        "qualification": [(s.qual / f"{FIRST}.json").stat().st_size],
        "record": [(s.pack / "commits" / f"{FIRST}.json").stat().st_size],
        "archive": [row["archive_bytes"] for row in (first, *first["parts"].values())],
    })
    old_head = s.head.read_bytes()
    ledger = s.ledger
    assert s.rows() == [json.loads(old_head)]
    before = snapshot(s.origin)
    refused(s.publish(SECOND, sha(old_head)), "toolchain.unqualified")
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
    valid_config = s.app_file.read_bytes()
    for receipt in ("null", "{}", '{"sequence":1,"head_sha256":"' + "0" * 64 + '","signed_at":1,"sequence":1}'):
        s.app_file.write_bytes(valid_config.rstrip()[:-1] + b',"toolchainRelease":' + receipt.encode() + b"}")
        refused(s.directory_update("--check"), "toolchain.receipt-invalid")
    s.app_file.write_bytes(valid_config)
    record.write_bytes(record_bytes)
    blob.write_bytes(clean_blob)
    assert not s.cache.exists()
    for overlap in (s.origin, s.origin / "cache", s.origin.parent):
        refused(command(
            BINS / "exact-bootstrap", s.app, s.origin, overlap, "--airgapped-origin",
            "--", "update", "--check", env=s.env
        ), "toolchain.directory-overlap")

    original = snapshot(s.app)
    argv = [BINS / "exact", "update"] if COUNTS else s.bootstrap_args("update")
    abort_waiting(argv, s.app, s.env)
    assert snapshot(s.app) == original and not s.cache.exists()
    print("aborted update left the pin and cache unchanged")

    head = json.loads(published)
    s.head.write_bytes(published.ljust(512, b" ") + b"x")
    s.client_refuses("toolchain.head-invalid")
    s.head.write_bytes(published[:-1] + b',"sequence":2}')
    s.client_refuses("toolchain.head-invalid")
    write(s.head, dict(head, core_sha256=head["core_sha256"].upper()))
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

    applied = s.directory_update()
    if COUNTS:
        assert update_result(applied, s.schema)["status"] == "updated"
    else:
        assert passed(applied).splitlines()[0] == f"Updated toolchain to sha256:{second['hash']}"
    blob.unlink()
    cached_version = s.bootstrap("version")
    assert passed(cached_version) == "pinned fixture ran\n" and "using cached pin" in cached_version.stderr
    blob.write_bytes(clean_blob)
    absent_origin(s, root)
    exposed = launch(s, s.app, root, s.cache)
    assert not exposed.stdout, "a warm launch ran from a cache under its origin"
    refused(exposed, "toolchain.directory-overlap")
    assert "use separate directories" in exposed.stderr, exposed.stderr
    for part in second["parts"].values():
        assert (s.cache / part["hash"] / ".complete.json").is_file()
    s.reads(applied, {
        "head": [len(published)], "record": [len(record_bytes)],
        "archive": [row["archive_bytes"] for row in (second, *second["parts"].values())],
    })
    installed = json.loads(s.app_file.read_text())
    assert installed == dict(app, toolchain=f"sha256:{second['hash']}",
                             toolchainRelease={"sequence": 2, "signed_at": head["signed_at"],
                                               "head_sha256": sha(signed_message(head).encode())})
    write(s.head, dict(sorted(json.loads(published).items())))
    assert s.check(second["hash"])["status"] == "current"
    s.head.write_bytes(published)
    assert s.check(second["hash"])["status"] == "current"
    s.head.write_bytes(old_head)
    s.client_refuses("toolchain.head-stale")
    s.sign_head(dict(json.loads(old_head), sequence=2))
    s.client_refuses("toolchain.head-stale")
    s.sign_head(dict(head, signed_at=head["signed_at"] - 1))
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
    passed(command(*s.publisher(FIRST, sha(published), pack="--withdraw"), env=s.env))
    assert json.loads(s.head.read_text())["sequence"] == 3
    assert s.check(first["hash"])["status"] == "available"
    blob.unlink()
    cached = s.bootstrap("version")
    assert passed(cached) == "pinned fixture ran\n" and "using cached pin" in cached.stderr
    assert "sha256:" + first["hash"] in passed(s.bootstrap("update"))
    assert json.loads(s.app_file.read_text())["toolchain"] == f"sha256:{first['hash']}"
    confirmed_head = s.head.read_bytes()
    confirmed_ledger = ledger.read_bytes()
    s.head.unlink()
    refused(s.publish(FIRST, sha(confirmed_head)), "toolchain.head-ledger-mismatch")
    passed(s.repair())
    assert s.head.read_bytes() == confirmed_head and ledger.read_bytes() == confirmed_ledger
    if COUNTS:
        check_seeded_extra_read(s.head, applied)
