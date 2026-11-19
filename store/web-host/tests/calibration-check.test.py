"""Seed the same rules the hourly reading applies to real strace calls."""

from dataclasses import replace
import unittest

from calibration_check import Entry, Write, failures
from calibration_trace import Call, Operation


PATH = "profile/Default/File System/000/t/00/00000002"
PARENT = PATH.rsplit("/", 1)[0]


def call(enter, exit, name, path, result=0, args=""):
    return Call(enter, exit, name, (path,), result, args)


def fixture():
    entry = Entry(
        2, PATH, call(3, 4, "openat", PATH, 8),
        (call(7, 8, "write", "profile/Default/File System/000/t/Paths/000003.log", 16),),
    )
    writes = [Write(21, 22, PATH, 4096, 4096), Write(23, 24, PATH, 8192, 1536)]
    operations = [
        Operation("commit", "write", 2, 20, 25, (4096, 5632), 0),
        Operation("commit", "flush", 2, 30, 36, (), 0),
    ]
    calls = [
        call(9, 10, "fdatasync", entry.index_writes[0].paths[-1]),
        call(11, 12, "fsync", PARENT),
        call(31, 33, "fdatasync", PATH),
    ]
    return operations, {2: entry}, writes, calls


class CalibrationSeeds(unittest.TestCase):
    def test_control(self):
        self.assertEqual(failures(*fixture()), [])

    def test_late_and_wrong_file_sync(self):
        ops, entries, writes, calls = fixture()
        for sync in [replace(calls[-1], exit=37), replace(calls[-1], paths=(PATH + "-other",))]:
            with self.subTest(sync=sync):
                self.assertIn("flush 2 has no completed file sync", failures(ops, entries, writes, calls[:-1] + [sync]))

    def test_queued_write(self):
        ops, entries, writes, calls = fixture()
        self.assertIn("write 2 was unissued at flush",
                      failures(ops, entries, writes[:-1] + [replace(writes[-1], exit=34)], calls))
        self.assertIn("write 2 was unissued at flush", failures(ops, entries, writes[:-1], calls))

    def test_tear_seam(self):
        ops, entries, _, calls = fixture()
        for split in [4144, 4608]:
            with self.subTest(split=split):
                pieces = [Write(21, 22, PATH, 4096, split - 4096), Write(23, 24, PATH, split, 9728 - split)]
                self.assertIn(f"write 2 split inside a 4096-byte unit at {split}",
                              failures(ops, entries, pieces, calls))

    def test_name_made_after_the_first_open(self):
        ops, entries, writes, calls = fixture()
        for name in ["create", "remove"]:
            late = Operation("commit", name, 5, 26, 27, (), 0)
            self.assertEqual(failures(ops + [late], entries, writes, calls),
                             [f"{name} of file 5 in commit, after the first open"])
            self.assertEqual(failures(ops + [replace(late, request="first-open")], entries, writes, calls), [])

    def test_name_needs_both_layers(self):
        ops, entries, writes, calls = fixture()
        self.assertIn("name 2 lacks a backing-directory sync", failures(ops, entries, writes, calls[::2]))
        self.assertIn("name 2 lacks a name-index sync", failures(ops, entries, writes, calls[1:]))
        self.assertIn("name 2 lacks a backing-directory sync",
                      failures(ops, entries, writes, [calls[0], replace(calls[1], enter=2), calls[2]]))


if __name__ == "__main__":
    unittest.main(verbosity=2)
