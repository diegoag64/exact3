"""Acceptance checks for update and publication invariants."""
from publish_test import *
import contextlib
from select import select
import stat


class Hardening(unittest.TestCase):
    @unittest.skipUnless(BINS.name == "release" and shutil.which("strings"), "needs release binaries and strings")
    def test_release_has_no_test_switches(self):
        switches = ("EXACT_TOOLCHAIN_TEST_LOOPBACK_HTTP", "EXACT_TOOLCHAIN_DEV_PUBLIC_KEY_HEX",
                    "EXACT_TOOLCHAIN_HOLD", "EXACT_TOOLCHAIN_WORK_COUNTS")
        found = {}
        for binary in ("exact", "exact-bootstrap", "exact-toolchain-publish"):
            strings = passed(command("strings", BINS / binary))
            names = [name for name in switches if name in strings]
            if names:
                found[binary] = names
        assert not found, f"release binaries retained test switches: {found}"

    def test_refused_apply_keeps_the_retained_marker(self):
        with tempfile.TemporaryDirectory() as folder:
            s, packs = fresh(folder, (FIRST,), names=(("javascript", "bin/bun"),))
            passed(s.publish(FIRST))
            original = s.app_file.read_bytes()
            passed(s.directory_update())
            s.app_file.write_bytes(original)
            core = packs[FIRST]
            marker = s.cache / core["hash"] / ".complete.json"
            marker.write_bytes(b"{}")
            part = s.cache / core["parts"]["javascript"]["hash"] / ".complete.json"
            saved = part.read_bytes()
            part.unlink()
            before = cache_digest(s.cache), snapshot(s.app)
            for run in (s.update, lambda: s.bootstrap("update")):
                refused(run(), "toolchain.incomplete-cache")
                assert (cache_digest(s.cache), snapshot(s.app)) == before, "a refused apply changed the cache digest"
            part.write_bytes(saved)
            passed(s.directory_update())
            assert marker.read_bytes() != b"{}"

    @unittest.skipUnless(COUNTS or (sys.platform == "linux" and shutil.which("strace")),
                         "needs a pin commit hold or Linux strace")
    def test_aborted_apply_keeps_the_retained_marker(self):
        with tempfile.TemporaryDirectory() as folder:
            s, packs = fresh(folder, (FIRST,))
            passed(s.publish(FIRST))
            original = s.app_file.read_bytes()
            passed(s.directory_update())
            s.app_file.write_bytes(original)
            marker = s.cache / packs[FIRST]["hash"] / ".complete.json"
            marker.write_bytes(b"{}")
            argv = [BINS / "exact-bootstrap", s.app, s.origin, s.cache, "--airgapped-origin", "--", "update"]
            if COUNTS:
                hold = Path(folder) / "pin-hold"
                os.mkfifo(hold)
                cache = cache_digest(s.cache)
                pending = subprocess.Popen(argv, env=dict(s.env, EXACT_TOOLCHAIN_HOLD=str(hold)),
                                           stderr=subprocess.PIPE)
                try:
                    lock_marker(pending, "toolchain-hold pin")
                finally:
                    pending.terminate()
                    pending.communicate(timeout=10)
                assert pending.returncode < 0
            else:
                result, trace = traced(Path(folder), argv, s.env)
                passed(result)
                boundary = durable_rename(trace, s.app_file, s.app)
                s.app_file.write_bytes(original)
                marker.write_bytes(b"{}")
                cache = cache_digest(s.cache)
                crash_at(Path(folder), argv, s.env, boundary, s.app_file)
            assert cache_digest(s.cache) == cache
            assert s.app_file.read_bytes() == original

    @unittest.skipUnless(sys.platform == "linux" and shutil.which("strace"), "needs strace")
    def test_enrollment_reconciles_save_and_checkpoint(self):
        from prebuilt_test import enrollment_checks

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            s = Slice(root, None)
            write(s.app_file, {"toolchain": "sha256:" + "0" * 64})
            keys = [root / f"{role}.der" for role in ("root", "targets", "timestamp")]
            for key in keys:
                passed(command("bun", "-e", FIXTURE_CRYPTO, "generate", key))
            roots = root / "roots"
            passed(command(BINS / "exact-toolchain-publish", "--trust-init", roots,
                           "exact.toolchain", "stable", *keys, env=s.env))

            def app_copy(_name, suffix):
                app = root / suffix
                app.mkdir()
                shutil.copyfile(s.app_file, app / "app.json")
                return app

            enrollment_checks(self, root, BINS / "exact-bootstrap", roots / "root.1.txt",
                              keys[0], s.env, app_copy)

    def test_current_core_restores_missing_archive_from_signed_record(self):
        with tempfile.TemporaryDirectory() as folder:
            s, packs = fresh(folder, (FIRST,))
            passed(s.publish(FIRST))
            passed(s.bootstrap("update", "--core-only"))
            core = packs[FIRST]["hash"]
            tree = s.cache / core
            archive = s.cache / f"{core}.tar.gz"
            expected, before = archive.read_bytes(), snapshot(s.app)
            inode = tree.stat().st_ino
            archive.unlink()

            record = s.origin / "commits" / f"{FIRST}.json"
            signed_record = record.read_bytes()
            record.write_bytes(signed_record + b" ")
            refused(s.bootstrap("update", "--core-only"), "toolchain.hash-mismatch")
            assert not archive.exists() and snapshot(s.app) == before
            record.write_bytes(signed_record)

            assert "is current" in passed(s.bootstrap("update", "--core-only"))
            assert archive.read_bytes() == expected and tree.stat().st_ino == inode
            assert snapshot(s.app) == before
            warm_launch(s, s.app, s.origin, s.cache, "--verify")

    @unittest.skipUnless(sys.platform == "linux" and shutil.which("strace"), "needs strace")
    def test_core_update_preserves_the_atomic_save_and_waiting_cache_user(self):
        with tempfile.TemporaryDirectory() as folder:
            s, packs = fresh(folder)
            root = Path(folder)
            passed(s.publish(FIRST))
            passed(s.bootstrap("update", "--core-only"))
            old = s.app_file.read_bytes()
            passed(s.publish(SECOND))
            argv = s.bootstrap_args("update", "--core-only")
            output, trace = traced(root, argv, s.env)
            passed(output)
            call, count = durable_rename(trace, s.app_file, s.app)

            other = root / "other-app"
            other.mkdir()
            (other / "app.json").write_bytes(s.app_file.read_bytes())
            second = packs[SECOND]["hash"]
            shutil.rmtree(s.cache / second)
            (s.cache / f"{second}.tar.gz").unlink()
            s.app_file.write_bytes(old)
            save = s.app / "editor-save"
            write(save, dict(json.loads(old), editor=True))
            edited, inode = save.read_bytes(), save.stat().st_ino
            wait = [BINS / "exact-bootstrap", other, s.origin, s.cache, "--airgapped-origin",
                    "--", "update", "--core-only"]

            with ThreadPoolExecutor(max_workers=1) as pool:
                waiter = None

                def edit():
                    nonlocal waiter
                    assert (s.cache / second / ".complete.json").is_file()
                    save.replace(s.app_file)
                    waiter = pool.submit(command, *wait, env=s.env)

                output, _ = traced(
                    root, argv, s.env, inject=f"{call}:delay_enter=2s:when={count}",
                    during=lambda: at_trace(
                        root, lambda line: names_rename(line, s.app_file) and " = " not in line, edit),
                )
                refused(output, "toolchain.app-changed")
                assert s.app_file.read_bytes() == edited and s.app_file.stat().st_ino == inode
                assert not list(s.app.glob(".trust-stage-*"))
                assert "is current" in passed(waiter.result(timeout=10))
            assert (s.cache / second / ".complete.json").is_file(), "the waiting update admitted a rolled-back entry"
            warm_launch(s, other, s.origin, s.cache, "--verify")

    @unittest.skipUnless(sys.platform == "linux" and shutil.which("strace"), "needs strace")
    def test_directory_source_is_opened_by_resolved_path(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = fresh(folder, (FIRST,))
            passed(s.publish(FIRST))
            # The alias is an ancestor so that the no-follow open alone would admit it.
            top = Path(folder) / "top"
            top.symlink_to(s.origin.parent, target_is_directory=True)
            spelt = top / s.origin.name
            log = Path(folder) / "source-open"
            passed(command("strace", "-qq", "-f", "-s", "512", "-o", log,
                           "-e", "trace=openat,openat2",
                           BINS / "exact-bootstrap", s.app, spelt, s.cache, "--airgapped-origin", "--", "update", "--check",
                           env=s.env))
            opens = [line for line in log.read_text().splitlines() if "O_DIRECTORY" in line]
            assert not any(f'"{spelt}"' in line for line in opens), "the client opened the operator's spelling"
            assert any(f'"{s.origin}"' in line for line in opens), opens

    @unittest.skipUnless(sys.platform == "linux" and shutil.which("strace"), "needs strace")
    def test_directory_origin_read_has_a_deadline(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = fresh(folder, (FIRST,))
            passed(s.publish(FIRST))
            log = Path(folder) / "directory-read"
            trace = ("strace", "-qq", "-f", "-P", s.head, "-o", log, "-e", "trace=read",
                     "-e", "inject=read:delay_enter=600ms",
                     BINS / "exact-bootstrap", s.app, s.origin, s.cache, "--airgapped-origin", "--", "update")
            control = command(*trace, "--check", env=s.env)
            passed(control)
            assert "(DELAYED)" in log.read_text(), log.read_text()
            before = snapshot(s.app), snapshot(s.cache)
            env = dict(s.env, EXACT_TOOLCHAIN_FETCH_TIMEOUT_MS="250")
            result = command(*trace, env=env)
            assert "toolchain.origin-timeout: head.json:" in result.stderr, "the directory read outlived its deadline"
            refused(result, "toolchain.origin-timeout")
            assert before == (snapshot(s.app), snapshot(s.cache))
            passed(s.directory_update())

    def test_check_keeps_the_verified_head(self):
        with tempfile.TemporaryDirectory() as folder:
            s, packs = fresh(folder)
            passed(s.publish(FIRST))
            passed(s.publish(SECOND))
            before = s.pin(), snapshot(s.cache)
            head = json.loads(s.head.read_bytes())
            for check in (lambda: s.update("--check"), lambda: s.bootstrap("update", "--check")):
                passed(check())
                config = json.loads(s.app_file.read_bytes())
                assert config.get("toolchainVerifiedRelease") == {
                    "sequence": 2, "head_sha256": sha(signed_message(head).encode()),
                    "signed_at": head["signed_at"],
                }, "check did not durably record the verified head"
                assert (s.pin(), snapshot(s.cache)) == before
                write(s.app_file, {"toolchain": s.pin()})
            passed(s.update("--check"))
            applied = update_result(s.update(), s.schema)
            assert applied["status"] == "updated" and s.pin() == f"sha256:{packs[SECOND]['hash']}"

    def test_old_head_has_a_distinct_check_status(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = fresh(folder, (FIRST,))
            passed(s.publish(FIRST))
            passed(s.update("--check"))
            # Give the fixture an old signed time before checking it from a fresh app.
            write(s.app_file, {"toolchain": s.pin()})
            s.sign_head(dict(json.loads(s.head.read_bytes()), signed_at=1))
            cli = s.update("--check")
            bootstrap = s.bootstrap("update", "--check")
            assert cli.returncode == bootstrap.returncode == 1, "old head check did not exit 1"
            assert json.loads(cli.stdout)["exit_code"] == 1
            assert "origin may be withholding newer releases" in bootstrap.stdout
            assert " s old" in bootstrap.stdout and "confirm" in bootstrap.stdout
            passed(s.directory_update())
            s.head.unlink()
            assert s.update("--check").returncode != 1
            assert s.bootstrap("update", "--check").returncode == 3

    @unittest.skipUnless(sys.platform == "linux" and shutil.which("strace"), "needs strace")
    def test_private_stage_at_creation(self):
        for mask in ("0002", "0000"):
            with self.subTest(umask=mask), tempfile.TemporaryDirectory() as folder:
                s, packs = fresh(folder, (FIRST,))
                passed(s.publish(FIRST))
                trace = Path(folder) / "mkdirs"
                passed(command(
                    "sh", "-c", 'umask "$1"; shift; exec "$@"', "sh", mask,
                    "strace", "-qq", "-s", "512", "-e", "trace=mkdir,mkdirat,openat", "-o", trace,
                    BINS / "exact-bootstrap", s.app, s.origin, s.cache, "--airgapped-origin", "--", "update",
                    env=s.env,
                ))
                lines = trace.read_text().splitlines()
                creates = [line.split(", ")[-1].split(")")[0] for line in lines
                           if line.startswith("mkdir") and ".stage" in line and line.endswith("= 0")]
                assert len(creates) == 3, creates
                assert creates == ["0700"] * 3, f"stage directories requested nonprivate modes: {creates}"
                writes = [line.split(", ")[-1].split(")")[0] for line in lines
                          if ".stage" in line and "O_CREAT" in line]
                assert writes == ["0600"] * 5, f"stage files requested nonprivate modes: {writes}"
                installed = s.cache / packs[FIRST]["hash"]
                assert all(p.stat().st_mode & (0o077 if p.is_dir() else 0o022) == 0
                           for p in installed.rglob("*"))

    @unittest.skipUnless(sys.platform == "linux" and shutil.which("strace"), "needs strace")
    def test_save_after_the_exchange_keeps_the_pinned_cache(self):
        with tempfile.TemporaryDirectory() as folder:
            s, packs = fresh(folder)
            root = Path(folder)
            passed(s.publish(FIRST))
            passed(s.bootstrap("update", "--core-only"))
            old = s.app_file.read_bytes()
            passed(s.publish(SECOND))
            second = packs[SECOND]["hash"]
            save = s.app / "editor-save"
            from https_test import hosted

            def uncached():
                shutil.rmtree(s.cache / second, ignore_errors=True)
                (s.cache / f"{second}.tar.gz").unlink(missing_ok=True)
                s.app_file.write_bytes(old)

            for argv in (s.bootstrap_args("update", "--core-only"), [BINS / "exact", "update", "--json"]):
                # The CLI reads a directory origin only in development, so it is served over HTTPS.
                with self.subTest(command=Path(argv[0]).name), (
                        hosted(s) if argv[0] == BINS / "exact" else contextlib.nullcontext()):
                    uncached()
                    output, trace = traced(root, argv, s.env, cwd=s.app)
                    passed(output)
                    call, count = durable_rename(trace, s.app_file, s.app)
                    write(save, dict(json.loads(s.app_file.read_bytes()), editor=True))
                    edited = save.read_bytes()
                    uncached()

                    def save_after_the_exchange():
                        deadline = time.monotonic() + 5
                        while json.loads(s.app_file.read_bytes())["toolchain"] != f"sha256:{second}":
                            assert time.monotonic() < deadline, "the stamp was never exchanged"
                            time.sleep(0.005)
                        save.replace(s.app_file)

                    output, _ = traced(root, argv, s.env, cwd=s.app, inject=f"{call}:delay_exit=1s:when={count}",
                                       during=save_after_the_exchange)
                    refused(output, "toolchain.app-saved")
                    text = output.stdout + output.stderr
                    assert "saved file .trust-stage-" in text and "pin is unchanged" not in text, text
                    if "--json" in argv:
                        finding, = json.loads(output.stdout)["findings"]
                        assert finding["lost"].startswith("Nothing was discarded: app.json and the saved file"), finding
                    assert s.app_file.read_bytes() == edited and s.pin() == f"sha256:{second}"
                    stage, = s.app.glob(".trust-stage-*")
                    assert stage.read_bytes() == old and (s.app / ".toolchain-app-exchange.json").is_file()
                    assert (s.cache / second / ".complete.json").is_file(), "a refusal after the exchange deleted the pinned core"
                    assert passed(launch(s, s.app, s.origin, s.cache, "--verify")) == "pinned fixture ran\n"
                    # The person inspects both files and clears the record.
                    stage.unlink()
                    (s.app / ".toolchain-app-exchange.json").unlink()

    @unittest.skipUnless(sys.platform == "linux" and shutil.which("strace"), "needs strace")
    def test_uncertain_restore_keeps_the_pinned_cache(self):
        with tempfile.TemporaryDirectory() as folder:
            s, packs = fresh(folder)
            root = Path(folder)
            passed(s.publish(FIRST))
            passed(s.bootstrap("update", "--core-only"))
            old = s.app_file.read_bytes()
            passed(s.publish(SECOND))
            second = packs[SECOND]["hash"]
            save = s.app / "editor-save"
            write(save, dict(json.loads(old), editor=True))
            edited = save.read_bytes()
            from https_test import hosted

            def reset():
                shutil.rmtree(s.cache / second, ignore_errors=True)
                (s.cache / f"{second}.tar.gz").unlink(missing_ok=True)
                s.app_file.write_bytes(old)
                save.write_bytes(edited)

            def displaced_at(argv, reached, *inject):
                """Runs argv, replacing app.json with the editor's save once the trace reaches a line."""
                reset()
                return traced(root, argv, s.env, cwd=s.app, inject=list(inject), calls=",newfstatat",
                              during=lambda: at_trace(root, reached, lambda: save.replace(s.app_file)))

            def kept(output, argv, failed):
                """Both files are kept and named with the error, and the entry the stamp selects stays."""
                text = output.stdout + output.stderr
                assert "toolchain.app-saved" in text, f"an error {failed} was not refused as app-saved: {text}"
                refused(output, "toolchain.app-saved")
                assert "Input/output error" in text, f"the refusal does not name the error {failed}: {text}"
                assert "saved file .trust-stage-" in text and "pin is unchanged" not in text, text
                if "--json" in argv:
                    finding, = json.loads(output.stdout)["findings"]
                    assert finding["lost"].startswith("Nothing was discarded: app.json and the saved file"), finding
                assert (s.cache / second / ".complete.json").is_file(), "an uncertain restore deleted the pinned core"

            def updated(argv):
                passed(command(*argv, cwd=s.app, env=s.env))
                assert json.loads(s.app_file.read_bytes())["editor"] and s.pin() == f"sha256:{second}"
                assert not list(s.app.glob(".trust-stage-*"))
                assert passed(launch(s, s.app, s.origin, s.cache, "--verify")) == "pinned fixture ran\n"

            for argv in (s.bootstrap_args("update", "--core-only"), [BINS / "exact", "update", "--json"]):
                # The CLI reads a directory origin only in development, so it is served over HTTPS.
                with self.subTest(command=Path(argv[0]).name), (
                        hosted(s) if argv[0] == BINS / "exact" else contextlib.nullcontext()):
                    reset()
                    output, trace = traced(root, argv, s.env, cwd=s.app)
                    passed(output)
                    call, count = durable_rename(trace, s.app_file, s.app)

                    def entered(line):
                        return names_rename(line, s.app_file) and " = " not in line

                    # The save the exchange displaced is put back and, once that is durable, the new entry goes.
                    output, trace = displaced_at(argv, entered, f"{call}:delay_enter=1s:when={count}")
                    refused(output, "toolchain.app-changed")
                    assert s.app_file.read_bytes() == edited, "the displaced save was not put back"
                    assert not (s.cache / second).exists() and not list(s.app.glob(".trust-stage-*"))
                    exchange, restore = [i for i, line in enumerate(trace) if names_rename(line, s.app_file)]
                    syncs = [line for line in trace if line.startswith("fsync(")]
                    restored = sum(line.startswith("fsync(") for line in trace[:restore]) + 1
                    assert f"<{s.app}>" in syncs[restored - 1], syncs
                    # The last stat before the exchange reads app.json, and the restore is the next exchange.
                    statted = max(i for i, line in enumerate(trace[:exchange]) if line.startswith("newfstatat("))
                    assert '"app.json"' in trace[statted], trace[statted - 2:exchange + 1]
                    stats = sum(line.startswith("newfstatat(") for line in trace[:statted + 1])
                    restores = sum(line.startswith(f"{call}(") for line in trace[:restore + 1])
                    assert restores == count + 1, trace[exchange:restore + 1]

                    # An error syncing the restore leaves either file as app.json after a loss.
                    output, trace = displaced_at(argv, entered, f"{call}:delay_enter=1s:when={count}",
                                                 f"fsync:error=EIO:when={restored}")
                    kept(output, argv, "syncing the restore")
                    assert any(f"<{s.app}>" in line and "(INJECTED)" in line for line in trace), trace
                    assert s.app_file.read_bytes() == edited, "the displaced save was not put back"
                    updated(argv)

                    # An error putting the save back leaves the stamp as app.json, and the save beside it.
                    output, trace = displaced_at(
                        argv, lambda line: line.startswith("newfstatat(") and "(DELAYED)" in line,
                        f"newfstatat:delay_exit=1s:when={stats}", f"{call}:error=EIO:when={restores}")
                    kept(output, argv, "putting the save back")
                    assert any(names_rename(line, s.app_file) and "(INJECTED)" in line for line in trace), trace
                    assert s.pin() == f"sha256:{second}" and s.app_file.read_bytes() != edited
                    stage, = s.app.glob(".trust-stage-*")
                    assert stage.read_bytes() == edited and (s.app / ".toolchain-app-exchange.json").is_file()
                    # A later run reconciles the pair as an editor's save: it is put back and the stamp goes.
                    refused(command(*argv, cwd=s.app, env=s.env), "toolchain.app-changed")
                    assert s.app_file.read_bytes() == edited and not list(s.app.glob(".trust-stage-*"))
                    assert not (s.app / ".toolchain-app-exchange.json").exists()
                    updated(argv)

    @unittest.skipUnless(sys.platform == "linux" and shutil.which("strace"), "needs strace")
    def test_workspace_moved_before_its_lock_is_refused(self):
        with tempfile.TemporaryDirectory() as folder:
            s, _ = fresh(folder)
            root = Path(folder)
            passed(s.publish(FIRST))
            original = s.app_file.read_bytes()
            argv = s.bootstrap_args("update", "--core-only")

            def app_open(line):
                return line.startswith(("open(", "openat(")) and f'"{s.app}"' in line and "O_DIRECTORY" in line

            output, trace = traced(root, argv, s.env, calls=",open,openat", strings=4096)
            passed(output)
            index = next(i for i, line in enumerate(trace) if app_open(line))
            call = trace[index].split("(", 1)[0]
            opened = sum(line.startswith(f"{call}(") for line in trace[:index + 1])
            s.app_file.write_bytes(original)

            # A workspace whose exchange record any reconciliation would retire.
            replacement = root / "replacement"
            replacement.mkdir()
            (replacement / "app.json").write_bytes(original)
            stage = replacement / (".trust-stage-" + "ab" * 16)
            stage.write_bytes(b"{}\n")

            def recorded(path):
                meta = path.stat()
                return {"identity": [meta.st_dev, meta.st_ino], "mode": meta.st_mode,
                        "bytes": meta.st_size, "sha256": sha(path.read_bytes())}

            write(replacement / ".toolchain-app-exchange.json", {
                "stage": stage.name, "stamp": recorded(stage),
                "original": recorded(replacement / "app.json"), "checkpoint": None,
            })
            parked = root / "parked"
            before = snapshot(replacement), snapshot(s.app)

            def move():
                s.app.rename(parked)
                replacement.rename(s.app)

            output, _ = traced(root, argv, s.env, calls=",open,openat", strings=4096,
                               inject=f"{call}:delay_enter=1s:when={opened}",
                               during=lambda: at_trace(root, lambda line: app_open(line) and " = " not in line, move))
            refused_naming(output, "toolchain.directory-changed", "was replaced while it ran")
            assert snapshot(s.app) == before[0], "the update reconciled or wrote in another workspace"
            assert snapshot(parked) == before[1]

    @unittest.skipUnless(sys.platform == "linux" and shutil.which("strace"), "needs strace")
    def test_cleanup_after_the_commit_names_the_pin(self):
        with tempfile.TemporaryDirectory() as folder:
            s, packs = fresh(folder)
            root = Path(folder)
            passed(s.publish(FIRST))
            passed(s.bootstrap("update", "--core-only"))
            old = s.app_file.read_bytes()
            passed(s.publish(SECOND))
            second = packs[SECOND]["hash"]
            from https_test import hosted

            for argv in (s.bootstrap_args("update", "--core-only"), [BINS / "exact", "update", "--json"]):
                # The CLI reads a directory origin only in development, so it is served over HTTPS.
                with self.subTest(command=Path(argv[0]).name), (
                        hosted(s) if argv[0] == BINS / "exact" else contextlib.nullcontext()):
                    def stage_unlink(line):
                        return line.startswith("unlinkat(") and ".trust-stage-" in line and line.endswith("= 0")

                    def uncached():
                        shutil.rmtree(s.cache / second, ignore_errors=True)
                        (s.cache / f"{second}.tar.gz").unlink(missing_ok=True)
                        s.app_file.write_bytes(old)

                    uncached()
                    output, trace = traced(root, argv, s.env, cwd=s.app, calls=",unlinkat")
                    passed(output)
                    index = next(i for i, line in enumerate(trace) if stage_unlink(line))
                    count = sum(line.startswith("unlinkat(") for line in trace[:index + 1])
                    uncached()
                    output, _ = traced(root, argv, s.env, cwd=s.app, calls=",unlinkat",
                                       inject=f"unlinkat:error=EIO:when={count}")
                    refused(output, "toolchain.app-cleanup-pending")
                    text = output.stdout + output.stderr
                    assert f"pinning sha256:{second}" in text and "pin is unchanged" not in text, text
                    if "--json" in argv:
                        finding, = json.loads(output.stdout)["findings"]
                        assert finding["lost"].startswith("Nothing: app.json holds the pin named above"), finding
                    assert s.pin() == f"sha256:{second}"
                    stage, = s.app.glob(".trust-stage-*")
                    assert stage.read_bytes() == old
                    assert (s.app / ".toolchain-app-exchange.json").is_file()
                    assert (s.cache / second / ".complete.json").is_file()
                    passed(command(*argv, cwd=s.app, env=s.env))
                    assert not list(s.app.glob(".trust-stage-*"))
                    assert not (s.app / ".toolchain-app-exchange.json").exists()
                    assert passed(launch(s, s.app, s.origin, s.cache, "--verify")) == "pinned fixture ran\n"

def lock_marker(pending, marker):
    captured = bytearray()
    deadline = time.monotonic() + 10
    fd = pending.stderr.fileno()
    while select([fd], [], [], max(0, deadline - time.monotonic()))[0]:
        data = os.read(fd, 1)
        if not data:
            break
        captured.extend(data)
        if data == b"\n" and captured.splitlines()[-1].startswith(marker.encode()):
            return captured.decode()
    raise AssertionError("no pre-lock stage was reached")


def stream_failures(result, codes):
    """What the selected stream did not do: run as one test, unskipped, meeting each family."""
    failures = []
    if result.testsRun != 1 or result.skipped:
        failures.append(f"the stream ran {result.testsRun} tests and skipped {len(result.skipped)}")
    return failures + [f"the stream met no {code} refusal" for code in STREAM_REFUSALS if code not in codes]


class Selection(unittest.TestCase):
    def test_stream_selection_refuses_a_missing_run_or_family(self):
        ran = unittest.TestResult()
        ran.testsRun = 1
        assert stream_failures(ran, STREAM_REFUSALS) == []
        assert stream_failures(unittest.TestResult(), STREAM_REFUSALS) == ["the stream ran 0 tests and skipped 0"]
        ran.skipped.append((self, "seeded"))
        assert stream_failures(ran, STREAM_REFUSALS) == ["the stream ran 1 tests and skipped 1"]
        ran.skipped.clear()
        for code in STREAM_REFUSALS:
            met = [other for other in STREAM_REFUSALS if other != code]
            assert stream_failures(ran, met) == [f"the stream met no {code} refusal"]


def check_kept_pin_and_files(before, after):
    before, after = before.copy(), after.copy()
    old_mode, old_bytes = before.pop("app.json")
    new_mode, new_bytes = after.pop("app.json")
    assert before == after and old_mode == new_mode
    old, new = json.loads(old_bytes), json.loads(new_bytes)
    old.pop("toolchainVerifiedRelease", None)
    new.pop("toolchainVerifiedRelease", None)
    assert old == new


def cache_digest(root):
    digest = hashlib.sha256()
    if root.exists() or root.is_symlink():
        for path in (root, *sorted(root.rglob("*"))):
            mode = path.lstat().st_mode
            data = os.fsencode(os.readlink(path)) if stat.S_ISLNK(mode) else (
                path.read_bytes() if stat.S_ISREG(mode) else b"")
            digest.update(json.dumps([str(path.relative_to(root)), mode, len(data)]).encode() + b"\x00")
            digest.update(data)
    return digest.hexdigest()
