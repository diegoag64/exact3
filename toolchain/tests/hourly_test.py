"""The signer and its backup on the hourly machine."""
from publish_test import *


def fixture_backup(root, signer):
    backup, script = root / "backup", signer / "backup-command"
    backup.mkdir()
    script.write_text(f"#!{sys.executable}\n" + """
import os
from pathlib import Path
from shutil import copyfileobj
import sys
from tempfile import NamedTemporaryFile

ledger, records = map(Path, sys.argv[1:])
backup = Path(os.environ["EXACT_TEST_BACKUP"])
def install(source):
    with source.open("rb") as file, NamedTemporaryFile(dir=backup, delete=False) as stage:
        copyfileobj(file, stage)
        stage.flush()
        os.fsync(stage.fileno())
    os.replace(stage.name, backup / source.name)

fd = os.open(backup, os.O_RDONLY)
for source in records.glob("*.json"):
    install(source)
os.fsync(fd)
install(ledger)
os.fsync(fd)
os.close(fd)
""")
    script.chmod(0o700)
    return {"EXACT_TOOLCHAIN_BACKUP_COMMAND": str(script), "EXACT_TEST_BACKUP": str(backup)}


class HourlySigner(unittest.TestCase):
    def test_signer_publishes_and_repairs_a_linux_stream(self):
        for target in dict.fromkeys(("x86_64-unknown-linux-gnu", TARGET)):
            with self.subTest(target=target), tempfile.TemporaryDirectory() as folder:
                s = Slice(Path(folder), update_schema())
                s.build(FIRST, 128, (("javascript", "bin/bun"),), target=target)
                s.qualify(FIRST, True)
                passed(s.publish(FIRST))
                head = s.head.read_bytes()
                assert s.signed(head)["target"] == target
                s.head.unlink()
                passed(s.repair())
                assert s.head.read_bytes() == head
                passed(s.withdraw(FIRST))
                assert [(r["sequence"], r["target"]) for r in s.rows()] == [(1, target), (2, target)]
                if target != TARGET:
                    s.client_refuses("toolchain.head-target")

    def test_records_and_archives_must_match_the_stream_target(self):
        target = "x86_64-unknown-linux-gnu"
        other = "aarch64-apple-darwin"
        with tempfile.TemporaryDirectory() as folder:
            s = Slice(Path(folder), update_schema())
            s.build(FIRST, 128, (), target=target)
            s.qualify(FIRST, True)
            passed(s.publish(FIRST))
            row = s.build(SECOND, 128, (), target=other)
            s.qualify(SECOND, True)
            before = snapshot(s.origin), snapshot(s.signer)
            refused(s.publish(SECOND), "toolchain.record-invalid")
            write(s.pack / "commits" / f"{SECOND}.json", dict(row, target=target))
            s.qualify(SECOND, True)
            refused_naming(s.publish(SECOND), "toolchain.manifest-mismatch", row["hash"] + ".tar.gz")
            assert before == (snapshot(s.origin), snapshot(s.signer))

    def test_ledger_required_before_first_signing(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = fresh(folder)
            s.ledger.unlink(missing_ok=True)
            before = snapshot(s.signer), snapshot(s.origin)
            result = s.publish(FIRST)
            assert result.returncode != 0, "signed without a present ledger"
            refused(result, "toolchain.ledger-unavailable")
            assert before == (snapshot(s.signer), snapshot(s.origin))
            s.ledger.mkdir()
            refused(s.publish(FIRST), "toolchain.ledger-invalid")
            s.ledger.rmdir()
            s.ledger.touch(mode=0o600)
            passed(s.publish(FIRST))

    def test_incomplete_backup_stops_the_next_signature(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = fresh(folder, (FIRST, SECOND, THIRD))
            script = Path(s.env["EXACT_TOOLCHAIN_BACKUP_COMMAND"])
            backup = Path(s.env["EXACT_TEST_BACKUP"])
            passed(s.publish(FIRST))
            old_head = s.head.read_bytes()
            assert (backup / s.ledger.name).exists(), "the configured backup did not run"
            assert (backup / s.ledger.name).read_bytes() == s.ledger.read_bytes()
            row, = s.rows()
            assert (backup / (row["record_sha256"] + ".json")).is_file()

            saved = script.read_text()
            script.write_text("#!/bin/sh\nexit 1\n")
            refused(s.publish(SECOND), "toolchain.backup-failed")
            assert [row["commit"] for row in s.rows()] == [FIRST, SECOND]
            assert s.head.read_bytes() == old_head
            script.write_text(saved)

            before = tuple(snapshot(p) for p in (s.signer, s.origin, backup))
            repair = s.repair()
            assert repair.returncode != 0, "repair served a row whose backup failed"
            refused(repair, "toolchain.backup-pending")
            assert before == tuple(snapshot(p) for p in (s.signer, s.origin, backup))
            result = s.publish(THIRD)
            assert result.returncode != 0, "signed after the previous backup failed"
            assert "toolchain.backup-pending:" in result.stderr, (
                f"expected toolchain.backup-pending, got {result.stderr.strip()}")
            refused(result, "toolchain.backup-pending")
            assert before == tuple(snapshot(p) for p in (s.signer, s.origin, backup))

            passed(command(BINS / "exact-toolchain-publish", "--backup", s.key, env=s.env))
            assert (backup / s.ledger.name).read_bytes() == s.ledger.read_bytes()
            passed(s.repair())
            passed(s.publish(THIRD))
            assert (backup / s.ledger.name).read_bytes() == s.ledger.read_bytes()

    def test_backup_refuses_a_short_restored_ledger(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = fresh(folder)
            passed(s.publish(FIRST))
            old = s.ledger.read_bytes()
            passed(s.publish(SECOND))
            full = s.ledger.read_bytes()
            s.ledger.write_bytes(old)
            before = snapshot(s.signer), snapshot(s.origin)
            result = command(BINS / "exact-toolchain-publish", "--backup", s.key, env=s.env)
            assert result.returncode != 0, "backup accepted a ledger shorter than its receipt"
            refused(result, "toolchain.ledger-behind")
            refused(s.publish(FIRST), "toolchain.ledger-behind")
            refused(s.repair(), "toolchain.ledger-behind")
            assert before == (snapshot(s.signer), snapshot(s.origin))
            s.ledger.write_bytes(b" " + full)
            result = command(BINS / "exact-toolchain-publish", "--backup", s.key, env=s.env)
            assert result.returncode != 0, "backup accepted a different ledger prefix"
            refused(result, "toolchain.ledger-behind")


class HourlyQualification(unittest.TestCase):
    def test_hourly_tree_must_match_the_pack(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = fresh(folder, (FIRST,))
            record = s.pack / "commits" / f"{FIRST}.json"
            pack = json.loads(record.read_bytes())
            write(record, dict(pack, tree="a" * 40))
            s.qualify(FIRST, True, tree="b" * 40)
            before = snapshot(s.origin), snapshot(s.signer)
            result = s.publish(FIRST)
            assert result.returncode != 0, "the signer qualified a different tree"
            refused(result, "toolchain.qualification-revision")
            assert before == (snapshot(s.origin), snapshot(s.signer))
            s.qualify(FIRST, True, tree="a" * 40)
            passed(s.publish(FIRST))

    def test_only_a_complete_hourly_run_can_qualify_the_pack(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = fresh(folder)
            path = s.qual / f"{FIRST}.json"
            gate = {
                "schema": 1, "revision": FIRST, "scope": "default-features/current-host",
                "host_os": "linux", "host_arch": "x86_64", "gate": {"passed": True},
            }
            good = fixture_qualification(s, FIRST, True)
            bad_command = dict(good["commands"][0], status="failed", exit_code=1)
            before = snapshot(s.signer), snapshot(s.origin)
            for changed, code in (
                (gate, "qualification-gate-only"),
                ({key: value for key, value in good.items() if key != "record_sha256"},
                 "qualification-record"),
                (dict(good, status="interrupted"), "unqualified"),
                (dict(good, not_started=["fixture command"]), "unqualified"),
                (dict(good, failed_count=1), "unqualified"),
                (dict(good, skipped_count=1), "unqualified"),
                (dict(good, awaited_count=1), "unqualified"),
                (dict(good, refused_count=1), "unqualified"),
                (dict(good, commands=[]), "unqualified"),
                (dict(good, commands=[bad_command]), "unqualified"),
                (dict(good, commands=[dict(bad_command, status="skipped")]), "unqualified"),
                (dict(good, commands=[dict(bad_command, status="awaited")]), "unqualified"),
                (dict(good, record_sha256="0" * 64), "qualification-record"),
            ):
                with self.subTest(code=code, receipt=changed):
                    write(path, changed)
                    result = s.publish(FIRST)
                    assert result.returncode != 0, f"admitted {code}: {result.stdout}"
                    assert f"toolchain.{code}:" in result.stderr, result.stderr
                    assert FIRST in result.stderr, result.stderr
                    refused(result, f"toolchain.{code}")
                    assert before == (snapshot(s.signer), snapshot(s.origin))
            write(path, good)
            passed(s.publish(FIRST))


def fixture_qualification(s, commit, green):
    host = os.uname()
    packed = (s.pack / "commits" / f"{commit}.json").read_bytes()
    return {
        "schema": 1, "revision": commit, "tree": json.loads(packed)["tree"],
        "host_os": "macos" if host.sysname == "Darwin" else host.sysname.lower(),
        "host_arch": "aarch64" if host.machine == "arm64" else host.machine,
        "record_sha256": sha(packed),
        "status": "complete", "passed": green, "not_started": [],
        "passed_count": int(green), "failed_count": int(not green),
        "skipped_count": 0, "awaited_count": 0, "refused_count": 0,
        "commands": [{"command": "fixture command", "units": ["fixture"],
                      "exit_code": 0 if green else 1, "status": "passed" if green else "failed",
                      "execution": "shell"}],
    }


class HourlyPublication(unittest.TestCase):
    def test_hourly_publication_runbook(self):
        from https_test import hosted

        readme = Path(__file__).resolve().parents[1] / "README.md"
        _, heading, section = readme.read_text().partition("\n## Hourly publication\n")
        assert heading, "the hourly publication runbook is missing"
        _, fence, section = section.partition("\n```sh\n")
        assert fence, "the hourly publication commands are missing"
        pack_command, qualify_command, publish, backup = section.split("\n```", 1)[0].splitlines()
        assert "python3 toolchain/pack.py --hourly" in pack_command
        assert qualify_command == 'scripts/hourly --cache "$HOURLY_CACHE"'

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            s = Slice(root, update_schema())
            prepared = os.environ.get("EXACT_TOOLCHAIN_TEST_PACK")
            if prepared:
                s.pack = Path(prepared).resolve()
                packed = json.loads((s.pack / "pack.json").read_bytes())
                bootstrap = s.pack / "exact-bootstrap"
            else:
                packed = s.build(FIRST, 8192, (("browser", "session/web/helper.mjs"),))
                bootstrap = BINS / "exact-bootstrap"
            commit = packed["commit"]
            write(s.app_file, {"toolchain": f"sha256:{'0' * 64}"})
            hourly_cache = root / "hourly-cache"
            s.qual = hourly_cache / "hourly"
            s.qual.mkdir(parents=True)
            record = fixture_qualification(s, commit, True)
            receipt = s.qual / f"{commit}.json"
            env = dict(s.env, PACK_DIR=str(s.pack), HOURLY_CACHE=str(hourly_cache),
                       STATIC_DIR=str(s.origin), COMMIT=commit, EXPECTED_HEAD="absent",
                       SIGNING_KEY=str(s.key), PUBLISHER=str(BINS / "exact-toolchain-publish"))

            def step(line):
                return command("/bin/sh", "-eu", "-c", line, env=env)

            keep = snapshot(s.signer), snapshot(s.origin)
            write(receipt, {field: value for field, value in record.items() if field != "record_sha256"})
            refused(step(publish), "toolchain.qualification-record")
            assert keep == (snapshot(s.signer), snapshot(s.origin))
            write(receipt, record)
            assert f"Published {commit} at sequence 1" in passed(step(publish))
            current = s.signed(s.head.read_bytes())
            assert current and current["commit"] == commit and current["record_sha256"] == record["record_sha256"]
            backed = Path(s.env["EXACT_TEST_BACKUP"])
            assert (backed / s.ledger.name).read_bytes() == s.ledger.read_bytes()
            record_name = f"{record['record_sha256']}.json"
            assert (backed / record_name).read_bytes() == (s.origin / "commits" / f"{commit}.json").read_bytes()
            assert "Backed up the signer ledger at sequence 1" in passed(step(backup))
            assert s.rows() == [current]

            with hosted(s) as server:
                passed(command(bootstrap, s.app, server.url, s.cache, "--", "update", env=s.env))
                assert s.pin() == f"sha256:{packed['hash']}"
                expected = {f"/stream/{row['hash']}.tar.gz" for row in (packed, *packed["parts"].values())}
                assert server.requests[:2] == ["/stream/head.json", f"/stream/commits/{commit}.json"]
                assert len(server.requests[2:]) == len(expected) and set(server.requests[2:]) == expected
                server.requests.clear()
                child = ["ops", "update", "--json"] if prepared else ["run"]
                output = passed(command(bootstrap, s.app, server.url, s.cache, "--", *child, env=s.env))
                assert ("update" if prepared else "pinned fixture ran") in output
                assert server.requests == []
