"""Launch from a warm cache, recovery from a short ledger, and what a run confirms and says.

Run through `publish_test.py`, whose fixture this file uses:

    python3 toolchain/tests/publish_test.py BINS Launch Recovery
"""
from publish_test import *

HOLDS = unittest.skipUnless(COUNTS, "the hold is a development hook")
BEHIND = ("restore a signer ledger that contains the origin head's sequence, "
          "or retire this key and start a new stream")


def held_at(point, argv, env, act, cwd=None):
    """Runs argv to the named development hold, acts while it waits there, then lets it go on."""
    with tempfile.TemporaryDirectory() as folder:
        fifo = Path(folder) / "hold"
        os.mkfifo(fifo)
        pending = subprocess.Popen([str(arg) for arg in argv], cwd=cwd, env=dict(env, EXACT_TOOLCHAIN_HOLD=str(fifo)),
                                   stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        seen = []
        while not seen or seen[-1] != f"toolchain-hold {point}\n":
            seen.append(pending.stderr.readline())
            if not seen[-1]:
                pending.kill()
                raise AssertionError(f"the command ended before its {point} hold: {''.join(seen)}")
        act()
        fifo.read_bytes()
        out, err = pending.communicate(timeout=10)
    return subprocess.CompletedProcess(argv, pending.returncode, out, "".join(seen) + err)


class Launch(unittest.TestCase):
    """A pin that is complete in the cache launches from the app and the cache alone."""

    def warm(self, folder):
        s, _ = fresh(folder)
        passed(s.publish(FIRST))
        assert "fetched_bytes=0" not in s.bootstrap("version").stderr
        return s, s.app.parent

    def test_warm_launch_needs_no_origin(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            (root / "dangling").symlink_to(root / "nowhere")
            closed = root / "closed"
            (closed / "origin").mkdir(parents=True)
            (s.app / "fixture-origin").mkdir()
            inner = root / "outer-origin" / "app"
            inner.mkdir(parents=True)
            shutil.copy(s.app_file, inner / "app.json")
            default = s.app / ".exact" / "toolchain"
            passed(command(BINS / "exact-bootstrap", s.app, s.origin, default, "--", "version", env=s.env))
            layouts = [
                ("origin absent", s.app, root / "absent", s.cache),
                ("origin a dangling link", s.app, root / "dangling", s.cache),
                ("origin under the app", s.app, s.app / "fixture-origin", s.cache),
                ("app under an origin", inner, root / "outer-origin", s.cache),
                ("default cache under the app", s.app, root / "absent", default),
                ("origin behind a directory without search permission", s.app, closed / "origin", s.cache),
                ("read-only app", s.app, root / "absent", s.cache),
            ]
            try:
                for name, app, origin, cache in layouts:
                    if name.startswith("origin behind"):
                        closed.chmod(0)
                    if name == "read-only app":
                        s.app_file.chmod(0o444)
                        s.app.chmod(0o555)
                    with self.subTest(layout=name):
                        if "permission" in name and os.geteuid() == 0:
                            self.skipTest("a superuser searches every directory")
                        warm_launch(s, app, origin, cache)
            finally:
                closed.chmod(0o755)
                s.app.chmod(0o755)

    @unittest.skipUnless(sys.platform == "linux" and shutil.which("strace"), "requires Linux strace")
    def test_warm_launch_makes_no_call_naming_the_origin(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            trace = root / "calls"
            argv = [BINS / "exact-bootstrap", s.app, s.origin, s.cache, "--", "version"]
            assert passed(command("strace", "-f", "-qq", "-o", trace, *argv, env=s.env)) == "pinned fixture ran\n"
            calls = [line for line in trace.read_text().splitlines() if "execve(" not in line]
            named = [line for line in calls if str(s.origin) in line]
            assert len(calls) > 20 and any(str(s.cache) in line for line in calls), calls[:5]
            assert not named, f"a warm launch made {len(named)} system call(s) naming its origin: {named[:3]}"
            print(f"warm launch: 0 of {len(calls)} system calls name the origin")

    def test_parts_come_from_the_cache_that_was_checked(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            s = Slice(root, update_schema())
            # The pinned command retargets the cache link it is given, then runs a part by name.
            s.script = '#!/bin/sh\nln -sfn "$2" "$1"\nprintf \'%s\\n\' "$EXACT_TOOLCHAIN_CACHE"\nexec bun\n'
            row = s.build(FIRST, 128, (("javascript", "bin/bun"),))
            s.qualify(FIRST, True)
            write(s.app_file, {"toolchain": f"sha256:{row['hash']}"})
            passed(s.publish(FIRST))
            link = root / "link"
            for place in ("checked", "other"):
                part = root / place / row["parts"]["javascript"]["hash"] / "bin" / "bun"
                part.parent.mkdir(parents=True)
                part.write_text(f"#!/bin/sh\necho {place}\n")
                part.chmod(0o755)
            link.symlink_to(root / "checked", target_is_directory=True)
            result = command(BINS / "exact-bootstrap", s.app, s.origin, link, "--", link, root / "other", env=s.env)
            assert "fetched_bytes=0" not in result.stderr and link.resolve() == root / "other", result
            cache, part = passed(result).splitlines()
            assert (cache, part) == (str(root / "checked"), "checked"), (
                f"the core was installed under {root / 'checked'}; the child was given the cache "
                f"{cache} and ran the part from {part}")


class Recovery(unittest.TestCase):
    """What the signer refuses to move backwards, confirms before it writes, and says."""

    def refused_behind(self, s):
        before = snapshot(s.origin), snapshot(s.signer)
        served = json.loads(s.head.read_bytes())["sequence"]
        for name, run in (("publication", lambda: s.publish(THIRD)), ("withdrawal", lambda: s.withdraw(FIRST)),
                          ("repair", s.repair), ("repair from the pack", lambda: s.repair(s.pack))):
            result = run()
            now = s.signed(s.head.read_bytes())
            assert result.returncode != 0, (
                f"{name} left the origin at sequence {now and now['sequence']} of {len(s.rows())} "
                f"ledger rows while this key's head at sequence {served} was served there")
            refused(result, "toolchain.ledger-behind")
            assert BEHIND in result.stderr, result.stderr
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
            self.refused_behind(s)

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
            for shape, told in (("link", True), ("special file", True), ("other bytes", False)):
                with self.subTest(head=shape):
                    s.plant(shape)
                    lines = passed(s.repair()).splitlines()
                    said = "Replaced head.json: the origin held something else" in lines
                    assert said == told and sum(line.startswith("Replaced ") for line in lines) == told, lines
