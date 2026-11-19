"""Launch from a warm cache: what is checked, what the app records, and what is on PATH.

Run through `publish_test.py`, whose fixture this file uses:

    python3 toolchain/tests/publish_test.py BINS Launch
"""
from publish_test import *

HOLDS = unittest.skipUnless(COUNTS, "the hold is a development hook")
RECORD = Path(".exact") / "toolchain-checked.json"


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


def unchecked(s, app, origin, cache, what):
    """A launch refused because no record matches and the origin does not resolve; it writes nothing."""
    before = snapshot(app)
    result = launch(s, app, origin, cache)
    assert result.returncode != 0 and not result.stdout, f"{what}: {result.stdout.strip()}"
    refused(result, "toolchain.origin-unchecked")
    assert UNCHECKED in result.stderr and before == snapshot(app), result.stderr


class Launch(unittest.TestCase):
    """A pin that is complete in the cache launches from the app, its record and the cache alone."""

    def warm(self, folder):
        s, _ = fresh(folder)
        passed(s.publish(FIRST))
        assert "fetched_bytes=0" not in s.bootstrap("version").stderr
        return s, s.app.parent

    def recorded(self, s, app, origin, cache):
        """The launch that runs the full check with the origin reachable, and the record it leaves."""
        first = launch(s, app, origin, cache)
        assert passed(first) == "pinned fixture ran\n"
        kept = app / RECORD
        assert kept.is_file(), "the app kept no record of the cache it had checked"
        assert json.loads(kept.read_bytes()) == [str(origin), str(Path(cache).resolve())], kept.read_bytes()
        return first

    def test_warm_launch_with_a_record_needs_no_origin(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            closed, inner, target = root / "closed", root / "outer-origin" / "app", root / "target"
            gone = [root / f"gone-{n}" for n in range(3)]
            for made in (*gone, closed / "origin", s.app / "fixture-origin", inner, target):
                made.mkdir(parents=True)
            (root / "dangling").symlink_to(target)
            shutil.copy(s.app_file, inner / "app.json")
            default = s.app / ".exact" / "toolchain"
            passed(launch(s, s.app, s.origin, default))

            def shut():
                s.app_file.chmod(0o444)
                s.app.chmod(0o555)
                gone[2].rmdir()

            layouts = [
                ("origin absent", s.app, gone[0], s.cache, gone[0].rmdir),
                ("origin a dangling link", s.app, root / "dangling", s.cache, target.rmdir),
                ("origin under the app", s.app, s.app / "fixture-origin", s.cache, None),
                ("app under an origin", inner, root / "outer-origin", s.cache, None),
                ("default cache under the app", s.app, gone[1], default, gone[1].rmdir),
                ("origin behind a directory without search permission", s.app, closed / "origin", s.cache,
                 lambda: closed.chmod(0)),
                ("a loopback origin", s.app, "http://127.0.0.1:9", s.cache, None),
                ("read-only app", s.app, gone[2], s.cache, shut),
            ]
            try:
                for name, app, origin, cache, lose in layouts:
                    with self.subTest(layout=name):
                        if "permission" in name and os.geteuid() == 0:
                            self.skipTest("a superuser searches every directory")
                        first = self.recorded(s, app, origin, cache)
                        if COUNTS and "://" not in str(origin):
                            assert "toolchain-resolve origin 1" in first.stderr, "no full check before the record"
                        if lose:
                            lose()
                        warm_launch(s, app, origin, cache)
                        warm_launch(s, app, origin, cache, "--verify")
                        if lose and name != "read-only app":
                            # Without its record the same launch has an origin it cannot resolve.
                            (app / RECORD).unlink()
                            unchecked(s, app, origin, cache, f"a launch with no record ran ({name})")
                            closed.chmod(0o755)
            finally:
                closed.chmod(0o755)
                s.app.chmod(0o755)

    def test_app_that_cannot_be_written_takes_the_full_check_each_time(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            (s.app / RECORD).unlink()
            s.app.chmod(0o555), (s.app / ".exact").chmod(0o555)
            try:
                for _ in range(2):
                    result = launch(s, s.app, s.origin, s.cache)
                    assert passed(result) == "pinned fixture ran\n" and not (s.app / RECORD).exists()
                    if COUNTS:
                        assert "toolchain-resolve origin 1" in result.stderr, "an unrecorded launch skipped its check"
            finally:
                s.app.chmod(0o755), (s.app / ".exact").chmod(0o755)

    def test_warm_launch_without_a_record_refuses_a_cache_the_origin_can_write(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            inner = root / "outer-origin" / "app"
            inner.mkdir(parents=True)
            shutil.copy(s.app_file, inner / "app.json")
            default = inner / ".exact" / "toolchain"
            passed(launch(s, inner, s.origin, default))
            (root / "link").symlink_to(root, target_is_directory=True)
            (root / "alias").symlink_to(s.cache, target_is_directory=True)
            (root / "mirror:").mkdir()
            (root / "mirror:" / "all").symlink_to(root, target_is_directory=True)
            held = s.cache / "held"
            held.mkdir()
            shutil.copy(s.app_file, held / "app.json")
            layouts = [
                ("cache at the origin", s.app, s.cache, s.cache),
                ("cache under the origin", s.app, root, s.cache),
                ("cache under an origin named through a link", s.app, root / "link", s.cache),
                ("cache named through a link into the origin", s.app, s.cache, root / "alias"),
                ("app under its origin, default cache under the app", inner, root / "outer-origin", default),
                ("app inside the cache", held, s.origin, s.cache),
                ("cache under an origin spelt with :// in a later component", s.app, f"{root}/mirror://all", s.cache),
            ]
            for name, app, origin, cache in layouts:
                with self.subTest(layout=name):
                    before = snapshot(s.cache), snapshot(s.app), snapshot(inner)
                    for _ in range(2):
                        result = launch(s, app, origin, cache)
                        assert result.returncode != 0 and not result.stdout, (
                            f"a warm launch ran from a cache it must refuse ({name}): {result.stdout.strip()}")
                        refused(result, "toolchain.directory-overlap")
                        assert "use separate directories" in result.stderr, result.stderr
                        assert before == (snapshot(s.cache), snapshot(s.app), snapshot(inner)), (
                            f"a refused launch wrote ({name})")

    def test_origin_made_unresolvable_is_not_an_origin_that_holds_nothing(self):
        if os.geteuid() == 0:
            self.skipTest("a superuser searches every directory")
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            srv, gate, apart = root / "srv", root / "gate", root / "apart"
            for made in (srv, gate, apart):
                made.mkdir()
            cache, current = srv / "cache", gate / "current"
            passed(launch(s, s.app, s.origin, cache))
            shapes = (("a loop", lambda: (current.unlink(), current.symlink_to(current))),
                      ("a dangling link", lambda: (current.unlink(), current.symlink_to(root / "nowhere"))),
                      ("unsearchable", lambda: gate.chmod(0)))
            for name, lose in shapes:
                with self.subTest(component=name):
                    try:
                        (s.app / RECORD).unlink()
                        current.symlink_to(srv)
                        refused(launch(s, s.app, current, cache), "toolchain.directory-overlap")
                        lose()
                        unchecked(s, s.app, current, cache,
                                  f"a warm launch ran after its origin, which holds the cache, was made {name}")
                        gate.chmod(0o755)
                        current.unlink()
                        current.symlink_to(apart)
                        self.recorded(s, s.app, current, cache)
                        lose()
                        warm_launch(s, s.app, current, cache)
                    finally:
                        gate.chmod(0o755)
                        current.unlink()

    def test_record_names_the_cache_by_its_resolved_path(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            first, other = root / "first-cache", root / "other-cache"
            passed(launch(s, s.app, s.origin, other))
            self.recorded(s, s.app, s.origin, s.cache)
            # A restart or a remount can give the same path another device or inode: here another
            # directory at the path, holding the entries.
            s.cache.rename(first)
            s.cache.mkdir()
            for entry in first.iterdir():
                entry.rename(s.cache / entry.name)
            assert first.stat().st_ino != s.cache.stat().st_ino
            s.origin.rename(root / "origin-away")
            result = launch(s, s.app, s.origin, s.cache)
            assert result.returncode == 0, (
                f"a launch from another directory at the recorded cache path was refused: {result.stderr.strip()}")
            warm_launch(s, s.app, s.origin, s.cache)
            unchecked(s, s.app, s.origin, other, "a launch ran from a cache path its record does not name")
            # The updater records the origin's absolute spelling, which is the one the launcher is given.
            (root / "origin-away").rename(s.origin)
            (s.app / RECORD).unlink()
            relative = os.path.relpath(s.origin, s.app)
            env = dict(s.env, EXACT_TOOLCHAIN_ORIGIN=relative, EXACT_TOOLCHAIN_CACHE=str(s.cache))
            passed(command(BINS / "exact", "update", cwd=s.app, env=env))
            spelt = json.loads((s.app / RECORD).read_bytes())[0]
            assert spelt == f"{s.app}/{relative}", f"an update recorded its origin as {spelt}"

    def test_record_is_read_and_written_as_the_pin_is(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            kept, copy, outside = s.app / RECORD, root / "copy", root / "outside"
            passed(launch(s, s.app, s.origin, s.cache))
            record = kept.read_bytes()
            copy.write_bytes(record)
            outside.write_bytes(b"kept")
            # A link to the record's own bytes is no record: it is not followed.
            kept.unlink()
            kept.symlink_to(copy)
            s.origin.rename(root / "origin-away")
            unchecked(s, s.app, s.origin, s.cache, "a launch matched a record it read through a link")
            (root / "origin-away").rename(s.origin)
            for name, plant in (("a link", lambda: kept.symlink_to(outside)), ("a pipe", lambda: os.mkfifo(kept)),
                                ("a directory", kept.mkdir)):
                with self.subTest(at_the_record=name):
                    shutil.rmtree(kept) if kept.is_dir() and not kept.is_symlink() else kept.unlink()
                    plant()
                    try:
                        result = launch(s, s.app, s.origin, s.cache)
                    except subprocess.TimeoutExpired:
                        raise AssertionError(f"a launch waited on {name} at its record's name") from None
                    assert passed(result) == "pinned fixture ran\n"
                    assert outside.read_bytes() == b"kept", f"the record was written through {name}"
                    if name != "a directory":
                        assert kept.is_file() and not kept.is_symlink() and kept.read_bytes() == record, (
                            f"{name} at the record's name was not replaced by the record")
                    assert [entry.name for entry in kept.parent.iterdir() if entry.name.startswith(RECORD.name + ".")] == [], (
                        "a launch left its temporary file beside the record")

    def test_spelling_through_the_origin_is_refused_with_its_writer_acting(self):
        with tempfile.TemporaryDirectory() as folder:
            s, packs = fresh(folder)
            root = s.app.parent
            passed(s.publish(FIRST))
            passed(s.bootstrap("version"))
            srv, theirs = root / "srv", root / "theirs"
            inner = srv / "app"
            for made in (srv / "sub", inner, theirs, root / "mirror:"):
                made.mkdir(parents=True)
            shutil.copy(s.app_file, inner / "app.json")
            (root / "named").symlink_to(srv, target_is_directory=True)
            (root / "into").symlink_to(srv / "sub" / "cache")
            (root / "mirror:" / "all").symlink_to(srv, target_is_directory=True)
            layouts = [
                ("cache under the origin", s.app, srv, srv / "cache", srv / "cache"),
                ("cache under an origin named through a link", s.app, root / "named", srv / "cache", srv / "cache"),
                ("cache named through a link into the origin", s.app, srv, root / "into", srv / "sub" / "cache"),
                ("app under its origin, default cache under the app", inner, srv, inner / ".exact" / "toolchain",
                 inner / ".exact" / "toolchain"),
                ("cache under an origin spelt with :// in a later component", s.app, f"{root}/mirror://all",
                 srv / "cache", srv / "cache"),
            ]
            for name, app, origin, cache, component in layouts:
                with self.subTest(layout=name):
                    # The origin's writer puts a link at a component of the cache's spelling. It leads
                    # out of the origin, to a directory holding a complete entry.
                    out = theirs / f"cache-{len(list(theirs.iterdir()))}"
                    passed(launch(s, s.app, s.origin, out))
                    component.parent.mkdir(parents=True, exist_ok=True)
                    component.symlink_to(out, target_is_directory=True)
                    before = snapshot(app), snapshot(out)
                    try:
                        for _ in range(2):
                            result = launch(s, app, origin, cache)
                            assert result.returncode != 0 and not result.stdout, (
                                f"a launch ran from a cache spelt through its origin ({name}): {result.stdout.strip()}")
                            refused(result, "toolchain.directory-overlap")
                            assert before == (snapshot(app), snapshot(out)), f"a refused launch wrote ({name})"
                    finally:
                        component.unlink()
            # A step to `..` out of the origin is not its writer's to decide: that spelling launches.
            assert s.cache.parent == s.origin.parent
            stepped = launch(s, s.app, s.origin, f"{s.origin}/../{s.cache.name}")
            assert stepped.returncode == 0, f"a cache spelt with a step out of its origin was refused: {stepped.stderr.strip()}"
            # The app's spelling: the writer's link leads out to an app whose pin only the origin holds.
            passed(s.publish(SECOND))
            shutil.copytree(s.origin, srv, dirs_exist_ok=True)
            shutil.rmtree(inner)
            (theirs / "app").mkdir()
            write(theirs / "app" / "app.json", {"toolchain": f"sha256:{packs[SECOND]['hash']}"})
            inner.symlink_to(theirs / "app", target_is_directory=True)
            before = snapshot(s.cache), snapshot(theirs / "app")
            result = launch(s, inner, srv, s.cache)
            assert result.returncode != 0 and not result.stdout, (
                f"a launch fetched for an app spelt through its origin: {result.stderr.strip()}")
            refused(result, "toolchain.directory-overlap")
            assert before == (snapshot(s.cache), snapshot(theirs / "app")), "a refused launch wrote"

    def test_walk_that_cannot_finish_is_refused(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            theirs = root / "theirs"
            passed(launch(s, s.app, s.origin, theirs / "cache"))
            (s.app / RECORD).unlink()
            # The origin's writer holds a link leading out of the origin, and the operator's own
            # link leads to it: the cache's spelling passes through the origin at that link.
            (s.origin / "out").symlink_to(theirs, target_is_directory=True)
            (root / "through").symlink_to(s.origin / "out")
            (root / "d").mkdir()
            steps = (880 - len(str(root))) // 5
            # An absolute link is about `steps` lookups and starts the path again; a relative one
            # lengthens the path the walk reads identities at, past what a name may be.
            (root / "far").symlink_to(str(root) + "/d/.." * steps)
            (root / "near").symlink_to("d/.." + "/d/.." * (steps - 1))
            cases = (("past its lookup bound", ["far"] * (4096 // steps + 1), "4096 lookups"),
                     ("after an identity it could not read", ["near"] * 5, "name too long"))
            for name, hops, reason in cases:
                spelt = root.joinpath(*hops, "through", "cache")
                assert spelt.resolve() == theirs / "cache", spelt.resolve()
                before = snapshot(s.app), snapshot(theirs)
                result = launch(s, s.app, s.origin, spelt)
                assert result.returncode != 0 and not result.stdout, (
                    f"a launch ran from a cache spelt through its origin, the walk {name}: {result.stdout.strip()}")
                refused(result, "toolchain.io")
                assert reason in result.stderr and before == (snapshot(s.app), snapshot(theirs)), result.stderr

    def test_record_cleanup_removes_only_its_own_file(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            (s.app / RECORD).unlink()
            argv = [str(arg) for arg in (BINS / "exact-bootstrap", s.app, s.origin, s.cache, "--", "version")]
            temporary = lambda: list((s.app / ".exact").glob(f"{RECORD.name}.*"))
            # Another's file at the temporary name, which is the launching process's: creating the
            # record's file fails, and nothing is removed.
            place = lambda: (s.app / f"{RECORD}.{os.getpid()}").write_bytes(b"theirs")
            first = subprocess.run(argv, env=s.env, capture_output=True, text=True, preexec_fn=place)
            assert passed(first) == "pinned fixture ran\n" and not (s.app / RECORD).exists(), first
            assert [path.read_bytes() for path in temporary()] == [b"theirs"], (
                f"cleanup removed a file the launch did not make: {temporary()}")
            # A later failure: a directory that is not empty holds the record's name, so the rename
            # fails, and the temporary file this launch made is removed.
            temporary()[0].unlink()
            (s.app / RECORD / "held").mkdir(parents=True)
            assert passed(launch(s, s.app, s.origin, s.cache)) == "pinned fixture ran\n"
            assert not temporary(), f"a launch left the temporary file it made: {temporary()}"

    def test_fresh_app_with_a_warm_cache_and_an_absent_origin_is_refused(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            absent_origin(s, root)
            # The first way out: an update that separated in full keeps the record, applied or current.
            fresh_app = root / "fresh-app"
            update = lambda: command(BINS / "exact-bootstrap", fresh_app, s.origin, s.cache, "--", "update", env=s.env)
            for status in ("Updated toolchain", "is current"):
                (fresh_app / RECORD).unlink(missing_ok=True)
                assert status in passed(update())
                assert (fresh_app / RECORD).is_file(), f"an update ({status}) that separated in full kept no record"
            s.origin.rename(root / "origin-away")
            warm_launch(s, fresh_app, s.origin, s.cache)

    def test_one_reading_of_an_origin_spelling(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            (root / "mirror:").mkdir()
            (root / "mirror:" / "current").symlink_to(s.origin, target_is_directory=True)
            spelt = f"{root}/mirror://current"
            publisher = lambda origin: command(BINS / "exact-toolchain-publish", "--repair-head", origin, s.key, env=s.env)
            updater = lambda origin: command(BINS / "exact-bootstrap", s.app, origin, s.cache, "--", "update", "--check", env=s.env)
            passed(publisher(spelt))
            assert passed(updater(spelt)).startswith("Toolchain sha256:")
            first = launch(s, s.app, spelt, s.cache)
            assert passed(first) == "pinned fixture ran\n" and "using cached pin" in first.stderr, (
                f"the launcher did not read {spelt} as a directory: {first.stderr.strip()}")
            assert json.loads((s.app / RECORD).read_bytes())[0] == str(Path(spelt)), "the record is of another spelling"
            for location in ("http://127.0.0.1:9", "a+b-c.d://host/path"):
                for name, run in (("publisher", publisher), ("updater", updater)):
                    result = run(location)
                    assert "use a directory, not a location" in result.stderr, (
                        f"the {name} read {location} as a path: {result.stderr.strip()}")
                    refused(result, "toolchain.origin-invalid")

    @unittest.skipUnless(sys.platform == "linux" and shutil.which("strace"), "requires Linux strace")
    def test_warm_launch_with_a_record_makes_no_call_naming_its_origin(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            gone = root / "gone"
            # The bound is zero whatever the origin is and holds: read at two sizes of it.
            runs = ((s.origin, 1, ()), (s.origin, 64, ()), (s.origin, 0, ("--verify",)), (gone, 0, ()),
                    (gone, 0, ("--verify",)), ("http://127.0.0.1:9", 0, ()))
            for origin, entries, flags in runs:
                for entry in range(entries):
                    (s.origin / f"entry-{entry}").touch()
                gone.mkdir()
                self.recorded(s, s.app, origin, s.cache)
                gone.rmdir()
                trace = root / "calls"
                argv = [BINS / "exact-bootstrap", s.app, origin, s.cache, *flags, "--", "version"]
                assert passed(command("strace", "-f", "-qq", "-o", trace, *argv, env=s.env)) == "pinned fixture ran\n"
                calls = [line for line in trace.read_text().splitlines() if "execve(" not in line]
                # The record's own bytes hold the spelling: reading them from the app names no origin.
                named = [line for line in calls if str(origin) in line and not re.match(r"(\d+ +)?p?read(64)?\(", line)]
                assert len(calls) > 20 and any(str(s.cache) in line for line in calls), calls[:5]
                assert not named, (
                    f"a warm launch with a record made {len(named)} system call(s) naming its origin: {named[:3]}")
                held = len(list(s.origin.iterdir()))
                print(f"warm launch {' '.join(flags)} from {origin}: {len(named)} of {len(calls)} system calls name "
                      f"the origin (the origin directory holds {held} entries)")

    @HOLDS
    def test_cold_launch_installs_in_the_cache_it_probed(self):
        with tempfile.TemporaryDirectory() as folder:
            s, packs = fresh(folder)
            root = s.app.parent
            passed(s.publish(FIRST))
            for place in ("probed", "other"):
                (root / place).mkdir()
            link = root / "link"
            link.symlink_to(root / "probed", target_is_directory=True)

            def retarget():
                link.unlink()
                link.symlink_to(root / "other", target_is_directory=True)

            argv = [BINS / "exact-bootstrap", s.app, s.origin, link, "--", "version"]
            result = held_at("cache", argv, s.env, retarget)
            installed = [place for place in ("probed", "other") if (root / place / packs[FIRST]["hash"]).exists()]
            assert installed == ["probed"], (
                f"the hit probe resolved {root / 'probed'}; the launch installed under {installed}")
            assert passed(result) == "pinned fixture ran\n"

    def test_part_fetched_after_a_warm_core_is_kept_from_the_app(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            s = Slice(root, update_schema())
            # The pinned core hands over to the built CLI, which fetches what a browser open needs.
            s.script = '#!/bin/sh\nexec "$EXACT_BUILT" "$@"\n'
            row = s.build(FIRST, 128, (("javascript", "bin/bun"), ("browser", "session/web/helper.mjs")))
            s.qualify(FIRST, True)
            write(s.app_file, {"toolchain": f"sha256:{row['hash']}"})
            (s.app / "app.contract").write_text("")
            passed(s.publish(FIRST))
            env = dict(s.env, EXACT_BUILT=str(BINS / "exact"), CHROME="/bin/sh")
            opened = lambda origin: command(BINS / "exact-bootstrap", s.app, origin, s.cache,
                                            "--", "open", "web", "/", "--json", env=env)
            fetched = lambda: sorted(name for name, part in row["parts"].items()
                                     if (s.cache / part["hash"] / ".complete.json").is_file())
            command(BINS / "exact-bootstrap", s.app, s.origin, s.cache, "--", "ops", "--json", env=env)
            assert (s.cache / row["hash"] / ".complete.json").is_file() and not fetched()
            shutil.copytree(s.origin, s.app / "origin")
            result = opened(s.app / "origin")
            assert "using cached pin" in result.stderr, result
            assert not fetched(), f"the parts {fetched()} were fetched from an origin inside the app"
            assert "toolchain.directory-overlap" in result.stdout + result.stderr, result
            # The same command with the origin outside the app fetches both parts.
            assert "toolchain.directory-overlap" not in opened(s.origin).stdout and fetched() == ["browser", "javascript"]

    def test_cli_given_no_app_by_its_bootstrap_uses_its_own(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            s = Slice(root, update_schema())
            row = s.build(FIRST, 128, (("javascript", "bin/bun"), ("browser", "session/web/helper.mjs")))
            s.qualify(FIRST, True)
            write(s.app_file, {"toolchain": f"sha256:{row['hash']}"})
            (s.app / "app.contract").write_text("")
            passed(s.publish(FIRST))
            passed(s.bootstrap("version"))
            (s.app / RECORD).unlink()
            # An older bootstrap sets the root and the origin, names no app and keeps no record.
            env = dict(s.env, EXACT_TOOLCHAIN_ROOT=str(s.cache / row["hash"]), EXACT_TOOLCHAIN_ORIGIN=str(s.origin),
                       EXACT_TOOLCHAIN_CACHE=str(s.cache), CHROME="/bin/sh")
            assert "EXACT_TOOLCHAIN_APP" not in env
            said = lambda: (lambda result: result.stdout + result.stderr)(
                command(BINS / "exact", "open", "web", "/", "--json", cwd=s.app, env=env))
            complete = lambda: sorted(name for name, part in row["parts"].items()
                                      if (s.cache / part["hash"] / ".complete.json").is_file())
            cold = said()
            assert complete() == ["browser", "javascript"], cold
            assert (s.app / RECORD).is_file(), f"a part fetch kept no record in the command's own app: {cold.strip()[:300]}"
            s.origin.rename(root / "origin-away")
            warm = said()
            assert "toolchain.origin-unchecked" not in warm and warm.count("fetched_bytes=0") == 2, (
                f"a CLI given no app checked its origin for parts the cache holds complete: {warm.strip()[:400]}")
            # With no record in its app the same command is refused, and the advice it gives works.
            (s.app / RECORD).unlink()
            assert "toolchain.origin-unchecked" in said(), (
                "a CLI given no app took parts for an app with no record while its origin does not resolve")
            (root / "origin-away").rename(s.origin)
            passed(command(BINS / "exact", "update", cwd=s.app, env=env))
            s.origin.rename(root / "origin-away")
            assert "toolchain.origin-unchecked" not in said(), "the record an update kept did not admit the parts"

    def test_parts_come_from_the_cache_that_was_checked(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            s = Slice(root, update_schema())
            # The pinned command retargets the cache link it is given, then runs a part by name;
            # the part says which cache it ran from.
            s.script = ('#!/bin/sh\ncase "$0" in */bun) echo "$0"; exit;; esac\n'
                        'ln -sfn "$2" "$1"\nprintf \'%s\\n\' "$EXACT_TOOLCHAIN_CACHE"\nexec bun\n')
            row = s.build(FIRST, 128, (("javascript", "bin/bun"),))
            s.qualify(FIRST, True)
            write(s.app_file, {"toolchain": f"sha256:{row['hash']}"})
            passed(s.publish(FIRST))
            link = root / "link"
            # The checked cache holds the part complete and no core; the other holds a bare file.
            passed(command(BINS / "exact-bootstrap", s.app, s.origin, root / "checked", "--", "update", env=s.env))
            shutil.rmtree(root / "checked" / row["hash"])
            bare = root / "other" / row["parts"]["javascript"]["hash"] / "bin" / "bun"
            bare.parent.mkdir(parents=True)
            shutil.copy(s.pack / (FIRST + "javascript") / "bin" / "bun", bare)
            link.symlink_to(root / "checked", target_is_directory=True)
            result = command(BINS / "exact-bootstrap", s.app, s.origin, link, "--", link, root / "other", env=s.env)
            assert "fetched_bytes=0" not in result.stderr and link.resolve() == root / "other", result
            cache, part = (result.stdout.splitlines() + ["nowhere", "nowhere"])[:2]
            assert (cache, Path(part).parents[2]) == (str(root / "checked"), root / "checked"), (
                f"the core was installed under {root / 'checked'}; the child was given the cache "
                f"{cache} and ran the part from {part}")

    def test_only_complete_parts_are_on_the_path(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            s = Slice(root, update_schema())
            # The pinned core runs a part by name, after the built CLI has fetched the parts
            # when it is asked to.
            s.script = ('#!/bin/sh\ncase "$0" in */bun) echo "the part"; exit;; esac\n'
                        '[ "$1" = fetch ] && "$EXACT_BUILT" open web / --json >/dev/null 2>&1\nexec bun\n')
            row = s.build(FIRST, 128, (("javascript", "bin/bun"), ("browser", "session/web/helper.mjs")))
            s.qualify(FIRST, True)
            write(s.app_file, {"toolchain": f"sha256:{row['hash']}"})
            (s.app / "app.contract").write_text("")
            passed(s.publish(FIRST))
            part = s.cache / row["parts"]["javascript"]["hash"]
            own = root / "own"
            own.mkdir()
            (own / "bun").write_text("#!/bin/sh\necho the one found later\n")
            (own / "bun").chmod(0o755)
            env = dict(s.env, PATH=f"{own}{os.pathsep}{s.env['PATH']}", EXACT_BUILT=str(BINS / "exact"), CHROME="/bin/sh")
            launch = lambda *args: command(BINS / "exact-bootstrap", s.app, s.origin, s.cache, "--", *args, env=env)
            later = passed(launch("fetch")).strip()
            assert (part / ".complete.json").is_file() and later == "the part", (
                f"a part fetched after the launch was not on PATH: the child ran {later}")
            assert passed(launch("run")) == "the part\n"
            # A command that uses no part tests a part by its marker's presence alone; the walk of
            # what the marker records is made by the command that uses the part.
            (part / "bin" / "left").touch()
            ran = passed(launch("run")).strip()
            assert ran == "the part", f"a part with its marker was tested by a walk of its files: the child ran {ran}"
            (part / ".complete.json").unlink()
            ran = passed(launch("run")).strip()
            assert ran == "the one found later", f"a part directory without its marker was on PATH: the child ran {ran}"
