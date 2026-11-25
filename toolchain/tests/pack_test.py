"""The local origin keeps complete records and every part they still reference."""
import hashlib
import importlib.util
import json
import os
import shutil
import subprocess
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.dont_write_bytecode = True

spec = importlib.util.spec_from_file_location("pack", Path(__file__).parents[1] / "pack.py")
pack = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pack)

class PackHost(unittest.TestCase):
    def test_seeded_unsupported_host_is_named(self):
        with patch.object(pack.platform, "system", return_value="Darwin"), patch.object(
                pack.platform, "machine", return_value="x86_64"):
            with self.assertRaisesRegex(SystemExit, "toolchain.unsupported-host: .*Darwin x86_64"):
                pack.build_targets()

    def test_products_are_where_cargo_writes_them(self):
        root = Path("checkout")
        executable, launcher = pack.build_products(root, "core-triple", "bootstrap-triple")
        self.assertEqual(executable.relative_to(root).parts, ("target", "core-triple", "release", "exact"))
        self.assertEqual(launcher.relative_to(root).parts, ("target", "bootstrap-triple", "release", "exact-bootstrap"))

    def test_builds_ignore_inherited_cross_targets(self):
        class StopAfterCopies(Exception):
            pass
        mac = "aarch64-apple-darwin"
        thin_arm = "cffaedfe0c000001" + "00" * 24
        thin_x86 = "cffaedfe07000001" + "00" * 24
        fat_x86 = "01000007" + "00" * 16
        fat_arm = "0100000c" + "00" * 16
        for system, machine, core, bootstrap, header, arm in (
                ("Darwin", "arm64", mac, mac, thin_arm, True),
                ("Darwin", "arm64", mac, mac, "cafebabe00000002" + fat_x86 + fat_arm, True),
                ("Darwin", "arm64", mac, mac, thin_x86, False),
                ("Darwin", "arm64", mac, mac, "cafebabe00000001" + fat_x86, False),
                ("Linux", "x86_64", "x86_64-unknown-linux-gnu", "x86_64-unknown-linux-musl", "", True)):
            with self.subTest(system=system, header=header), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                for name in ("apps/hello", "apps/notes", "origin", "cli"):
                    (root / name).mkdir(parents=True)
                (root / "cli/REFERENCE.md").touch()
                bun = root / "bun"
                bun.write_bytes(bytes.fromhex(header))
                for target in ("", core, bootstrap):
                    for product in pack.build_products(root, target, target):
                        product.parent.mkdir(parents=True, exist_ok=True)
                        product.write_text(target)
                with patch.dict(os.environ, {"CARGO_BUILD_TARGET": "x", "CROSS_COMPILE": "prefix-"}), \
                        patch.object(pack.platform, "system", return_value=system), \
                        patch.object(pack.platform, "machine", return_value=machine), \
                        patch.object(pack, "ROOT", root), patch.object(pack, "clean"), \
                        patch.object(pack, "command", return_value="a" * 40), patch.object(pack, "copy_browser"), \
                        patch.object(pack.shutil, "which", return_value=bun), \
                        patch.object(pack.subprocess, "run") as run, \
                        patch.object(pack.subprocess, "check_output", side_effect=StopAfterCopies), \
                        patch.object(pack.shutil, "copyfile", wraps=pack.shutil.copyfile) as copy:
                    if not arm:
                        with self.assertRaisesRegex(SystemExit, "toolchain.bun-target: .*[/]bun.*arm64"):
                            pack.pack(root / "origin")
                        self.assertFalse((root / "origin/exact-bootstrap").exists())
                        continue
                    with self.assertRaises(StopAfterCopies):
                        pack.pack(root / "origin")
                self.assertEqual(run.call_count, 2)
                for built, target, binary in zip(run.call_args_list, (core, bootstrap), ("exact", "exact-bootstrap")):
                    words = built.args[0]
                    for flag, value in (("--target", target), ("--bin", binary), ("--profile", "release"),
                                        ("--target-dir", str(root / "target"))):
                        self.assertEqual(words[words.index(flag) + 1], value)
                    for name in ("CARGO_BUILD_TARGET", "CROSS_COMPILE"):
                        self.assertNotIn(name, built.kwargs["env"])
                executable, launcher = pack.build_products(root, core, bootstrap)
                copy.assert_any_call(executable, root / "target/toolchain-stage/core/bin/exact")
                copy.assert_any_call(launcher, root / "origin/exact-bootstrap")

class Retention(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="origin-", dir=Path.home())
        self.origin = Path(self.tmp.name) / "pack"
        (self.origin / "commits").mkdir(parents=True)
    def tearDown(self):
        self.tmp.cleanup()
    def blob(self, data):
        digest = hashlib.sha256(data.encode()).hexdigest()
        (self.origin / (digest + ".tar.gz")).write_text(data)
        return digest
    def record(self, letter, sequence, shared):
        commit = letter * 40
        digest = self.blob("core-" + letter)
        record = dict(commit=commit, hash=digest, packed_sequence=sequence, target="x86_64-unknown-linux-gnu",
                      parts={"javascript": {"hash": shared}})
        (self.origin / "commits" / (commit + ".json")).write_text(json.dumps(record))
        return record
    def test_foreign_target_leaves_the_origin_unchanged(self):
        row = self.record("a", 1, self.blob("runtime"))
        (self.origin / "pack.json").write_text(json.dumps(row))
        (self.origin / "exact-bootstrap").write_bytes(b"Linux bootstrap")
        (self.origin / ".pack.lock").write_bytes(b"lock")
        root = Path(self.tmp.name) / "checkout"
        mac = "aarch64-apple-darwin"
        for path in (*pack.build_products(root, mac, mac), root / "cli/REFERENCE.md",
                     root / "apps/hello/app.json", root / "apps/notes/app.json", root / "bun"):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"Mac fixture")
        def snapshot():
            return {p.relative_to(self.origin): p.read_bytes() for p in self.origin.rglob("*") if p.is_file()}
        before = snapshot()
        def command(*args):
            return {("git", "rev-parse", "HEAD"): row["commit"], ("git", "ls-files"): "",
                    ("git", "status", "--porcelain"): "",
                    ("target",): mac}[args[-1:] if args[-1] == "target" else args]
        try:
            with patch.object(sys, "argv", ["pack.py", str(self.origin)]), patch.object(pack, "command", command), \
                    patch.object(pack, "build_targets", return_value=(mac, mac)), \
                    patch.object(pack.subprocess, "run"), patch.object(pack, "ROOT", root), \
                    patch.object(pack, "copy_browser"), patch.object(pack.shutil, "which", return_value=root / "bun"), \
                    patch.object(pack.subprocess, "check_output", side_effect=AssertionError("archive write attempted")):
                with self.assertRaisesRegex(SystemExit, "x86_64-unknown-linux-gnu.*aarch64-apple-darwin.*separate origin"):
                    pack.main()
        finally:
            self.assertEqual(before, snapshot())
    def test_last_two_records_keep_their_shared_part(self):
        shared = self.blob("shared-runtime")
        rows = [self.record(c, i, shared) for i, c in enumerate("abc", 1)]
        pack.retain(self.origin, 2)
        self.assertEqual({p.stem for p in (self.origin / "commits").glob("*.json")}, {"b" * 40, "c" * 40})
        self.assertEqual({p.name for p in self.origin.glob("*.tar.gz")}, {x + ".tar.gz" for x in [shared, rows[1]["hash"], rows[2]["hash"]]})
        pack.retain(self.origin, 5)
        self.assertTrue((self.origin / (shared + ".tar.gz")).is_file())
    def test_seeded_missing_part_refuses_before_any_deletion(self):
        shared = self.blob("runtime")
        self.record("a", 1, shared)
        self.record("b", 2, shared)
        (self.origin / (shared + ".tar.gz")).unlink()
        before = {p.name for p in self.origin.iterdir()}
        with self.assertRaisesRegex(SystemExit, "record-invalid"):
            pack.retain(self.origin, 1)
        self.assertEqual(before, {p.name for p in self.origin.iterdir()})
    def test_seeded_invalid_record_is_not_silently_discarded(self):
        (self.origin / "commits/broken.json").write_text("{}")
        with self.assertRaisesRegex(SystemExit, "record-invalid"):
            pack.retain(self.origin, 3)
    def test_seeded_nonpositive_retention_is_refused(self):
        for keep in [0, -1]:
            with self.assertRaisesRegex(SystemExit, "retention-invalid"):
                pack.retain(self.origin, keep)

class ReadingCounts(unittest.TestCase):
    def setUp(self):
        spec = importlib.util.spec_from_file_location("reading", Path(__file__).parents[1] / "reading.py")
        self.reading = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.reading)

    @unittest.skipUnless(sys.platform == "linux", "requires the Linux reading")
    def test_linux_probe_reaches_pin_validation(self):
        result = subprocess.run([sys.executable, self.reading.__file__, ".", "invalid", "--probe"],
                                capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, 1)
        self.assertIn("toolchain.pin-invalid:", result.stderr)

    def test_seeded_refused_or_missing_runs_never_qualify(self):
        reading = self.reading
        self.assertEqual(reading.REPEATS, 15)
        good = {mode: 15 for mode in reading.MODES}
        self.assertTrue(reading.counts_qualify(good))
        for mode in reading.MODES:
            for count in [0, 1, 14]:
                seed = dict(good, **{mode: count})
                self.assertFalse(reading.counts_qualify(seed))
            seed = dict(good)
            del seed[mode]
            self.assertFalse(reading.counts_qualify(seed))

    def test_full_hello_fails_when_the_seeded_bar_is_missed(self):
        output = {"stage_failures": {}, "summary": {"browser_cold": {
            "through_show": {"p50_s": 1}, "through_close": {"p50_s": 61}, "total": {"p50_s": 61},
        }}}
        self.reading.reading_verdict(output, True, full_hello=True)
        self.assertTrue(output["reading_passed"], "the bar ends before close")
        with patch.object(self.reading, "WEB_BAR_SECONDS", 0):
            self.reading.reading_verdict(output, True, full_hello=True)
            self.assertFalse(output["web_60s_bar"])
            self.assertFalse(output["reading_passed"])
            self.reading.reading_verdict(output, True, full_hello=False)
            self.assertTrue(output["reading_passed"])

    def test_seeded_missing_verification_fact_refuses_the_row(self):
        def row(facts, expected=None):
            stdout = json.dumps({"verdict": "pass", "result": {"claims": [
                {"fact": fact, "verdict": "held"} for fact in facts]}})
            results = {"verify": {"exit": 0, "stdout": stdout, "stderr": ""}}
            self.reading.public_results(results, expected)
            return results["verify"]

        first = row(["A", "B"])
        self.assertTrue(first["matches"])
        expected = set(first["claims"]["held"])
        self.assertTrue(row(["B", "A"], expected)["matches"])
        seed = row(["A"], expected)
        self.assertFalse(seed["matches"])
        self.assertEqual(seed["missing_facts"], ["B"])
        self.assertFalse(row(["A", "C"], expected)["matches"])

@unittest.skipUnless(sys.platform == "darwin", "requires the macOS sandbox")
class MacIsolation(unittest.TestCase):
    def test_seeded_bootstrap_change_is_refused_before_any_row(self):
        spec = importlib.util.spec_from_file_location("reading", Path(__file__).parents[1] / "reading.py")
        reading = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(reading)
        with tempfile.TemporaryDirectory() as tmp:
            origin = Path(tmp)
            chrome = origin / "Chrome.app/Contents/MacOS/Chrome"
            chrome.parent.mkdir(parents=True)
            chrome.touch()
            chrome.parents[1].joinpath("Info.plist").write_bytes(
                reading.plistlib.dumps({"CFBundleShortVersionString": "fixture"}))
            bootstrap = b"packed bootstrap"
            (origin / "pack.json").write_text(json.dumps({
                "hash": "b" * 64, "bootstrap_sha256": hashlib.sha256(bootstrap).hexdigest(),
                "commit": "c" * 40, "target": "aarch64-apple-darwin",
            }))
            (origin / "exact-bootstrap").write_bytes(bootstrap + b"!")
            with patch.object(sys, "argv", ["reading.py", str(origin), "packed", "--probe"]), \
                    patch.dict(os.environ, {"CHROME": str(chrome)}), \
                    patch.object(reading, "mac_load", return_value=(0, 0)):
                with self.assertRaisesRegex(SystemExit, "toolchain.bootstrap-mismatch: .*exact-bootstrap"):
                    reading.main()

    def test_reading_refuses_an_old_pack_before_using_the_current_bootstrap(self):
        with tempfile.TemporaryDirectory() as tmp:
            origin = Path(tmp)
            (origin / "commits").mkdir()
            (origin / "pack.json").write_text(json.dumps({"hash": "b" * 64}))
            (origin / "commits" / ("c" * 40 + ".json")).write_text(json.dumps({"hash": "a" * 64}))
            result = subprocess.run([sys.executable, pack.ROOT / "toolchain/reading.py", origin, "a" * 64, "--probe"],
                                    env=dict(os.environ, CHROME=str(origin / "missing")), capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("the origin's bootstrap belongs to its current pack", result.stderr)

    def test_seeded_compiler_execution_refuses_the_reading(self):
        spec = importlib.util.spec_from_file_location("reading", Path(__file__).parents[1] / "reading.py")
        reading = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(reading)
        compiler = Path(subprocess.check_output(["xcrun", "--find", "clang"], text=True).strip()).resolve()
        with tempfile.TemporaryDirectory(dir="/private/tmp") as tmp:
            root = Path(tmp)
            home = root / "home"
            home.mkdir()
            env = {"HOME": str(home), "PATH": str(root), "TMPDIR": str(root)}
            clean = reading.mac_sandbox(root, ["/bin/cat"])
            reading.canaries(env, clean)
            checked = reading.compiler_canary(clean, env)
            ps = subprocess.check_output([*clean, "/bin/ps", "-p", str(os.getpid()), "-o", "pid="], env=env)
            self.assertEqual(int(ps), os.getpid())
            seeded = reading.mac_sandbox(root, ["/bin/cat", compiler])
            with self.assertRaisesRegex(RuntimeError, "compiler executed"):
                reading.compiler_canary(seeded, env)
            independent = root / "clang"
            shutil.copyfile("/usr/bin/true", independent)
            independent.chmod(0o755)
            seeded = reading.mac_sandbox(root, ["/bin/cat", independent])
            with patch.dict(os.environ, {"PATH": str(root) + os.pathsep + os.environ["PATH"]}):
                with self.assertRaisesRegex(RuntimeError, "compiler executed .*[/]clang"):
                    reading.compiler_canary(seeded, env)
            self.assertGreaterEqual(checked, 2)

class RuntimeInputs(unittest.TestCase):
    def test_real_import_and_missing_wire_table_seed(self):
        import subprocess
        with tempfile.TemporaryDirectory(prefix="browser-", dir=Path.home()) as tmp:
            target = Path(tmp)
            tracked = set(subprocess.check_output(["git", "ls-files"], cwd=pack.ROOT, text=True).splitlines())
            pack.copy_browser(pack.ROOT, target, tracked)
            module = (target / "tools/browser/launch.mjs").as_uri()
            args = ["bun", "-e", "await import(" + json.dumps(module) + ");process.stdout.write('ready')"]
            valid = subprocess.run(args, capture_output=True, text=True)
            self.assertEqual(valid.returncode, 0, valid.stderr)
            self.assertEqual(valid.stdout, "ready")
            wire = target / "plan/tables/format.json"
            wire.unlink()
            seed = subprocess.run(args, capture_output=True, text=True)
            self.assertNotEqual(seed.returncode, 0)
            self.assertIn("format.json", seed.stderr)

if __name__ == "__main__":
    unittest.main()
