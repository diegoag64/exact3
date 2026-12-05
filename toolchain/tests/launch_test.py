"""Launch from a warm cache: what is checked, what the app records, and what is on PATH.

Run through `publish_test.py`, whose fixture this file uses:

    python3 toolchain/tests/publish_test.py BINS Launch
"""
from publish_test import *
from tls_fixture import REFUSED_ORIGIN

HOLDS = unittest.skipUnless(COUNTS, "the hold is a development hook")
RECORD = Path(".exact") / "toolchain-checked.json"
LAUNCH = "launch again with the origin reachable, which fetches both"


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


def pin_of(s):
    return json.loads(s.app_file.read_text())["toolchain"].removeprefix("sha256:")


def hashed(result):
    """Installed bytes a launch compared with its pinned archive (counted in development)."""
    return sum(int(line.split()[2]) for line in result.stderr.splitlines() if line.startswith("toolchain-hash "))


def read_as_earlier(entry):
    """The marker as the reader before this one takes it: these fields of every file, each compared in full."""
    complete = json.loads((entry / ".complete.json").read_bytes())
    if "manifest_sha256" in complete:
        assert complete.pop("manifest_sha256") == sha((entry / "manifest.json").read_bytes())
    assert set(complete) == {"hash", "archive_bytes", "files"} and complete["files"], complete
    for name, stamp in complete["files"].items():
        at = (entry / name).lstat()
        part = lambda ns: [ns // 10**9, ns % 10**9]
        earlier = dict(bytes=at.st_size, mode=at.st_mode, modified=part(at.st_mtime_ns),
                       changed=part(at.st_ctime_ns), device=at.st_dev, inode=at.st_ino)
        assert stamp == earlier, f"an earlier toolchain refuses this marker at {name}: {stamp}, not {earlier}"
    return complete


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

    def test_large_pinned_manifest_launches_and_updates(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = self.warm(folder)
            settings = dict(json.loads(s.app_file.read_bytes()), padding="x" * (1024 * 1024))
            write(s.app_file, settings)
            warm_launch(s, s.app, s.origin, s.cache)
            passed(s.publish(SECOND, sha(s.head.read_bytes())))
            assert "Updated toolchain" in passed(s.bootstrap("update"))
            updated = json.loads(s.app_file.read_bytes())
            assert updated["padding"] == settings["padding"]
            assert updated["toolchainRelease"]["sequence"] == 2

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
            # The CLI hands the updater the spelling as given; a release CLI reads no directory
            # origin, and there the bootstrap, which absolutizes it, is the updater.
            passed(command(BINS / "exact", "update", cwd=s.app, env=env) if COUNTS else
                   command(BINS / "exact-bootstrap", ".", relative, s.cache, "--airgapped-origin",
                           "--", "update", cwd=s.app, env=env))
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
            argv = [str(arg) for arg in (BINS / "exact-bootstrap", s.app, s.origin, s.cache, "--airgapped-origin", "--", "version")]
            temporary = lambda: list((s.app / ".exact").glob(f"{RECORD.name}.*"))
            # A file a killed launch left, at the id this launch runs under: the record is kept all
            # the same, and the file is left as it was.
            place = lambda: (s.app / f"{RECORD}.{os.getpid()}").write_bytes(b"theirs")
            first = subprocess.run(argv, env=s.env, capture_output=True, text=True, preexec_fn=place)
            assert passed(first) == "pinned fixture ran\n", first
            assert (s.app / RECORD).is_file(), "a file left at the launch's id kept its record from being written"
            assert [path.read_bytes() for path in temporary()] == [b"theirs"], (
                f"a launch removed a file it did not make, or left one: {temporary()}")
            # A later failure: a directory that is not empty holds the record's name, so the rename
            # fails, and the temporary file this launch made is removed.
            temporary()[0].unlink(), (s.app / RECORD).unlink()
            (s.app / RECORD / "held").mkdir(parents=True)
            assert passed(launch(s, s.app, s.origin, s.cache)) == "pinned fixture ran\n"
            assert not temporary(), f"a launch left the temporary file it made: {temporary()}"

    def test_copied_cache_launches(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            restored, pin = root / "restored", json.loads(s.app_file.read_text())["toolchain"].removeprefix("sha256:")
            # Attributes kept: names, sizes, modes and modification times. Every file is a new inode.
            passed(command("cp", "-a", s.cache, restored))
            shutil.rmtree(s.cache)
            archive, away = restored / f"{pin}.tar.gz", root / "archive-away"

            def by_marker(run):
                """With its archive away an entry launches by its marker or not at all."""
                archive.rename(away)
                try:
                    return run()
                finally:
                    away.rename(archive)

            # The record names a cache by its path, so the copy is checked in full once, with its
            # origin resolving; after that it launches from the record with the origin away.
            first = by_marker(lambda: launch(s, s.app, s.origin, restored))
            assert first.returncode == 0, f"a copied cache did not launch: {first.stderr.strip()}"
            assert "using cached pin" in first.stderr and first.stdout == "pinned fixture ran\n", first
            assert json.loads((s.app / RECORD).read_bytes()) == [str(s.origin), str(restored)]
            s.origin.rename(root / "origin-away")
            again = lambda: (by_marker(lambda: warm_launch(s, s.app, s.origin, restored)),
                             warm_launch(s, s.app, s.origin, restored, "--verify"))
            again()
            exact, marker = restored / pin / "bin" / "exact", restored / pin / ".complete.json"
            was, text = exact.stat(), exact.read_bytes()
            settled = marker.read_bytes()
            stale = json.loads(settled)
            stale["files"]["bin/exact"]["inode"] += 1
            write(marker, stale)
            passed(launch(s, s.app, s.origin, restored))
            assert marker.read_bytes() == settled, "cache entry kept a marker for another inode"

            def put(data=text, mode=was.st_mode & 0o7777, modified=was.st_mtime_ns):
                exact.write_bytes(data)
                exact.chmod(mode)
                os.utime(exact, ns=(was.st_atime_ns, modified))

            # A restore that keeps whole seconds and a marker of other files both settle once.
            put(modified=was.st_mtime_ns // 10**9 * 10**9)
            passed(launch(s, s.app, s.origin, restored))
            again()
            complete = json.loads(marker.read_bytes())
            for stamp in complete["files"].values():
                stamp.update(changed=[1, 1], device=1, inode=1, modified=[stamp["modified"][0], 7])
            marker.write_text(json.dumps(complete))
            passed(launch(s, s.app, s.origin, restored))
            again()
            put(mode=0o700)
            passed(launch(s, s.app, s.origin, restored))
            again()
            changes = (("its size", dict(data=text + b"\n")), ("its mode", dict(mode=0o644)),
                       ("its bytes a second later", dict(data=text.replace(b"ran", b"RAN"), modified=was.st_mtime_ns + 10**9)))
            for name, change in changes:
                put(**change)
                result = launch(s, s.app, s.origin, restored)
                assert result.returncode != 0, f"a cache entry launched with {name} changed"
                refused(result, "toolchain.manifest-mismatch")
                put()
                passed(launch(s, s.app, s.origin, restored))
                again()

    def test_same_second_cache_mutation_is_refused(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = self.warm(folder)
            entry = s.cache / pin_of(s)
            exact = entry / "bin/exact"
            old = exact.stat()
            bytes_ = exact.read_bytes()
            assert bytes_.count(b"ran") == 1
            exact.write_bytes(bytes_.replace(b"ran", b"Ran"))
            second, nanos = divmod(old.st_mtime_ns, 10**9)
            changed = second * 10**9 + (nanos + 500_000_000) % 10**9
            os.utime(exact, ns=(old.st_atime_ns, changed))
            assert exact.stat().st_mtime_ns == changed and exact.stat().st_size == old.st_size
            self.refused_in(launch(s, s.app, s.origin, s.cache), entry,
                            "toolchain.manifest-mismatch", "bin/exact differs in bytes")

    def test_marker_is_the_one_an_earlier_toolchain_reads(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            entry = s.cache / pin_of(s)
            complete = read_as_earlier(entry)
            # The reverse: the same fields as another writer serialises them launch here unhashed.
            (entry / ".complete.json").write_text(json.dumps(complete, indent=1))
            assert hashed(launch(s, s.app, s.origin, s.cache)) == 0
            warm_launch(s, s.app, s.origin, s.cache)

    def test_restore_under_another_umask_launches(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = fresh(folder)
            root = s.app.parent
            passed(s.publish(FIRST))
            under = lambda mask, *argv: command("sh", "-c", f'umask {mask}; exec "$@"', "sh", *argv, env=s.env)
            passed(under("002", *s.bootstrap_args("version")))
            listed = (s.cache / pin_of(s) / "manifest.json").stat().st_mode & 0o7777
            assert listed == 0o644, f"the installed manifest's mode came from the umask: {listed:o}"
            for mask in ("022", "077"):
                restored = root / f"restored-{mask}"
                restored.mkdir()
                pipe = 'tar -cf - -C "$1" . | tar -xf - --no-same-permissions -C "$2"'
                passed(under(mask, "sh", "-c", pipe, "sh", s.cache, restored))
                pin = pin_of(s)
                (restored / f"{pin}.tar.gz").unlink()
                first = launch(s, s.app, s.origin, restored)
                assert first.returncode == 0, f"a cache restored under umask {mask} did not launch: {first.stderr.strip()}"
                assert first.stdout == "pinned fixture ran\n", first
                marker = restored / pin / ".complete.json"
                mode = json.loads(marker.read_bytes())
                mode["files"]["bin/exact"]["mode"] ^= 0o040
                write(marker, mode)
                warm_launch(s, s.app, s.origin, restored)

    def test_restored_tree_without_archive_refuses_changed_bytes(self):
        for name, old, new in (("bin/exact", b"ran", b"RAN"),
                               ("manifest.json", b'"version":2', b'"version":3')):
            with self.subTest(file=name), tempfile.TemporaryDirectory() as folder:
                s, _ = self.warm(folder)
                copy, entry, _ = self.copy_with_times_reset(s, "copy")
                (copy / f"{pin_of(s)}.tar.gz").unlink()
                payload = entry / name
                before = payload.stat()
                text = payload.read_bytes()
                assert text.count(old) == 1
                payload.write_bytes(text.replace(old, new))
                os.utime(payload, ns=(before.st_atime_ns, before.st_mtime_ns))
                marker = entry / ".complete.json"
                recorded = marker.read_bytes()
                self.refused_in(launch(s, s.app, s.origin, copy), entry,
                                "toolchain.manifest-mismatch", f"{name} differs in bytes")
                assert recorded == marker.read_bytes()
                payload.write_bytes(text)
                assert passed(launch(s, s.app, s.origin, copy)) == "pinned fixture ran\n"
                warm_launch(s, s.app, s.origin, copy)
                missing = launch(s, s.app, s.origin, copy, "--verify")
                self.refused_in(missing, entry, "toolchain.manifest-mismatch", ".tar.gz cannot be read")

    def copy_with_times_reset(self, s, name):
        """`cp -r` gives every file the time of the copy; here one instant, as a store that clamps times."""
        copy = s.app.parent / name
        passed(command("cp", "-r", s.cache, copy))
        for path in copy.rglob("*"):
            os.utime(path, (10**9, 10**9))
        entry = copy / pin_of(s)
        listed = (entry / "manifest.json").read_bytes()
        # Every byte of the entry is compared, the manifest's own as any other file's.
        return copy, entry, len(listed) + sum(file["bytes"] for file in json.loads(listed)["files"].values())

    def refused_in(self, result, entry, code, *texts, again=LAUNCH):
        """A refusal that names the entry, the file and what is wrong, and gives the one remedy that clears it."""
        assert result.returncode != 0 and not result.stdout, f"an entry that should be refused ran: {result.stdout}"
        refused(result, code)
        for text in (f"in {entry}: ", *texts, f"; remove this cache entry and its archive and {again}"):
            assert text in result.stderr, f"the refusal lacks {text!r}: {result.stderr.strip()}"
        assert "repair the input" not in result.stderr, f"the refusal gives a second remedy: {result.stderr.strip()}"

    def test_settle_refusals_name_the_file_and_what_clears_it(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            copy, entry, _ = self.copy_with_times_reset(s, "copy")
            archive, marker = copy / f"{pin_of(s)}.tar.gz", (entry / ".complete.json").read_bytes()
            kept, listed, payload = archive.read_bytes(), entry / "manifest.json", entry / "payload"

            def refusal(code, *texts):
                self.refused_in(launch(s, s.app, s.origin, copy), entry, code, *texts)
                assert (entry / ".complete.json").read_bytes() == marker, "a refused settle rewrote the marker"

            # Times reset and the archive dropped: the two a restore does together.
            archive.unlink()
            # A marker of the earlier format has no content digest for a detached tree.
            old_marker = marker
            legacy = json.loads(marker)
            del legacy["manifest_sha256"]
            write(entry / ".complete.json", legacy)
            marker = (entry / ".complete.json").read_bytes()
            refusal("toolchain.manifest-mismatch", f"{archive} cannot be read (")
            marker = old_marker
            (entry / ".complete.json").write_bytes(marker)
            archive.write_bytes(kept[:-1] + bytes([kept[-1] ^ 1]))
            refusal("toolchain.hash-mismatch", f"{archive} is not the pinned archive (")
            archive.write_bytes(kept)
            text = listed.read_bytes()
            listed.write_bytes(b"{")
            refusal("toolchain.manifest-mismatch", "manifest.json differs in bytes")
            listed.write_bytes(text)
            for name, path in (("manifest.json", listed), ("payload", payload)) if os.geteuid() else ():
                path.chmod(0)
                refusal("toolchain.manifest-mismatch", f"{name} cannot be read (")
                path.chmod(0o644)
            if os.geteuid():
                (entry / "bin").chmod(0)
                refusal("toolchain.manifest-mismatch", f"{entry / 'bin'} cannot be read (")
                (entry / "bin").chmod(0o755)
            for left in (None, entry / "elsewhere"):
                (entry / ".complete.json").unlink(missing_ok=True)
                if left:
                    (entry / ".complete.json").symlink_to(left)
                absent = launch(s, s.app, s.origin, copy)
                self.refused_in(absent, entry, "toolchain.incomplete-cache", ".complete.json is not a regular file that can be read")
            (entry / ".complete.json").unlink()
            (entry / ".complete.json").write_bytes(marker)
            # The remedy is true: with the entry and its archive removed, the launch fetches both.
            archive.unlink()
            shutil.rmtree(entry)
            again = launch(s, s.app, s.origin, copy)
            assert passed(again) == "pinned fixture ran\n" and "fetched_bytes=0" not in again.stderr, again.stderr
            assert archive.read_bytes() == kept

    def test_marker_that_does_not_parse_is_settled_by_the_bytes(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            entry, exact = s.cache / pin_of(s), s.cache / pin_of(s) / "bin" / "exact"
            payload = len((entry / "manifest.json").read_bytes()) + sum(
                file["bytes"] for file in json.loads((entry / "manifest.json").read_bytes())["files"].values())
            # Empty or cut short, as a rename that was never synced can leave it after a power loss.
            for short in (b"", b'{"hash":"'):
                (entry / ".complete.json").write_bytes(short)
                result = launch(s, s.app, s.origin, s.cache)
                assert result.returncode == 0 and result.stdout == "pinned fixture ran\n", (
                    f"a marker that does not parse was refused: {result.stderr.strip()}")
                if COUNTS:
                    assert hashed(result) == payload, f"compared {hashed(result)} of {payload} bytes"
                self.launches_by_its_marker(s, s.cache, pin_of(s), "the entry was not given a marker of its own files")
            # The bytes decide: such a marker over a changed file is refused, and stays as it was.
            (entry / ".complete.json").write_bytes(b"{")
            text = exact.read_bytes()
            exact.write_bytes(text.replace(b"ran", b"RAN"))
            changed = launch(s, s.app, s.origin, s.cache)
            self.refused_in(changed, entry, "toolchain.manifest-mismatch", "bin/exact differs in bytes")
            assert (entry / ".complete.json").read_bytes() == b"{", "a refused settle rewrote the marker"

    def test_verify_leaves_a_marker_that_agrees_and_takes_no_lock(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            entry = s.cache / pin_of(s)
            payload = len((entry / "manifest.json").read_bytes()) + sum(
                file["bytes"] for file in json.loads((entry / "manifest.json").read_bytes())["files"].values())
            written = lambda: ((entry / ".complete.json").stat().st_ino, (entry / ".complete.json").read_bytes())
            before = written()
            once = launch(s, s.app, s.origin, s.cache, "--verify")
            assert passed(once) == "pinned fixture ran\n"
            assert not COUNTS or hashed(once) == payload, f"--verify compared {hashed(once)} of {payload} bytes"
            assert written() == before, "--verify replaced a marker that already was what it would write"
            # Another process holds the cache lock, as an update does while it hashes and syncs.
            lock = os.open(s.cache, os.O_RDONLY)
            fcntl.flock(lock, fcntl.LOCK_EX)
            try:
                locked = launch(s, s.app, s.origin, s.cache, "--verify")
            except subprocess.TimeoutExpired:
                raise AssertionError("--verify waited for the cache lock over a marker that agrees") from None
            finally:
                os.close(lock)
            assert passed(locked) == "pinned fixture ran\n" and written() == before

    def test_reused_entry_refused_by_an_update_says_to_run_the_update_again(self):
        with tempfile.TemporaryDirectory() as folder:
            s, packs = fresh(folder)
            root, second = s.app.parent, packs[SECOND]["hash"]
            passed(s.publish(FIRST))
            passed(s.bootstrap("version"))
            passed(s.publish(SECOND, sha(s.head.read_bytes())))
            other = root / "other-app"
            other.mkdir()
            write(other / "app.json", {"toolchain": f"sha256:{second}"})
            assert passed(launch(s, other, s.origin, s.cache)) == "pinned fixture ran\n"
            copy, _, _ = self.copy_with_times_reset(s, "copy")
            exact, first = copy / second / "bin" / "exact", pin_of(s)
            exact.write_bytes(exact.read_bytes().replace(b"ran", b"RAN"))
            os.utime(exact, (10**9, 10**9))
            update = lambda: command(BINS / "exact-bootstrap", s.app, s.origin, copy,
                                     "--airgapped-origin", "--", "update", env=s.env)
            refusal = update()
            told = refusal.stdout + refusal.stderr
            assert refusal.returncode != 0 and pin_of(s) == first, f"an update reused a changed entry: {told}"
            for text in (f"in {copy / second}: bin/exact differs in bytes; remove this cache entry and its archive and run the update again", ):
                assert text in told, f"the refusal lacks {text!r}: {told}"
            assert "launch again" not in told and "repair the input" not in told, f"the refusal gives a remedy that is not true here: {told}"
            # A launch runs the previous pin and fetches nothing for the new head.
            assert passed(launch(s, s.app, s.origin, copy)) == "pinned fixture ran\n" and (copy / second / "bin" / "exact").read_bytes() == exact.read_bytes()
            # The remedy is true: with the entry and its archive removed, the update fetches both.
            shutil.rmtree(copy / second)
            (copy / f"{second}.tar.gz").unlink()
            again = update()
            assert again.returncode == 0 and pin_of(s) == second, f"the update's remedy did not clear it: {again.stdout} {again.stderr}"
            self.launches_by_its_marker(s, copy, second, "the refetched entry does not launch")

    def test_part_refused_under_verify_names_the_command_that_fetches_it(self):
        with tempfile.TemporaryDirectory() as folder:
            s, packs = fresh(folder, names=(("javascript", "bin/bun"),))
            passed(s.publish(FIRST))
            passed(s.bootstrap("version"))
            part = packs[FIRST]["parts"]["javascript"]["hash"]
            # A launch pinned to the part installs its entry and archive, then refuses it as no core.
            other = s.app.parent / "other-app"
            other.mkdir()
            write(other / "app.json", {"toolchain": f"sha256:{part}"})
            refused(launch(s, other, s.origin, s.cache), "toolchain.manifest-mismatch")
            bun = s.cache / part / "bin" / "bun"
            assert passed(launch(s, s.app, s.origin, s.cache, "--verify")) == "pinned fixture ran\n"
            bun.write_bytes(bytes(byte ^ 1 for byte in bun.read_bytes()))
            changed = launch(s, s.app, s.origin, s.cache, "--verify")
            self.refused_in(changed, s.cache / part, "toolchain.manifest-mismatch", "bin/bun differs in bytes",
                            again="open the app on the web host with the origin reachable, which fetches both")
            assert "launch again" not in changed.stderr, changed.stderr

    def test_ignore_file_where_no_link_can_be_made(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            shutil.rmtree(s.app / ".exact")
            # A development build refuses the link when told to, as a volume without hard links does.
            result = command(BINS / "exact-bootstrap", s.app, s.origin, s.cache, "--airgapped-origin", "--", "version", env=dict(s.env, EXACT_TOOLCHAIN_NO_LINKS="1"))
            assert passed(result) == "pinned fixture ran\n"
            left = {path.name: path.read_bytes() for path in (s.app / ".exact").iterdir()}
            assert left.get(".gitignore") == b"*\n" and sorted(left) == [".gitignore", RECORD.name], (
                f"where no link can be made `.exact` holds {sorted(left)} and an ignore file of {left.get('.gitignore')!r}")

    @unittest.skipUnless(os.geteuid(), "a superuser writes whatever its file size limit")
    def test_ignore_file_already_there_has_no_temporary_made(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            for there in ("file", "link"):
                for path in (s.app / ".exact").iterdir():
                    path.unlink()
                if there == "file":
                    (s.app / ".exact" / ".gitignore").write_text("kept\n")
                else:
                    (s.app / ".exact" / ".gitignore").symlink_to(root / "elsewhere")
                # A file size limit of zero ends the process at its first write: the record's, if no temporary is made.
                argv = ("sh", "-c", 'ulimit -f 0; exec "$@"', "sh", BINS / "exact-bootstrap", s.app, s.origin, s.cache, "--airgapped-origin", "--", "version")
                killed = command(*argv, env=s.env)
                left = sorted(path.name for path in (s.app / ".exact").iterdir())
                assert killed.returncode != 0 and len(left) == 2, f"the launch was not ended at its first write: {killed}, {left}"
                assert left[1].startswith(RECORD.name + "."), f"a temporary was made beside an ignore {there} already there: {left}"

    @unittest.skipUnless(os.geteuid(), "a superuser writes whatever its file size limit")
    def test_ignore_file_whose_write_fails_is_removed(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            shutil.rmtree(s.app / ".exact")
            # A file size limit of zero, its signal ignored, fails every write to a file: here the
            # platform's own refusal of the write to the ignore file made in place.
            argv = ("sh", "-c", 'trap "" XFSZ; ulimit -f 0; exec "$@"', "sh", BINS / "exact-bootstrap", s.app, s.origin, s.cache, "--airgapped-origin", "--", "version")
            result = command(*argv, env=dict(s.env, EXACT_TOOLCHAIN_NO_LINKS="1"))
            left = sorted(path.name for path in (s.app / ".exact").iterdir())
            assert passed(result) == "pinned fixture ran\n" and left == [], f"an ignore file whose write failed was left: {left}"

    def test_ignore_file_of_no_length_is_filled_and_any_other_is_left(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            ignore, elsewhere = s.app / ".exact" / ".gitignore", root / "elsewhere"
            for held, then in ((b"", b"*\n"), (b"\n", b"\n"), (b"k", b"k"), (None, b"")):
                for path in (s.app / ".exact").iterdir():
                    path.unlink()
                elsewhere.write_bytes(b"")
                # A kill between the creation and the write leaves a file of no length; a link is another's.
                ignore.write_bytes(held) if held is not None else ignore.symlink_to(elsewhere)
                assert passed(launch(s, s.app, s.origin, s.cache)) == "pinned fixture ran\n"
                assert ignore.read_bytes() == then and ignore.is_symlink() == (held is None), (
                    f"an ignore file of {held!r} was left as {ignore.read_bytes()!r}")
                left = sorted(path.name for path in (s.app / ".exact").iterdir())
                assert left == [".gitignore", RECORD.name], f"`.exact` holds {left}"

    def test_file_name_holding_a_remedys_words_changes_no_remedy(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            name = "x; remove this cache entry and its archive and y"
            general = "; repair the input or refetch the pinned archive"
            # Not an entry's refusal: a link in a directory to pack, named in the refusal.
            source, pins = root / "source", root / "pins.json"
            (source / "bin").mkdir(parents=True)
            (source / name).symlink_to(root)
            write(pins, {})
            packed = command(BINS / "exact-bootstrap", "pack", source, FIRST, TARGET, root / "packed", "core", pins)
            refused(packed, "toolchain.unsafe-path")
            assert packed.stderr.rstrip().endswith(name + general), f"a file name changed the remedy: {packed.stderr.strip()}"
            # An entry's refusal: an extra file of that name is told with the entry's one remedy, once.
            entry = s.cache / pin_of(s)
            (entry / name).write_bytes(b"")
            extra = launch(s, s.app, s.origin, s.cache)
            self.refused_in(extra, entry, "toolchain.manifest-mismatch", f"{name} is extra; remove this cache entry and its archive and {LAUNCH}")
            assert extra.stderr.count(LAUNCH) == 1, f"the remedy is given twice: {extra.stderr.strip()}"

    def test_entry_that_is_no_directory_is_told_as_the_entry(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            copy, entry, _ = self.copy_with_times_reset(s, "copy")
            entry.rename(root / "moved")
            for there in ("link", "file"):
                entry.symlink_to(root / "moved", target_is_directory=True) if there == "link" else entry.write_bytes(b"")
                result = launch(s, s.app, s.origin, copy)
                self.refused_in(result, entry, "toolchain.incomplete-cache", "the entry is not a directory")
                assert ".complete.json" not in result.stderr, f"an entry that is a {there} was told as its marker: {result.stderr.strip()}"
                entry.unlink()

    @unittest.skipUnless(os.geteuid(), "a superuser writes a cache whatever its mode")
    def test_part_whose_marker_does_not_parse_in_a_cache_that_cannot_be_written(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            s = Slice(root, update_schema())
            # The pinned core hands the built CLI the command that uses the parts, and so fetches them.
            s.script = '#!/bin/sh\nexec "$EXACT_BUILT" open web / --json\n'
            row = s.build(FIRST, 128, (("javascript", "bin/bun"), ("browser", "session/web/helper.mjs")))
            s.qualify(FIRST, True)
            write(s.app_file, {"toolchain": f"sha256:{row['hash']}"})
            (s.app / "app.contract").write_text("")
            passed(s.publish(FIRST))
            part = s.cache / row["parts"]["javascript"]["hash"]
            env = dict(s.env, EXACT_BUILT=str(BINS / "exact"), CHROME="/bin/sh")
            opened = lambda: command(BINS / "exact-bootstrap", s.app, s.origin, s.cache, "--airgapped-origin", "--", "open", env=env)
            first = opened()
            assert (part / ".complete.json").is_file(), f"the part was not fetched: {first}"
            marker = (part / ".complete.json").read_bytes()
            # Cut short, as a power loss leaves it: settled by the bytes and rewritten where the cache can be written.
            (part / ".complete.json").write_bytes(b"{")
            opened()
            assert (part / ".complete.json").read_bytes() == marker, "a part's marker that does not parse was not rewritten"
            (part / ".complete.json").write_bytes(b"{")
            s.cache.chmod(0o555)
            try:
                result = opened()
            finally:
                s.cache.chmod(0o755)
            told = result.stdout + result.stderr
            for text in ("toolchain.incomplete-cache", f"in {part}: .complete.json does not parse",
                         "remove this cache entry and its archive and open the app on the web host"):
                assert text in told, f"the refusal lacks {text!r}: {told.strip()}"
            assert "EOF" not in told and "repair the input" not in told, f"the refusal is the parser's: {told.strip()}"

    def test_manifest_is_settled_by_its_bytes(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            raw = passed(command("tar", "-xzOf", s.cache / f"{pin_of(s)}.tar.gz", "manifest.json"))
            assert (s.cache / pin_of(s) / "manifest.json").read_text() == raw, "an installed manifest is not its archive's bytes"
            copy, entry, _ = self.copy_with_times_reset(s, "copy")
            marker = (entry / ".complete.json").read_bytes()
            # The same value in other bytes: a parser calls it equal, the archive does not.
            (entry / "manifest.json").write_text(json.dumps(json.loads(raw), indent=1))
            other = launch(s, s.app, s.origin, copy)
            self.refused_in(other, entry, "toolchain.manifest-mismatch", "manifest.json differs in bytes")
            assert (entry / ".complete.json").read_bytes() == marker, "a marker was rewritten on a parsed comparison's word"
            (entry / "manifest.json").write_text(raw)
            assert passed(launch(s, s.app, s.origin, copy)) == "pinned fixture ran\n"

    def launches_by_its_marker(self, s, cache, pin, what):
        """With its archive away an entry launches by a marker of its own files or not at all."""
        archive, away = cache / f"{pin}.tar.gz", cache.parent / "archive-away"
        archive.rename(away)
        try:
            result = launch(s, s.app, s.origin, cache)
            assert result.returncode == 0 and result.stdout == "pinned fixture ran\n", f"{what}: {result.stderr.strip()}"
            read_as_earlier(cache / pin)
        finally:
            away.rename(archive)

    def test_update_that_reuses_an_entry_settles_it_as_a_launch_does(self):
        with tempfile.TemporaryDirectory() as folder:
            s, packs = fresh(folder)
            root, second = s.app.parent, packs[SECOND]["hash"]
            passed(s.publish(FIRST))
            passed(s.bootstrap("version"))
            passed(s.publish(SECOND, sha(s.head.read_bytes())))
            # Another app has put the next head's core in the cache this one shares.
            other = root / "other-app"
            other.mkdir()
            write(other / "app.json", {"toolchain": f"sha256:{second}"})
            assert passed(launch(s, other, s.origin, s.cache)) == "pinned fixture ran\n"
            copy, _, _ = self.copy_with_times_reset(s, "copy")
            before = (copy / second / ".complete.json").read_bytes()
            # The update holds the cache lock while it settles and rewrites the marker: one that
            # took the lock again would wait on itself, and the command's time limit ends it.
            updated = command(BINS / "exact-bootstrap", s.app, s.origin, copy,
                              "--airgapped-origin", "--", "update", env=s.env)
            assert updated.returncode == 0, f"an update that reuses a copied entry was refused: {updated.stdout.strip()} {updated.stderr.strip()}"
            assert pin_of(s) == second and (copy / second / ".complete.json").read_bytes() != before
            self.launches_by_its_marker(s, copy, second, "the entry an update reused was not given its own marker")
            assert sorted(path.name for path in copy.iterdir() if path.name.startswith(".")) == [], "the update left a stage"

    @HOLDS
    def test_install_that_loses_the_race_settles_the_published_entry(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = fresh(folder)
            passed(s.publish(FIRST))
            entry = s.cache / pin_of(s)

            def winner_then_restore():
                assert passed(s.bootstrap("version")) == "pinned fixture ran\n"
                for path in entry.rglob("*"):
                    os.utime(path, (10**9, 10**9))

            argv = [BINS / "exact-bootstrap", s.app, s.origin, s.cache, "--airgapped-origin", "--", "version"]
            loser = held_at("cache", argv, s.env, winner_then_restore)
            assert loser.returncode == 0, f"the loser of an install race refused a published entry: {loser.stderr.strip()}"
            assert loser.stdout == "pinned fixture ran\n" and "fetched_bytes=0" not in loser.stderr, loser
            self.launches_by_its_marker(s, s.cache, pin_of(s), "the entry a race's loser settled was not given its own marker")
            assert [path.name for path in s.cache.iterdir() if path.name.endswith(".stage")] == [], "the loser left a stage"

    def test_verify_gives_a_faithful_copy_a_marker_of_its_own_files(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            copy = root / "copy"
            passed(command("cp", "-a", s.cache, copy))
            entry = copy / pin_of(s)
            self.assertRaises(AssertionError, read_as_earlier, entry)
            assert passed(launch(s, s.app, s.origin, copy, "--verify")) == "pinned fixture ran\n"
            read_as_earlier(entry)
            warm_launch(s, s.app, s.origin, copy)

    @unittest.skipUnless(os.geteuid(), "a superuser writes whatever its file size limit")
    def test_launch_killed_writing_the_ignore_file_leaves_none(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            shutil.rmtree(s.app / ".exact")
            rule = s.app / ".exact" / ".gitignore"
            # A file size limit of zero ends the process at its first write: after the name is made.
            argv = ("sh", "-c", 'ulimit -f 0; exec "$@"', "sh", BINS / "exact-bootstrap", s.app, s.origin, s.cache, "--airgapped-origin", "--", "version")
            killed = command(*argv, env=s.env)
            assert killed.returncode != 0 and (s.app / ".exact").is_dir(), f"the launch was not ended at its write: {killed}"
            assert not rule.exists(), f"a killed launch left an ignore file of {rule.read_bytes()!r}"
            assert passed(launch(s, s.app, s.origin, s.cache)) == "pinned fixture ran\n"
            assert rule.read_bytes() == b"*\n" and rule.stat().st_nlink == 1, "the next launch did not write the ignore file whole"
            # Never over a file and never through a link.
            for path in (s.app / ".exact").iterdir():
                path.unlink()
            rule.symlink_to(root / "elsewhere")
            passed(launch(s, s.app, s.origin, s.cache))
            assert rule.is_symlink() and not (root / "elsewhere").exists(), "the ignore file was written through a link"

    def test_copy_that_resets_times_is_settled_by_its_bytes(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            copy, entry, payload = self.copy_with_times_reset(s, "copy")
            archive, away = copy / f"{pin_of(s)}.tar.gz", root / "archive-away"
            names = sorted(path.name for path in copy.iterdir())
            first = launch(s, s.app, s.origin, copy)
            assert first.returncode == 0, f"a copy that reset its times did not launch: {first.stderr.strip()}"
            assert first.stdout == "pinned fixture ran\n", first
            if COUNTS:
                assert hashed(first) == payload, f"the first launch hashed {hashed(first)} of {payload} payload bytes"
            assert sorted(path.name for path in copy.iterdir()) == names, "the marker's rewrite left a file in the cache"
            settled = (entry / ".complete.json").read_bytes()
            # The marker now records the copy: with the archive away only the fast path can launch.
            archive.rename(away)
            for _ in range(2):
                again = launch(s, s.app, s.origin, copy)
                assert again.returncode == 0, f"a settled copy was hashed again: {again.stderr.strip()}"
                assert again.stdout == "pinned fixture ran\n" and hashed(again) == 0, (
                    f"a settled copy was hashed again: {again.stderr}")
            warm_launch(s, s.app, s.origin, copy)
            # The rewritten marker is the one an installation of these files would have written.
            read_as_earlier(entry)
            # A name the marker does not have is refused before anything is hashed or read.
            (entry / "bin" / "extra").write_bytes(b"#!/bin/sh\n")
            extra = launch(s, s.app, s.origin, copy)
            assert not extra.stdout and hashed(extra) == 0, f"an entry with an extra file ran or was hashed: {extra}"
            refused_naming(extra, "toolchain.manifest-mismatch", "bin/extra is extra")
            (entry / "bin" / "extra").unlink()
            away.rename(archive)
            # A same-size rewrite, its time the rewrite's own: the bytes decide, and name the file.
            exact = entry / "bin" / "exact"
            text = exact.read_bytes()
            for name, data, what in (("its bytes", text.replace(b"ran", b"RAN"), "bin/exact differs in bytes"),
                                     ("its size", text + b"\n", "bin/exact differs in size")):
                exact.write_bytes(data)
                changed = launch(s, s.app, s.origin, copy)
                assert not changed.stdout, f"an entry launched with {name} changed: {changed.stdout}"
                refused_naming(changed, "toolchain.manifest-mismatch", what)
                assert "remove this cache entry" in changed.stderr, changed.stderr
                assert (entry / ".complete.json").read_bytes() == settled, f"a refusal for {name} rewrote the marker"
            exact.write_bytes(text)
            assert passed(launch(s, s.app, s.origin, copy)) == "pinned fixture ran\n"
            exact.unlink()
            refused_naming(launch(s, s.app, s.origin, copy), "toolchain.manifest-mismatch", "bin/exact is absent")

    @unittest.skipUnless(COUNTS, "bytes are counted in development")
    def test_settling_compares_each_payload_byte_once_at_two_sizes(self):
        """The law: a launch by the marker compares no byte; an entry whose metadata is not as its
        marker has it compares its payload once, P bytes, and none at the launches after."""
        sizes = []
        for files in (1, 64):
            with tempfile.TemporaryDirectory() as folder:
                s, _ = fresh(folder, files=files)
                passed(s.publish(FIRST))
                assert hashed(s.bootstrap("version")) == 0, "an installation compared what it had just written"
                assert hashed(launch(s, s.app, s.origin, s.cache)) == 0, "a launch by the marker compared bytes"
                copy, entry, payload = self.copy_with_times_reset(s, "copy")
                counts = [hashed(launch(s, s.app, s.origin, copy)) for _ in range(3)]
                assert counts == [payload, 0, 0], f"{files} files: compared {counts}, not [{payload}, 0, 0]"
                sizes.append(payload)
        assert sizes[1] >= 8 * sizes[0], f"the two sizes are not eightfold apart: {sizes}"

    @unittest.skipUnless(os.geteuid(), "a superuser writes a read-only cache")
    def test_read_only_copy_is_hashed_at_each_launch(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            copy, entry, payload = self.copy_with_times_reset(s, "sealed")
            marker = (entry / ".complete.json").read_bytes()
            sealed = [copy, *(path for path in copy.rglob("*") if path.is_dir())]
            for path in sealed:
                path.chmod(0o555)
            try:
                for _ in range(2):
                    result = launch(s, s.app, s.origin, copy)
                    assert result.returncode == 0, f"a read-only copy did not launch: {result.stderr.strip()}"
                    assert result.stdout == "pinned fixture ran\n", result
                    if COUNTS:
                        assert hashed(result) == payload, f"a read-only copy launched with {hashed(result)} of {payload} bytes hashed"
                once = launch(s, s.app, s.origin, copy, "--verify")
                assert passed(once) == "pinned fixture ran\n"
                if COUNTS:
                    assert hashed(once) == payload, f"--verify compared {hashed(once)} bytes of a {payload} byte entry: more than one pass"
                assert (entry / ".complete.json").read_bytes() == marker
            finally:
                for path in sealed:
                    path.chmod(0o755)

    def test_linked_exact_directory_is_given_no_ignore_file(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            shutil.rmtree(s.app / ".exact")
            (root / "elsewhere").mkdir()
            (s.app / ".exact").symlink_to(root / "elsewhere")
            self.recorded(s, s.app, s.origin, s.cache)
            left = sorted(path.name for path in (root / "elsewhere").iterdir())
            assert left == [RECORD.name], f"a record kept through a linked `.exact` left {left} in its target"

    @unittest.skipUnless(hasattr(os, "lchmod") and os.geteuid(), "no link here can be made unreadable to this account")
    def test_link_the_walk_cannot_read_is_refused(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            (s.app / RECORD).unlink()
            (root / "locked").symlink_to(root)
            os.lchmod(root / "locked", 0)
            before = snapshot(s.app), snapshot(s.cache)
            result = launch(s, s.app, s.origin, root / "locked" / "cache")
            assert result.returncode != 0 and not result.stdout, (
                f"a launch ran from a cache spelt through a link it could not read: {result.stdout.strip()}")
            refused(result, "toolchain.io")
            assert "ermission denied" in result.stderr and before == (snapshot(s.app), snapshot(s.cache)), result.stderr

    def test_cache_path_that_is_not_text_leaves_nothing_in_the_app(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            named = os.fsdecode(os.fsencode(root) + b"/cach\xff")
            try:
                os.rename(s.cache, named)
            except OSError as error:
                self.skipTest(f"this filesystem keeps no name outside UTF-8: {error}")
            (root / "spelt").symlink_to(named)
            shutil.rmtree(s.app / ".exact")
            assert passed(launch(s, s.app, s.origin, root / "spelt")) == "pinned fixture ran\n"
            left = sorted(str(path.relative_to(s.app)) for path in s.app.rglob("*") if path != s.app_file)
            assert not left, f"a launch that could keep no record left files in its app: {left}"

    def test_exact_directory_the_record_makes_is_ignored(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            ignore = s.app / ".exact" / ".gitignore"
            for name, cache in (("beside the app", s.cache), ("under the app", s.app / ".exact" / "toolchain")):
                shutil.rmtree(s.app / ".exact")
                self.recorded(s, s.app, s.origin, cache)
                assert ignore.is_file() and ignore.read_text() == "*\n", f"`.exact` is not ignored, its cache {name}"
            ignore.write_text("kept\n")
            (s.app / RECORD).unlink()
            self.recorded(s, s.app, s.origin, s.cache)
            assert ignore.read_text() == "kept\n", "an ignore file already there was rewritten"

    def test_fresh_app_with_a_warm_cache_and_an_absent_origin_is_refused(self):
        with tempfile.TemporaryDirectory() as folder:
            s, root = self.warm(folder)
            absent_origin(s, root)
            # The first way out: an update that separated in full keeps the record, applied or current.
            fresh_app = root / "fresh-app"
            update = lambda: command(BINS / "exact-bootstrap", fresh_app, s.origin, s.cache, "--airgapped-origin", "--", "update", env=s.env)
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
            updater = lambda origin: command(BINS / "exact-bootstrap", s.app, origin, s.cache, "--airgapped-origin", "--", "update", "--check", env=s.env)
            passed(publisher(spelt))
            assert passed(updater(spelt)).startswith("Toolchain sha256:")
            first = launch(s, s.app, spelt, s.cache)
            assert passed(first) == "pinned fixture ran\n" and "using cached pin" in first.stderr, (
                f"the launcher did not read {spelt} as a directory: {first.stderr.strip()}")
            assert json.loads((s.app / RECORD).read_bytes())[0] == str(Path(spelt)), "the record is of another spelling"
            loopback = REFUSED_ORIGIN.replace("https:", "http:", 1)
            unsupported = "a+b-c.d://127.0.0.1/path"
            for location in (loopback, unsupported):
                result = publisher(location)
                assert "use a directory, not a location" in result.stderr, (
                    f"the publisher read {location} as a path: {result.stderr.strip()}")
                refused(result, "toolchain.origin-invalid")
            result = command(BINS / "exact-bootstrap", s.app, REFUSED_ORIGIN,
                             s.cache, "--", "update", "--check", env=s.env)
            refused(result, "toolchain.origin-connection")
            refused(updater(unsupported), "toolchain.origin-invalid")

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
                argv = [BINS / "exact-bootstrap", s.app, origin, s.cache, *(("--airgapped-origin",) if isinstance(origin, Path) else ()),
                        *flags, "--", "version"]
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

            argv = [BINS / "exact-bootstrap", s.app, s.origin, link, "--airgapped-origin", "--", "version"]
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
                                            "--airgapped-origin", "--", "open", "web", "/", "--json", env=env)
            fetched = lambda: sorted(name for name, part in row["parts"].items()
                                     if (s.cache / part["hash"] / ".complete.json").is_file())
            command(BINS / "exact-bootstrap", s.app, s.origin, s.cache, "--airgapped-origin", "--", "ops", "--json", env=env)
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
            if not COUNTS:
                cold = said()
                assert "toolchain.origin-invalid" in cold and not complete(), cold
            env["EXACT_TOOLCHAIN_AIRGAPPED_ORIGIN"] = str(s.origin)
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
            passed(s.bootstrap("update"))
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
            passed(command(BINS / "exact-bootstrap", s.app, s.origin, root / "checked", "--airgapped-origin", "--", "update", env=s.env))
            shutil.rmtree(root / "checked" / row["hash"])
            bare = root / "other" / row["parts"]["javascript"]["hash"] / "bin" / "bun"
            bare.parent.mkdir(parents=True)
            shutil.copy(s.pack / (FIRST + "javascript") / "bin" / "bun", bare)
            link.symlink_to(root / "checked", target_is_directory=True)
            result = command(BINS / "exact-bootstrap", s.app, s.origin, link, "--airgapped-origin", "--", link, root / "other", env=s.env)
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
            launch = lambda *args: command(BINS / "exact-bootstrap", s.app, s.origin, s.cache, "--airgapped-origin", "--", *args, env=env)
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
