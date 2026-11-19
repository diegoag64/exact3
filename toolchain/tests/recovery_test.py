"""Recovery from a short or forked ledger, and what a run confirms and says.

Run through `publish_test.py`, whose fixture this file uses:

    python3 toolchain/tests/publish_test.py BINS Recovery
"""
import threading

from publish_test import *
from launch_test import HOLDS, held_at

BEHIND = ("restore a signer ledger that contains the origin head's sequence, "
          "or retire this key and start a new stream")
FORK = "the origin serves a head this key signed that disagrees with the ledger's row at its sequence"


class Recovery(unittest.TestCase):
    """What the signer refuses to move backwards, confirms before it writes, and says."""

    def refused_behind(self, s, reason=BEHIND):
        before = snapshot(s.origin), snapshot(s.signer)
        served = json.loads(s.head.read_bytes())["sequence"]
        for name, run in (("publication", lambda: s.publish(THIRD)), ("withdrawal", lambda: s.withdraw(FIRST)),
                          ("repair", s.repair), ("repair from the pack", lambda: s.repair(s.pack))):
            result = run()
            now = s.signed(s.head.read_bytes())
            assert result.returncode != 0, (
                f"{name} left the origin at sequence {now and now['sequence']} of {len(s.ledger.read_bytes().splitlines())} "
                f"ledger rows while this key's head at sequence {served} was served there")
            refused(result, "toolchain.ledger-behind")
            assert reason in result.stderr, result.stderr
            assert before == (snapshot(s.origin), snapshot(s.signer)), f"a refused {name} wrote"

    def test_stale_ledger_backup_is_not_repaired_backwards(self):
        for ahead in (1, 2):
            with self.subTest(ahead=ahead), tempfile.TemporaryDirectory() as folder:
                s, _ = fresh(folder, (FIRST, SECOND, THIRD))
                passed(s.publish(FIRST))
                backup = s.ledger.read_bytes()
                for commit in (SECOND, FIRST)[:ahead]:
                    passed(s.publish(commit))
                s.ledger.write_bytes(backup)
                self.refused_behind(s)
        with self.subTest(ahead="equal sequence, another message"), tempfile.TemporaryDirectory() as folder:
            s, _ = fresh(folder, (FIRST, SECOND, THIRD))
            passed(s.publish(FIRST))
            passed(s.publish(SECOND))
            head = json.loads(s.head.read_bytes())
            s.sign_head(dict(head, signed_at=head["signed_at"] + 1))
            self.refused_behind(s, FORK)

    def test_older_fork_is_seen(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = fresh(folder, (FIRST, SECOND, THIRD))
            passed(s.publish(FIRST))
            first = json.loads(s.head.read_bytes())
            passed(s.publish(SECOND))
            # A head this key signed at a sequence the ledger holds, with another message than its row.
            s.sign_head(dict(first, signed_at=first["signed_at"] + 1))
            assert s.signed(s.head.read_bytes())["sequence"] == 1 and len(s.rows()) == 2
            self.refused_behind(s, FORK)
            # The ledger's own older row served there is no fork: repair restores the last one.
            write(s.head, s.rows()[0])
            refused(s.publish(THIRD), "toolchain.head-ledger-mismatch")
            passed(s.repair())
            assert json.loads(s.head.read_bytes()) == s.rows()[-1]

    def test_lost_ledger_is_behind_the_head_this_key_signed(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = fresh(folder, (FIRST, SECOND, THIRD))
            passed(s.publish(FIRST))
            passed(s.publish(SECOND))
            s.ledger.write_bytes(b"")
            self.refused_behind(s)

    @unittest.skipIf(os.geteuid() == 0, "a superuser reads every file")
    def test_unreadable_head_is_not_nothing_signed(self):
        for ledger in ("empty", "whole"):
            with self.subTest(ledger=ledger), tempfile.TemporaryDirectory() as folder:
                s, _ = fresh(folder, (FIRST, SECOND, THIRD))
                passed(s.publish(FIRST))
                if ledger == "empty":
                    s.ledger.write_bytes(b"")
                s.head.chmod(0)
                kept = lambda: (s.ledger.read_bytes(), sorted(path.name for path in s.origin.iterdir()),
                                s.head.stat().st_ino, s.head.stat().st_mode)
                before = kept()
                for name, run in (("publication", lambda: s.publish(SECOND, "absent")),
                                  ("withdrawal", lambda: s.publish(FIRST, "absent", pack="--withdraw")),
                                  ("repair", s.repair), ("repair from the pack", lambda: s.repair(s.pack))):
                    result = run()
                    said = result.stdout + result.stderr
                    advice = [word for word in ("remove head.json", "--repair-head", "restore", "republish") if word in said]
                    assert result.returncode != 0 and not advice, (
                        f"{name} could not read the origin's head and advised {advice}: {said.strip()}")
                    refused(result, "toolchain.io")
                    assert before == kept(), f"a refused {name} wrote"
                s.head.chmod(0o644)

    def test_head_not_cleanly_read_is_not_no_head(self):
        """A head over the bound, a directory at its name, and a head whose size changes while it is read."""
        runs = (("publication", lambda s: s.publish(THIRD, "absent")),
                ("withdrawal", lambda s: s.publish(FIRST, "absent", pack="--withdraw")),
                ("repair", lambda s: s.repair()), ("repair from the pack", lambda s: s.repair(s.pack)))
        for shape, ledger in ((shape, ledger) for shape in ("oversized", "directory", "changing") for ledger in ("empty", "short")):
            with self.subTest(head=shape, ledger=ledger), tempfile.TemporaryDirectory() as folder:
                s, _ = fresh(folder, (FIRST, SECOND, THIRD))
                passed(s.publish(FIRST))
                backup = s.ledger.read_bytes()
                passed(s.publish(SECOND))
                s.ledger.write_bytes(b"" if ledger == "empty" else backup)
                head, stop = s.head.read_bytes(), threading.Event()

                def change():
                    descriptor = os.open(s.head, os.O_WRONLY)
                    while not stop.is_set():
                        os.pwrite(descriptor, b" ", len(head))
                        os.ftruncate(descriptor, len(head))
                    os.close(descriptor)

                if shape == "oversized":
                    s.head.write_bytes(head + b" " * 600)
                elif shape == "directory":
                    s.head.unlink()
                    s.head.mkdir()
                writer = threading.Thread(target=change)
                kept = lambda: (s.ledger.read_bytes(), snapshot(s.signer), sorted(path.name for path in s.origin.iterdir()),
                                s.head.stat().st_ino)
                before = kept()
                if shape == "changing":
                    writer.start()
                try:
                    for name, run in runs:
                        unread = 0
                        for attempt in range(1 if shape != "changing" else 400):
                            result = run(s)
                            said = result.stdout + result.stderr
                            assert result.returncode != 0, f"{name} went on over a head that was {shape}: {said.strip()}"
                            if shape == "changing" and "toolchain.ledger-behind" in said:
                                continue  # this read was whole and stable, and the head is this key's
                            advice = [word for word in ("remove", "--repair-head", "restore", "republish", "retry") if word in said]
                            assert UNREAD in said and not advice, (
                                f"{name} did not read the head ({shape}) whole and stable and said: {said.strip()}")
                            refused(result, "toolchain.io")
                            unread += 1
                            break
                        assert unread, f"no read of {name} met a changing head in 400 runs: the instrument made none"
                        assert before == kept(), f"a refused {name} wrote"
                finally:
                    stop.set()
                    writer.is_alive() and writer.join()

    def test_head_under_another_key_is_repaired(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = fresh(folder, (FIRST, SECOND, THIRD))
            passed(s.publish(FIRST))
            head = s.head.read_bytes()
            mine, s.key = s.key, s.app.parent / "other.der"
            passed(command("bun", "-e", FIXTURE_CRYPTO, "generate", s.key))
            s.sign_head(dict(json.loads(head), sequence=9))
            s.key = mine
            result = s.publish(SECOND)
            refused(result, "toolchain.head-ledger-mismatch")
            assert "--repair-head" in result.stderr and BEHIND not in result.stderr, result.stderr
            passed(s.repair())
            assert s.head.read_bytes() == head
            passed(s.publish(SECOND))

    @HOLDS
    def test_repair_confirms_the_origin_before_the_head(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = fresh(folder)
            root = s.app.parent
            passed(s.publish(FIRST))
            old = s.head.read_bytes()
            passed(s.publish(SECOND))
            s.head.write_bytes(old)
            (root / "held").mkdir()
            s.origin.rename(root / "held" / "origin")
            (root / "other" / "origin").mkdir(parents=True)
            argv = [BINS / "exact-toolchain-publish", "--repair-head", root / "held" / "origin", s.key]
            result = held_at("head", argv, s.env, lambda: swap(root / "held", root / "other"))
            written = (root / "held.checked" / "origin" / "head.json").read_bytes()
            assert written == old, "repair wrote a head under a directory its path no longer names"
            refused(result, "toolchain.directory-changed")
            assert not (root / "held" / "origin" / "head.json").exists()

    @HOLDS
    def test_cache_this_update_made_is_confirmed(self):
        for left in ("nothing", "another directory"):
            with self.subTest(left=left), tempfile.TemporaryDirectory() as folder:
                s, packs = fresh(folder)
                root = s.app.parent
                passed(s.publish(FIRST))
                passed(s.publish(SECOND))
                pinned = s.app_file.read_bytes()
                decoy = root / "other" / packs[SECOND]["hash"] / "kept"
                decoy.parent.mkdir(parents=True)
                decoy.write_text("another writer's\n")

                def act():
                    s.cache.rename(root / "moved")
                    if left != "nothing":
                        (root / "other").rename(s.cache)

                assert not s.cache.exists()
                result = held_at("pin", [BINS / "exact", "update", "--json"], s.env, act, cwd=s.app)
                assert result.returncode != 0 and s.app_file.read_bytes() == pinned, (
                    f"the pin moved to {s.pin()} though the cache this update made was moved away "
                    f"before the pin was written, leaving {left} at its path")
                refused(result, "toolchain.directory-changed")
                kept = s.cache / packs[SECOND]["hash"] / "kept"
                assert left == "nothing" or kept.is_file(), (
                    "a refused update removed an entry from a directory it never filled")

    @HOLDS
    def test_hold_writes_only_to_an_existing_pipe(self):
        with tempfile.TemporaryDirectory() as folder:
            s, packs = fresh(folder)
            root = s.app.parent
            passed(s.publish(FIRST))
            kept, missing = root / "kept", root / "missing"
            kept.write_text("kept\n")
            (root / "link").symlink_to(kept)
            for name, path in (("a regular file", kept), ("a link to one", root / "link"), ("no file", missing)):
                with self.subTest(named=name):
                    write(s.app_file, {"toolchain": f"sha256:{packs[FIRST]['hash']}"})
                    result = s.update()
                    held = command(*result.args, cwd=s.app, env=dict(s.env, EXACT_TOOLCHAIN_HOLD=str(path)))
                    assert update_result(held, s.schema)["status"] == "current" and "toolchain-hold" not in held.stderr
                    write(s.app_file, {"toolchain": f"sha256:{packs[FIRST]['hash']}"})
                    held = command(*result.args, cwd=s.app, env=dict(s.env, EXACT_TOOLCHAIN_HOLD=str(path)))
                    assert "toolchain-hold pin" in held.stderr, held
                    assert kept.read_text() == "kept\n" and not missing.exists(), (
                        f"the development hold, given {name}, left {kept.read_text()!r} in the regular file "
                        f"and {'made' if missing.exists() else 'did not make'} the missing one")
                    assert update_result(held, s.schema)["status"] == "updated"

    def test_replaced_names_what_was_seen(self):
        with tempfile.TemporaryDirectory() as folder:
            s, packs = fresh(folder)
            passed(s.publish(FIRST))
            name = f"{packs[FIRST]['hash']}.tar.gz"
            blob, clean = s.origin / name, (s.origin / name).read_bytes()
            outside = s.app.parent / "elsewhere"
            outside.write_bytes(clean)
            shapes = (("link", "something else", lambda: blob.symlink_to(outside)),
                      ("special file", "something else", lambda: os.mkfifo(blob)),
                      ("longer file", "other bytes", lambda: blob.write_bytes(clean + b" ")),
                      ("other bytes", "other bytes", lambda: blob.write_bytes(bytes([clean[0] ^ 1]) + clean[1:])))
            for shape, seen, plant in shapes:
                with self.subTest(immutable=shape):
                    blob.unlink()
                    plant()
                    told = [line for line in passed(s.repair(s.pack)).splitlines() if line.startswith("Replaced ")]
                    assert told == [f"Replaced {name}: the origin held {seen}"], told
                    assert blob.read_bytes() == clean and not blob.is_symlink() and outside.read_bytes() == clean
            for shape in ("link", "special file", "other bytes"):
                with self.subTest(head=shape):
                    s.plant(shape)
                    if shape == "other bytes":
                        assert not [line for line in passed(s.repair()).splitlines() if line.startswith("Replaced ")]
                    else:
                        s.repair_past(shape)
