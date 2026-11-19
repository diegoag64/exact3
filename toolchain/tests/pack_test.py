"""The local origin keeps complete records and every part they still reference."""
import hashlib
import importlib.util
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True

spec = importlib.util.spec_from_file_location("pack", Path(__file__).parents[1] / "pack.py")
pack = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pack)

class Retention(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="origin-", dir=Path.home())
        self.origin = Path(self.tmp.name)
        (self.origin / "commits").mkdir()
    def tearDown(self):
        self.tmp.cleanup()
    def blob(self, data):
        digest = hashlib.sha256(data.encode()).hexdigest()
        (self.origin / (digest + ".tar.gz")).write_text(data)
        return digest
    def record(self, letter, sequence, shared):
        commit = letter * 40
        digest = self.blob("core-" + letter)
        record = dict(commit=commit, hash=digest, packed_sequence=sequence,
                      parts={"javascript": {"hash": shared}})
        (self.origin / "commits" / (commit + ".json")).write_text(json.dumps(record))
        return record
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
    def test_seeded_refused_or_missing_runs_never_qualify(self):
        spec = importlib.util.spec_from_file_location("reading", Path(__file__).parents[1] / "reading.py")
        reading = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(reading)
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
