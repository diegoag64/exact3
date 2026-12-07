"""The round driver's refusals and its decision rule, with no model called:
`python3 -m unittest discover -s trials/surface-compare -p 'test_*.py'`."""
import contextlib, io, json, tempfile, unittest
from pathlib import Path

import run_step13 as r

RUN = ["--cli", "agent", "--model", "m", "--label", "one fixed model, the same for all 36 trials"]


def trial(task, surface, repeat, passed=True):
    return {"task": task, "surface": surface, "repeat": repeat, "passed": passed,
            "compiled": True, "behaviour": passed, "compile_attempts": 1, "repair_steps": 0,
            "diagnostic_ids": [], "wall_ms": 1000, "bytes": 100,
            "failure_reason": [] if passed else ["a test failed"]}


def round_(fails=()):
    """Every cell of the round once; `fails` lists the (task, surface) that fail in every repeat."""
    return [trial(t, s, n, (t, s) not in fails)
            for n in range(1, r.REPEATS + 1) for t in r.TASKS for s in r.SURFACES]


def refused(argv):
    """The refusal `parse` prints for `argv`, or None when it accepts them."""
    err = io.StringIO()
    with contextlib.redirect_stderr(err):
        try:
            r.parse(argv)
        except SystemExit as e:
            if e.code:
                return err.getvalue()
    return None


class Arguments(unittest.TestCase):
    def ledger(self, **change):
        d = tempfile.mkdtemp()
        path = Path(d) / "old.json"
        record = {"round": "LLP 1172.013 step 13", **r.settings(RUN[-1], "medium"), **change,
                  "trials": round_()}
        path.write_text(json.dumps(record))
        return str(path)

    def test_part_of_a_round_does_not_overwrite_the_ledger(self):
        for part in (["--tasks", "04-reuse"], ["--surfaces", "tsx"], ["--repeats", "1"]):
            why = refused(RUN + part)
            self.assertIn("part of a round would overwrite results.json", why or "", part)
            self.assertIsNone(refused(RUN + part + ["--out", "/tmp/scratch.json"]), part)
        self.assertIsNone(refused(RUN))
        ok = RUN + ["--tasks", "04-reuse", "--supersede", self.ledger(), "--reason", "r"]
        self.assertIsNone(refused(ok))

    def test_supersede_refuses_other_author_settings(self):
        ledger = self.ledger()
        for other, name in ((["--effort", "high"], "effort"),
                            (["--label", "another model"], "author")):
            argv = RUN + other + ["--tasks", "04-reuse", "--supersede", ledger, "--reason", "r"]
            why = refused(argv)
            self.assertIn("other author settings (" + name + ")", why or "", other)
        old = self.ledger(repair_template="older words")
        why = refused(RUN + ["--tasks", "04-reuse", "--supersede", old, "--reason", "r"])
        self.assertIn("(repair_template)", why or "")

    def test_merge_replaces_only_the_cells_run(self):
        old = {"trials": round_()}
        new = [dict(trial("04-reuse", "tsx", 2), bytes=7)]
        trials, gone = r.merge(old, new, "why")
        self.assertEqual(len(trials), 36)
        self.assertEqual([t["bytes"] for t in trials if t["bytes"] == 7], [7])
        self.assertEqual([(t["task"], t["surface"], t["repeat"], t["superseded"]) for t in gone],
                         [("04-reuse", "tsx", 2, "why")])
        self.assertTrue(r.score(trials)["complete"])


class Verdict(unittest.TestCase):
    def test_an_incomplete_matrix_decides_nothing(self):
        five = [t for t in round_() if t["task"] != "06-native-integration"]
        sc = r.score(five)
        self.assertEqual((sc["verdict"], sc["complete"], sc["tasks"], sc["cells"]),
                         ("incomplete", False, 5, 30))
        self.assertEqual(len(sc["missing"]), 6)
        text = r.summarize({"trials": five})
        self.assertIn("contract passes of 5", text)
        self.assertIn("tied 5", text)
        self.assertIn("this record decides nothing", text)
        self.assertNotIn("wins beyond the round's spread", text)
        twice = round_() + [trial("01-forms", "tsx", 1)]
        self.assertEqual(r.score(twice)["verdict"], "incomplete")
        self.assertEqual(r.score(twice)["repeated"], [["01-forms", "tsx", 1]])
        # Duplicate CLI selections are refused before scheduling.
        self.assertIn("may not repeat", refused(RUN + ["--surfaces", "contract", "tsx", "tsx"]) or "")
        self.assertIn("may not repeat", refused(RUN + ["--tasks", "01-forms", "01-forms"]) or "")
        # Single-surface partial records summarize cleanly as incomplete without StatisticsError.
        tsx_only = [t for t in round_() if t["surface"] == "tsx"]
        sc_one = r.score(tsx_only)
        self.assertEqual((sc_one["verdict"], sc_one["complete"], sc_one["cells"]), ("incomplete", False, 18))
        text_one = r.summarize({"trials": tsx_only})
        self.assertIn("| Repair steps, mean / median / max | — |", text_one)
        self.assertIn("this record decides nothing", text_one)

    def test_the_spread_rule_decides_and_the_bootstrap_does_not(self):
        # TSX-like wins one task in every repeat and ties five.
        sc = r.score(round_(fails={("03-navigation", "contract")}))
        self.assertEqual((sc["mean_diff"], sc["spread"], sc["bootstrap_95"][0]), (1.0, 0, 0.0))
        self.assertEqual(sc["verdict"], "tsx-wins")
        # A gap within the spread: Contract stays.
        trials = round_(fails={("03-navigation", "contract")})
        for t in trials:
            if t["surface"] == "tsx" and t["repeat"] == 3 and t["task"] in ("01-forms", "02-async-failure"):
                t["passed"] = False
        sc = r.score(trials)
        self.assertEqual((round(sc["mean_diff"], 2), sc["spread"]), (0.33, 2))
        self.assertEqual(sc["verdict"], "contract-stays")
        # Equal to the spread is not beyond it: Contract [1, 1, 2] vs TSX [2, 2, 3]
        # has exact mean difference 1 (floating-point 7/3 - 4/3 == 1.0000000000000002)
        # against spread 1, so integer comparison must keep Contract.
        contract_passes = {1: 1, 2: 1, 3: 2}
        tsx_passes = {1: 2, 2: 2, 3: 3}
        eq_trials = [
            trial(task, surface, rep,
                  passed=(idx < (contract_passes[rep] if surface == "contract" else tsx_passes[rep])))
            for rep in (1, 2, 3)
            for idx, task in enumerate(r.TASKS)
            for surface in r.SURFACES
        ]
        sc = r.score(eq_trials)
        self.assertEqual(sc["passes_per_repeat"], {"contract": [1, 1, 2], "tsx": [2, 2, 3]})
        self.assertEqual((sc["mean_diff"], sc["spread"], sc["verdict"]), (1.0, 1, "contract-stays"))

    def test_the_recorded_round_reconciles(self):
        record = json.loads((r.HERE / "results.json").read_text())
        self.assertEqual(record["summary"], json.loads(json.dumps(r.score(record["trials"]))))
        sc = record["summary"]
        self.assertEqual((sc["verdict"], sc["mean_diff"], sc["spread"], sc["cells"]),
                         ("contract-stays", 0, 0, 36))
        self.assertEqual(sc["median_bytes"], {"contract": 1165, "tsx": 1493.5})
        head = r.settings(record["author"], record["effort"])
        self.assertEqual({k: record[k] for k in r.SETTINGS}, head)
        self.assertNotIn('"{diagnostics}"', record["repair_template"])
        self.assertIn("<given>\n{given}</given>", record["repair_template_given"])


if __name__ == "__main__":
    unittest.main()
