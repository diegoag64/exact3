#!/usr/bin/env python3
"""LLP 1172.013 step 13: the blind comparison round, Contract against the
bounded TSX-like surface, on the six tasks.

Each trial is one task in one surface. The author is a model called with no
tools, in an empty temporary directory, given only the starter guide of its
surface, the task's `spec.md` (and, for `05-debugging`, the program that spec
says it is given) and, on a repair turn, its previous program and the
diagnostics `surface_compare check` printed for it. Each turn is a fresh call.
After five refused attempts, or the first accepted one, the driver grades the
last candidate with `surface_compare grade`, which the author never sees.

    python3 run_step13.py --cli <agent cli> --model <id> --label <public label> --out results.json
    python3 run_step13.py --summarize results.json

`--tasks`, `--surfaces` and `--repeats` run part of the round. A part
writes the round's ledger only with `--supersede <ledger> --reason <why>`,
whose trials of the same cells it replaces (they are kept under
`superseded`), and only when the ledger's trials were run with the same
author settings; otherwise it goes to another `--out`.

The agent command line and the model id are passed on the command line and
only `--label` is recorded: the label names the author, so a run with
another model takes another label.
"""
import argparse, concurrent.futures, json, random, re, statistics, subprocess, tempfile, time
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
TASKS = ["01-forms", "02-async-failure", "03-navigation", "04-reuse",
         "05-debugging", "06-native-integration"]
SURFACES = ["contract", "tsx"]
REPEATS = 3
ATTEMPTS = 5
LEDGER = HERE / "results.json"
# What a trial's author was given and how; trials pool only when all agree.
SETTINGS = ("author", "effort", "attempt_cap", "system_prompt", "prompt_template",
            "repair_template", "prompt_template_given", "repair_template_given")
SYSTEM = ("You write a program from a starter guide and a specification. Answer with the "
          "complete program in one fenced code block and nothing after it.")
FENCE = re.compile(r"```[^\n]*\n(.*?)```", re.S)


def prompt(guide, spec, given, previous, diagnostics):
    """The text of one turn; `diagnostics` is the refusal as JSON text."""
    parts = ["Here is the starter guide for the language you write in.\n\n<guide>\n"
             + guide + "</guide>\n\nHere is the specification of the program to write.\n\n"
             "<spec>\n" + spec + "</spec>\n"]
    if given is not None:
        parts.append("\nHere is the program you are given.\n\n<given>\n" + given + "</given>\n")
    if previous is not None:
        parts.append("\nHere is your previous program.\n\n<program>\n" + previous + "</program>\n\n"
                     "The compiler refused it with these diagnostics.\n\n<diagnostics>\n"
                     + diagnostics + "\n</diagnostics>\n\nRepair it. ")
    else:
        parts.append("\nWrite the complete program, as one file, in this language. ")
    parts.append("Answer with the complete program in one fenced code block.")
    return "".join(parts)


def author(cli, model, effort, text, cwd):
    """One fresh call with no tools; the reply's text and its time."""
    cmd = [cli, "-p", "--model", model, "--effort", effort, "--tools", "",
           "--setting-sources", "", "--strict-mcp-config", "--no-session-persistence",
           "--system-prompt", SYSTEM, "--output-format", "json"]
    for _ in range(3):
        start = time.monotonic()
        run = subprocess.run(cmd, input=text, capture_output=True, text=True, cwd=cwd, timeout=900)
        ms = int((time.monotonic() - start) * 1000)
        if run.returncode == 0:
            reply = json.loads(run.stdout)
            if not reply.get("is_error"):
                return reply["result"], ms, reply.get("usage", {}).get("output_tokens", 0)
    raise RuntimeError(f"the author call failed three times: {run.stderr[-400:]}")


def tool(binary, *args):
    run = subprocess.run([binary, *args], capture_output=True, text=True)
    if run.returncode not in (0, 1):
        raise RuntimeError(f"surface_compare {args[0]}: {run.stderr}")
    return json.loads(run.stdout)


def trial(binary, cli, model, effort, task, surface, repeat):
    tdir = HERE / "tasks" / task
    guide = (HERE / "guides" / f"{surface}.md").read_text()
    spec = (tdir / "spec.md").read_text()
    # The debugging task's spec hands the author this program.
    given = (tdir / f"seed_broken.{surface}").read_text() if task == "05-debugging" else None
    attempts, ids, candidate, diagnostics, ok = [], [], None, None, False
    start = time.monotonic()
    with tempfile.TemporaryDirectory(prefix="autha9-author-") as blind, \
            tempfile.TemporaryDirectory(prefix="autha9-driver-") as mine:
        path = Path(mine) / f"candidate.{surface}"
        for n in range(ATTEMPTS):
            shown = None if candidate is None else json.dumps(diagnostics, indent=1)
            reply, ms, tokens = author(cli, model, effort, prompt(guide, spec, given, candidate, shown), blind)
            blocks = FENCE.findall(reply)
            if blocks:
                candidate = blocks[-1]
                path.write_text(candidate)
                checked = tool(binary, "check", surface, str(path))
                ok, diagnostics = checked["ok"], checked["diagnostics"]
            else:
                candidate = candidate or ""
                ok, diagnostics = False, [{"id": "driver-no-code-block", "line": 0, "col": 0,
                                           "message": "the answer held no fenced code block"}]
            turn = [d["id"] for d in diagnostics]
            ids += turn
            attempts.append({"diagnostic_ids": turn, "diagnostics": diagnostics,
                             "model_ms": ms, "output_tokens": tokens})
            if ok:
                break
        path.write_text(candidate)
        graded = tool(binary, "grade", str(tdir), surface, str(path))
    return {"task": task, "surface": surface, "repeat": repeat,
            "compile_attempts": len(attempts), "repair_steps": len(attempts) - 1,
            "diagnostic_ids": ids, "attempts": attempts, "compiled": graded["compiled"],
            "behaviour": graded["behaviour"], "structure": graded["structure"],
            "passed": graded["passed"], "failure_reason": graded["error"],
            "wall_ms": int((time.monotonic() - start) * 1000),
            "bytes": len(candidate.encode()), "candidate": candidate}


def build():
    """Build the CLI; its path, from Cargo's own report."""
    run = subprocess.run(["cargo", "build", "--locked", "--quiet", "--manifest-path",
                          str(HERE / "Cargo.toml"), "--bin", "surface_compare",
                          "--message-format=json"], capture_output=True, text=True, check=True)
    for line in run.stdout.splitlines():
        msg = json.loads(line)
        if msg.get("reason") == "compiler-artifact" and msg.get("executable"):
            return msg["executable"]
    raise RuntimeError("cargo reported no surface_compare executable")


def rate(xs):
    return f"{sum(xs)}/{len(xs)}"


def settings(label, effort):
    """The author settings a round records, and which trials pool by."""
    return {"author": label, "effort": effort, "attempt_cap": ATTEMPTS, "system_prompt": SYSTEM,
            "prompt_template": prompt("{guide}", "{spec}", None, None, None),
            "repair_template": prompt("{guide}", "{spec}", None, "{program}", "{diagnostics}"),
            "prompt_template_given": prompt("{guide}", "{spec}", "{given}", None, None),
            "repair_template_given": prompt("{guide}", "{spec}", "{given}", "{program}",
                                            "{diagnostics}")}


def score(trials):
    """The round's numbers and its verdict. The rule is step 13's: the
    TSX-like surface wins iff its mean passes per repeat exceed Contract's
    by more than the spread, the largest range of either surface's passes
    across repeats. The bootstrap interval is descriptive and decides
    nothing. Without every cell exactly once the verdict is `incomplete`."""
    expected = {(t, s, r) for t in TASKS for s in SURFACES for r in range(1, REPEATS + 1)}
    cells = Counter((t["task"], t["surface"], t["repeat"]) for t in trials)
    tasks = [k for k in TASKS if any(t["task"] == k for t in trials)]
    repeats = sorted({t["repeat"] for t in trials})
    passes = lambda **k: sum(t["passed"] for t in trials if all(t[f] == v for f, v in k.items()))
    per = {s: [passes(surface=s, repeat=r) for r in repeats] for s in SURFACES}
    mean = {s: statistics.mean(per[s]) if per[s] else 0 for s in SURFACES}
    spread = max((max(v) - min(v) for v in per.values() if v), default=0)
    gap = mean["tsx"] - mean["contract"]
    by_task = {k: passes(surface="tsx", task=k) - passes(surface="contract", task=k) for k in tasks}
    # A paired bootstrap over the tasks present: resample them, compare pass rates.
    rng, diffs = random.Random(13), []
    for _ in range(10000 if tasks else 0):
        pick = [rng.choice(tasks) for _ in tasks]
        diffs.append(sum(by_task[k] for k in pick) / (len(pick) * len(repeats)))
    diffs.sort()
    complete = set(cells) == expected and all(n == 1 for n in cells.values())
    total_diff = sum(per["tsx"]) - sum(per["contract"])
    verdict = (
        "incomplete"
        if not complete
        else "tsx-wins"
        if total_diff > spread * len(repeats)
        else "contract-stays"
    )
    return {"complete": complete, "cells": len(cells), "expected_cells": len(expected),
            "missing": sorted(map(list, expected - set(cells))),
            "repeated": sorted(list(c) for c, n in cells.items() if n > 1),
            "tasks": len(tasks), "repeats": repeats, "passes_per_repeat": per,
            "mean_passes": {s: round(mean[s], 4) for s in SURFACES},
            "mean_diff": round(gap, 4), "spread": spread,
            "tasks_won": {"contract": sum(d < 0 for d in by_task.values()),
                          "tsx": sum(d > 0 for d in by_task.values()),
                          "tied": sum(d == 0 for d in by_task.values())},
            "bootstrap_95": [round(diffs[249], 4), round(diffs[9749], 4)] if diffs else None,
            "median_bytes": {s: statistics.median(t["bytes"] for t in trials if t["surface"] == s)
                             for s in SURFACES if any(t["surface"] == s for t in trials)},
            "verdict": verdict}


def summarize(record):
    """The tables RESULTS.md shows, computed from the recorded trials."""
    trials, out, sc = record["trials"], [], score(record["trials"])
    of = lambda s, **k: [t for t in trials if t["surface"] == s
                         and all(t[f] == v for f, v in k.items())]
    out += ["| | Contract | TSX-like |", "|---|---|---|"]
    rows = [("Passed (graded whole feature)", lambda ts: rate([t["passed"] for t in ts])),
            ("Compiled within the cap", lambda ts: rate([t["compiled"] for t in ts])),
            ("Behaviour passed", lambda ts: rate([t["behaviour"] for t in ts])),
            ("Compiled on the first attempt", lambda ts: rate([t["compile_attempts"] == 1
                                                               and t["compiled"] for t in ts])),
            ("Repair steps, mean / median / max", lambda ts: "—" if not ts else "{:.2f} / {} / {}".format(
                statistics.mean(r := [t["repair_steps"] for t in ts]), statistics.median(r), max(r))),
            ("Diagnostics met, total", lambda ts: str(sum(len(t["diagnostic_ids"]) for t in ts))),
            ("Wall per trial, median s", lambda ts: "—" if not ts else "{:.1f}".format(
                statistics.median(t["wall_ms"] for t in ts) / 1000)),
            ("Program bytes, median", lambda ts: "—" if not ts else "{:,g}".format(
                statistics.median(t["bytes"] for t in ts)))]
    for name, f in rows:
        out.append(f"| {name} | {f(of('contract'))} | {f(of('tsx'))} |")
    per = sc["passes_per_repeat"]
    out += ["", "| Repeat | " + " | ".join(map(str, sc["repeats"])) + " | range |",
            "|---|" + "---|" * (len(sc["repeats"]) + 1)]
    for s in SURFACES:
        span = max(per[s]) - min(per[s]) if per[s] else 0
        out.append(f"| {s} passes of {sc['tasks']} | " + " | ".join(map(str, per[s]))
                   + f" | {span} |")
    out += ["", "| Task | Contract passed | TSX-like passed | Contract attempts | TSX-like attempts |",
            "|---|---|---|---|---|"]
    for task in TASKS:
        c, x = of("contract", task=task), of("tsx", task=task)
        if c or x:
            att = lambda ts: ", ".join(str(t["compile_attempts"]) for t in ts)
            out.append(f"| {task} | {rate([t['passed'] for t in c])} | "
                       f"{rate([t['passed'] for t in x])} | {att(c)} | {att(x)} |")
    ids = {}
    for t in trials:
        for i in t["diagnostic_ids"]:
            ids.setdefault(i, {"contract": 0, "tsx": 0})[t["surface"]] += 1
    out += ["", "| Diagnostic id | Contract | TSX-like |", "|---|---|---|"]
    for i, n in sorted(ids.items(), key=lambda kv: (-sum(kv[1].values()), kv[0])):
        out.append(f"| `{i}` | {n['contract']} | {n['tsx']} |")
    out += ["", "| Failed trial | Reason (first) |", "|---|---|"]
    for t in trials:
        if not t["passed"]:
            why = (t["failure_reason"] or ["?"])[0].replace("|", "\\|")
            out.append(f"| {t['task']} {t['surface']} #{t['repeat']} | {why} |")
    m, won, ci = sc["mean_passes"], sc["tasks_won"], sc["bootstrap_95"]
    out += ["", f"Mean passes per repeat: Contract {m['contract']:.2f}, TSX-like {m['tsx']:.2f}; "
            f"TSX-like minus Contract {sc['mean_diff']:+.2f} against a spread of {sc['spread']}. "
            f"Tasks won: Contract {won['contract']}, TSX-like {won['tsx']}, tied {won['tied']}."
            + ("" if ci is None else " Pass-rate difference (TSX-like minus Contract), paired "
               f"bootstrap over tasks, 95 %, descriptive only: [{ci[0]:+.3f}, {ci[1]:+.3f}]."), ""]
    if sc["verdict"] == "incomplete":
        out.append(f"Incomplete: {sc['cells']} distinct cells of {sc['expected_cells']}, "
                   f"{len(sc['missing'])} missing, {len(sc['repeated'])} repeated; "
                   "this record decides nothing.")
    else:
        out.append("TSX-like wins beyond the round's spread: "
                   + ("yes" if sc["verdict"] == "tsx-wins" else "no") + ".")
    return "\n".join(out)


def parse(argv=None):
    """The arguments of a round, refused before any model is called when
    the round would overwrite the ledger with part of a round or pool
    trials run under other author settings; and the ledger it supersedes."""
    ap = argparse.ArgumentParser()
    ap.add_argument("--summarize", help="print RESULTS.md's tables from a recorded round")
    ap.add_argument("--cli", help="the agent command line that makes each tool-less call")
    ap.add_argument("--model")
    ap.add_argument("--label")
    ap.add_argument("--effort", default="medium")
    ap.add_argument("--repeats", type=int, default=REPEATS)
    ap.add_argument("--jobs", type=int, default=4)
    ap.add_argument("--out", default=str(LEDGER))
    ap.add_argument("--tasks", nargs="+", default=TASKS, choices=TASKS)
    ap.add_argument("--surfaces", nargs="+", default=SURFACES, choices=SURFACES)
    ap.add_argument("--supersede", help="a recorded round whose trials of the same cells these replace")
    ap.add_argument("--reason", help="why the replaced trials are superseded")
    a = ap.parse_args(argv)
    if a.summarize:
        return a, None
    if not (a.cli and a.model and a.label):
        ap.error("a round needs --cli, --model and --label")
    if not 1 <= a.repeats <= REPEATS:
        ap.error(f"--repeats is 1 to {REPEATS}")
    if len(a.tasks) != len(set(a.tasks)):
        ap.error("--tasks may not repeat a task")
    if len(a.surfaces) != len(set(a.surfaces)):
        ap.error("--surfaces may not repeat a surface")
    partial = set(a.tasks) != set(TASKS) or set(a.surfaces) != set(SURFACES) or a.repeats != REPEATS
    if partial and Path(a.out).resolve() == LEDGER and not a.supersede:
        ap.error(f"part of a round would overwrite {LEDGER.name}: pass --supersede {LEDGER.name} "
                 "--reason <why> to replace those cells, or --out <another path>")
    old = None
    if a.supersede:
        if not a.reason:
            ap.error("--supersede needs --reason")
        old = json.loads(Path(a.supersede).read_text())
        head = settings(a.label, a.effort)
        differ = [k for k in SETTINGS if old.get(k) != head[k]]
        if differ:
            ap.error(f"--supersede {a.supersede}: its trials ran with other author settings ("
                     + ", ".join(differ) + "); trials pool only when run alike: rerun the "
                     "whole round, or keep the same --label and --effort")
    return a, old


def merge(old, trials, reason):
    """`old`'s trials with those of the cells `trials` ran replaced by them;
    the replaced ones kept under `superseded`."""
    ran = {(t["task"], t["surface"], t["repeat"]) for t in trials}
    cell = lambda t: (t["task"], t["surface"], t["repeat"])
    kept = [t for t in old["trials"] if cell(t) not in ran]
    gone = [dict(t, superseded=reason) for t in old["trials"] if cell(t) in ran]
    order = lambda t: (t["repeat"], TASKS.index(t["task"]), SURFACES.index(t["surface"]))
    return sorted(kept + trials, key=order), old.get("superseded", []) + gone


def main(argv=None):
    a, old = parse(argv)
    if a.summarize:
        print(summarize(json.loads(Path(a.summarize).read_text())))
        return
    binary = build()
    # Interleaved, so neither surface runs at a different hour of the round.
    plan = [(t, s, r) for r in range(1, a.repeats + 1) for t in a.tasks for s in a.surfaces]
    with concurrent.futures.ThreadPoolExecutor(a.jobs) as pool:
        futures = [pool.submit(trial, binary, a.cli, a.model, a.effort, *p) for p in plan]
        trials = []
        for f in futures:
            trials.append(f.result())
            t = trials[-1]
            print(t["task"], t["surface"], t["repeat"], "attempts", t["compile_attempts"],
                  "passed" if t["passed"] else "FAILED", flush=True)
    record = {"round": "LLP 1172.013 step 13", **settings(a.label, a.effort), "trials": trials}
    if old is not None:
        record["trials"], record["superseded"] = merge(old, trials, a.reason)
    record["summary"] = score(record["trials"])
    if not record["summary"]["complete"] and Path(a.out).resolve() == LEDGER:
        raise SystemExit(
            f"refusing to overwrite {LEDGER.name} with an incomplete round "
            f"({record['summary']['cells']}/{record['summary']['expected_cells']} cells)"
        )
    Path(a.out).write_text(json.dumps(record, indent=1) + "\n")
    print("verdict:", record["summary"]["verdict"])


if __name__ == "__main__":
    main()
