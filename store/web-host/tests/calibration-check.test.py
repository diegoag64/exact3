"""Seed the same rules the hourly reading applies to real strace calls."""

import contextlib
from dataclasses import replace
import io
import unittest

from calibration_check import Entry, Write, failures, hourly, names
from calibration_crash import rewrite
from calibration_trace import OWN, Call, Operation, backing_files, pair


PATH = "profile/Default/File System/000/t/00/00000002"
PARENT = PATH.rsplit("/", 1)[0]


def call(enter, exit, name, path, result=0, args="", thread="files"):
    # An open names its file by path. Every other call here is made on a descriptor.
    return Call(enter, exit, name, (path,), result, args, thread, "" if name == "openat" else path)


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


    def test_the_names_made_follow_the_pool(self):
        entry = fixture()[1][2]
        made = {file: entry for file in range(14)}
        self.assertEqual(names(made, 12), [])
        # A page or a pool that keeps another count: ten names for a pool of twelve.
        self.assertEqual(names({file: entry for file in range(10)}, 12),
                         ["10 names were made for the two slots and a pool of 12"])
        self.assertEqual(names(made, 8), ["14 names were made for the two slots and a pool of 8"])


class NamesMadeTogether(unittest.TestCase):
    OTHER = PATH[:-1] + "3"
    # The worker asks for 2 and then 3, and the browser makes the backing file of 3 first.
    EVENTS = [
        ["request", "first-open"], ["begin", "create", 2], ["begin", "create", 3],
        ["end", "create", 3, 0], ["end", "create", 2, 0],
        ["begin", "len", 2, None, None], ["end", "len", 2, 0],
        ["begin", "len", 3, None, None], ["end", "len", 3, 0], ["posted"], ["reply", "first-open", True],
        ["request", "close-recovered"], ["posted"], ["reply", "close-recovered", True],
    ]

    def read(self, events):
        return pair([call(10 * i, 10 * i + 1, "write", "markers") for i in range(len(events))], events)

    def calls(self):
        excl = "AT_FDCWD, O_RDONLY|O_CREAT|O_EXCL, 0600"
        return [call(22, 23, "openat", self.OTHER, 8, excl, "browser"), call(24, 25, "openat", PATH, 9, excl, "browser"),
                call(52, 53, "fstat", PATH), call(72, 73, "fstat", self.OTHER)]

    def test_overlapping_creates_are_paired_by_file_identity(self):
        operations, replies = self.read(self.EVENTS)
        self.assertEqual([(op.name, op.file, op.start, op.stop) for op in operations[:2]],
                         [("create", 3, 21, 30), ("create", 2, 11, 40)])
        self.assertEqual(list(replies), ["first-open", "close-recovered"])
        files = backing_files(self.calls(), operations)
        self.assertEqual({file: opening.paths for file, opening in files.items()}, {2: (PATH,), 3: (self.OTHER,)})

    def test_the_browsers_own_call_inside_a_file_call_pairs_nothing(self):
        operations, _ = self.read(self.EVENTS)
        opened, other, length, last = self.calls()
        # Inside the length of 2, on the backing file of 3: another thread's sync and its
        # length on that file's descriptor, and a lookup of the file by its path.
        for foreign in [
            [call(54, 55, "fdatasync", self.OTHER, thread="browser")],
            [call(51, 52, "fstat", self.OTHER, thread="browser"), call(54, 55, "fstat", self.OTHER, thread="browser")],
            [replace(call(54, 55, "stat", self.OTHER, thread="browser"), descriptor="")],
            [replace(call(54, 55, "stat", self.OTHER), descriptor="")],
        ]:
            with self.subTest(foreign=foreign):
                files = backing_files([opened, other, length, *foreign, last], operations)
                self.assertEqual({file: opening.paths for file, opening in files.items()},
                                 {2: (PATH,), 3: (self.OTHER,)})
        # The same sync made by the thread of the file calls is a file call's own: 2 then reaches two files.
        with self.assertRaisesRegex(ValueError, "cannot pair numbered create 3 with one backing file: .* shared with files .2."):
            backing_files([opened, other, length, call(54, 55, "fdatasync", self.OTHER), last], operations)

    def test_file_calls_by_two_threads_of_a_pool_are_paired(self):
        operations, _ = self.read(self.EVENTS)
        opened, other, length, last = self.calls()
        files = backing_files([opened, other, length, replace(last, thread="second")], operations)
        self.assertEqual({file: opening.paths for file, opening in files.items()}, {2: (PATH,), 3: (self.OTHER,)})

    def test_file_calls_no_thread_makes_alone_are_refused(self):
        operations, _ = self.read(self.EVENTS)
        opened, other, length, last = self.calls()
        for calls in [
            [opened, other, length, replace(length, thread="second"), last,
             replace(last, thread="second")],                                 # two threads inside every file call
            [opened, other, replace(length, descriptor=""), replace(last, descriptor="")],  # no call on a descriptor
        ]:
            with self.subTest(calls=calls), self.assertRaisesRegex(ValueError, r"its file calls reach \[\]"):
                backing_files(calls, operations)

    def test_a_file_call_after_a_reply_is_the_workers_own(self):
        events = self.EVENTS
        own = [["begin", "len", 2, None, None], ["end", "len", 2, 0]]
        # The worker's call after it posted, before and after the page marked the reply and
        # around the next request's marker, which the page makes while the worker works.
        # A call still under way at the next request's marker is counted with that request.
        for at, split, label in [(10, 2, OWN), (11, 2, OWN), (11, 1, "close-recovered")]:
            late = events[:at] + own[:split] + events[at:at + 1] + own[split:] + events[at + 1:]
            operations, replies = self.read(late)
            self.assertEqual([op.request for op in operations], ["first-open"] * 4 + [label])
            self.assertEqual(list(replies), ["first-open", "close-recovered"])

    def test_markers_out_of_shape_are_refused(self):
        events = self.EVENTS
        for wrong in [
            events[:9] + events[10:],                          # a reply the worker never posted
            events[:10] + [events[9]] + events[10:],           # a reply posted twice
            events + [["begin", "len", 2, None, None]],        # a file call that never ended
            events[:2] + [events[1]] + events[2:],            # a name begun twice
            events[:3] + [events[5]] + events[3:5] + events[6:],  # a file call while a name is being made
            events[:6] + [events[7], events[6]] + events[8:],  # a file call inside a file call
            events[:4] + events[5:],                           # a name still being made at the reply
        ]:
            with self.subTest(wrong=wrong), self.assertRaises(ValueError):
                self.read(wrong)

    def test_an_ambiguous_backing_file_is_refused(self):
        operations, _ = self.read(self.EVENTS)
        opened, other, length, last = self.calls()
        for calls in [
            [opened, other, length, call(72, 73, "fstat", PATH)],         # two names reach one file
            [opened, other, length, call(54, 55, "fstat", self.OTHER), last],  # one name reaches two
            [opened, other, length],                                      # a name no file call reaches
            [opened, replace(other, enter=56, exit=57), length, last],    # a file made after its first file call
            [opened, other, replace(other, enter=26, exit=27), length, last],  # a file made twice
        ]:
            with self.subTest(calls=calls), self.assertRaises(ValueError):
                backing_files(calls, operations)


class ReplaySteps(unittest.TestCase):
    STEPS = [
        [("flush", 2), ("write", 3), ("flush", 3), ("write", 0), ("flush", 0)],
        [("write", 4)], [], [("write", 4)], [("write", 4)], [("flush", 4)],
        [("write", 1), ("flush", 1)], [], [("truncate", 2), ("flush", 2)],
    ]

    def named(self, steps):
        labels = [f"maintain-{i + 1}" for i in range(len(steps))]
        ops = [Operation(label, name, file, 0, 0, (), 0) for label, step in zip(labels, steps) for name, file in step]
        return rewrite(ops, dict.fromkeys(["first-open", *labels], 0))

    def test_steps_are_named_by_what_they_did(self):
        self.assertEqual(self.named(self.STEPS), {
            "early": "maintain-4", "middle": "maintain-4", "flushed": "maintain-6",
            "published": "maintain-7", "reclaimed": "maintain-9",
        })

    def test_another_shape_of_maintenance_is_refused(self):
        for gone in [5, 6, 8]:
            with self.subTest(gone=gone), self.assertRaises(ValueError):
                self.named(self.STEPS[:gone] + [[]] + self.STEPS[gone + 1:])
        with self.assertRaises(ValueError):
            self.named(self.STEPS + [[("write", 0), ("flush", 0)]])


class RequiredEngines(unittest.TestCase):
    """The unit's row names the engines a run must have (`EXACT_STORE_ENGINES`)."""

    INSTALL = "firefox not installed: bunx playwright install firefox"
    AWAITED = "error: the recorded syncs leave the first open's names unverified"

    def run_hourly(self, required, absent, errors=()):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = hourly(
                required,
                missing=lambda engine: self.INSTALL if engine in absent else None,
                record=lambda path, engine, mode: {"pool": 5, "version": f"{engine} 1.0"},
                check=lambda path, engine, pool: list(errors),
            )
        return code, out.getvalue()

    def test_a_required_engine_that_is_missing_fails_with_its_install_command(self):
        code, out = self.run_hourly(("chromium", "firefox"), {"firefox"})
        self.assertEqual(code, 1)
        self.assertIn(f"error: firefox is required (EXACT_STORE_ENGINES) and did not run: {self.INSTALL}", out)
        self.assertIn("ran chromium (chromium 1.0); required chromium, firefox", out)
        # The failure is not the one the row awaits.
        self.assertNotIn(self.AWAITED, out)
        code, out = self.run_hourly(("chromium", "firefox"), {"chromium", "firefox"})
        self.assertEqual((code, out.count("is required")), (1, 2))

    def test_a_required_engine_is_one_of_the_two(self):
        code, out = self.run_hourly(("webkit",), set())
        self.assertEqual(code, 1)
        self.assertIn("error: EXACT_STORE_ENGINES names webkit", out)

    def test_without_the_requirement_a_missing_engine_is_skipped_by_name(self):
        code, out = self.run_hourly((), {"firefox"})
        self.assertEqual(code, 0)
        self.assertIn(f"firefox calibration did not run: {self.INSTALL}", out)
        self.assertIn("ran chromium (chromium 1.0); required none", out)
        self.assertEqual(self.run_hourly((), {"chromium", "firefox"})[0], 77)
        self.assertEqual(self.run_hourly(("chromium",), {"firefox"})[0], 0)

    def test_both_engines_run_and_the_awaited_failure_is_the_rows(self):
        code, out = self.run_hourly(("chromium", "firefox"), set())
        self.assertEqual(code, 0)
        self.assertIn("ran chromium (chromium 1.0), firefox (firefox 1.0); required chromium, firefox", out)
        code, out = self.run_hourly(("chromium", "firefox"), set(), ["name 2 lacks a name-index sync"])
        self.assertEqual(code, 1)
        self.assertIn(self.AWAITED, out)


if __name__ == "__main__":
    unittest.main(verbosity=2)
