//! Kept rows against a cold build of the same state (LLP 1190 C9.2). Each schedule edits a
//! plan's state through the engine interface; after every edit the live engine's applied
//! scene, every side row included, equals a cold engine's booted at the edited state, as
//! does what the session retains (development builds), and a press that reads a retained
//! handler context then does the same on both. Every revision built from a delta's rows is
//! compared with the revision the whole projection's comparison builds for the same turn.
use super::*;
use crate::failure_tests::{Host, Op};
use exact_scene::{Side, Tables};
use std::collections::BTreeMap;

/// A scene as lines two engines of the same state agree on: nodes numbered in preorder,
/// with their generations and raw identities left out.
fn normal(t: &Tables) -> Vec<String> {
    let items: BTreeMap<u32, &exact_scene::Item> =
        t.items.iter().map(|i| (i.node.node, i)).collect();
    let mut ids = BTreeMap::new();
    let mut pending: Vec<u32> = t.roots.iter().rev().copied().collect();
    let mut order = vec![];
    while let Some(id) = pending.pop() {
        let next = ids.len() as u32 + 1;
        ids.insert(id, next);
        order.push(id);
        pending.extend(items[&id].children.iter().rev());
    }
    let id = |raw: u32| ids.get(&raw).copied().unwrap_or(u32::MAX);
    let mut lines = vec![format!(
        "roots {:?} items {}",
        t.roots.iter().map(|&r| id(r)).collect::<Vec<_>>(),
        t.items.len()
    )];
    for raw in order {
        let item = items[&raw];
        let mut n = item.node;
        (n.node, n.generation, n.children_offset) = (0, 0, 0);
        let geometry = [n.x, n.y, n.width, n.height].map(f32::to_bits);
        let children: Vec<u32> = item.children.iter().map(|&c| id(c)).collect();
        lines.push(format!("{} {n:?} {geometry:?} {children:?}", id(raw)));
    }
    struct Rows<'a>(&'a Tables, &'a dyn Fn(u32) -> u32, Vec<String>);
    impl exact_scene::Visit for Rows<'_> {
        fn side<R: Side>(&mut self) {
            for (key, (row, text)) in R::of(&self.0.sides) {
                let key = if R::BY_NODE {
                    u64::from((self.1)(*key as u32))
                } else {
                    *key
                };
                let mut row = *row;
                row.set_text((0, 0));
                let row = renumber(&format!("{row:?}"), self.1);
                self.2
                    .push(format!("{} {key} {row} {text:?}", R::TABLE.name()));
            }
        }
    }
    let mut sides = Rows(t, &id, vec![]);
    exact_scene::each_side(&mut sides);
    sides.2.sort();
    lines.extend(sides.2);
    lines
}

/// A row's node references in preorder ordinals.
fn renumber(debug: &str, id: &dyn Fn(u32) -> u32) -> String {
    let mut out = String::new();
    let mut rest = debug;
    'scan: while !rest.is_empty() {
        for field in ["node: ", "outlet: ", "header: ", "scroll: "] {
            if let Some(after) = rest.strip_prefix(field) {
                let digits = after.bytes().take_while(u8::is_ascii_digit).count();
                if digits > 0 {
                    let raw: u32 = after[..digits].parse().unwrap();
                    let mapped = if raw == 0 { 0 } else { id(raw) };
                    out.push_str(field);
                    out.push_str(&mapped.to_string());
                    rest = &after[digits..];
                    continue 'scan;
                }
            }
        }
        let c = rest.chars().next().unwrap();
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// One schedule: a plan whose state `step` the input `go` sets, and the steps it takes;
/// a step marked refused is one the engine must refuse, leaving the state it had.
pub(crate) struct Schedule {
    pub name: &'static str,
    pub source: fn(&str) -> String,
    pub steps: Vec<(&'static str, bool)>,
    /// The row a following press reads a retained handler context through.
    pub press: &'static str,
    /// The fewest revisions built from a delta's rows the schedule must compare.
    pub rows_only: usize,
}

/// Everything a host and a later turn can see of an engine: its applied scene, what the
/// session retains, and the texts it answers.
fn seen(host: &mut Host<'_>) -> Vec<String> {
    let mut lines = normal(&host.scene.tables());
    #[cfg(debug_assertions)]
    if let Some(session) = &host.engine.session {
        lines.extend(session.retained().lines().map(String::from));
    }
    lines.push(format!("url {}", host.engine.url()));
    lines
}

/// Whether the engine's shown snapshot, which input acceptance reads, holds what the host
/// applied: its node records, tree and navigation entries, and in a native catalogue, whose
/// producer holds the whole scene, every side row.
fn shown_agrees(host: &Host<'_>) -> Option<String> {
    let applied = host.scene.tables();
    #[cfg(exact_native)]
    let part = applied;
    #[cfg(not(exact_native))]
    let part = {
        let mut part = Tables {
            roots: applied.roots.clone(),
            items: applied.items.clone(),
            ..Tables::default()
        };
        part.sides.entries = applied.sides.entries.clone();
        part
    };
    let shown = host.engine.scene.snapshot().tables();
    first_difference(&normal(&shown), &normal(&part)).map(|d| format!("shown snapshot {d}"))
}

/// Take, apply and acknowledge until nothing is pending.
fn settle(host: &mut Host<'_>) -> Result<(), String> {
    for _ in 0..64 {
        let outcome = host.apply(&Op::Present);
        if outcome.starts_with("Ok(None)") {
            return Ok(());
        }
        if !outcome.starts_with("taken") || !outcome.ends_with("Some(Accepted)") {
            return Err(outcome);
        }
    }
    Err("publication never settles".into())
}

fn booted<'p>(plan: &'p Plan) -> Host<'p> {
    let mut host = Host::new(plan);
    assert_eq!(host.apply(&Op::Open("/")), "Ok(\"/\")");
    settle(&mut host).unwrap();
    host
}

/// The first line where two observations differ.
fn first_difference(live: &[String], cold: &[String]) -> Option<String> {
    let at = live.iter().zip(cold).position(|(l, c)| l != c);
    match at {
        Some(i) => Some(format!("line {i}: live {} | cold {}", live[i], cold[i])),
        None if live.len() != cold.len() => {
            Some(format!("{} live lines, {} cold", live.len(), cold.len()))
        }
        None => None,
    }
}

/// Run a schedule and return every difference it finds.
pub(crate) fn run(s: &Schedule) -> Vec<String> {
    run_seeded(s, Seed::None, true)
}

/// [`run`] with the live engine seeded, and with or without the comparison of revisions.
fn run_seeded(s: &Schedule, seed: Seed, compare: bool) -> Vec<String> {
    let mut failures = vec![];
    let first = s.steps.first().map_or("0", |s| s.0);
    let plan = contract::compile(&(s.source)(first)).unwrap();
    let mut live = booted(&plan);
    live.engine.check = Some((0, vec![]));
    live.engine.seed = seed;
    #[cfg(debug_assertions)]
    if s.name != "routed" {
        let retained = live.engine.session.as_ref().unwrap().retained();
        assert!(
            retained.contains("\nrows "),
            "{}: the region is kept\n{retained}",
            s.name
        );
    }
    let mut state = first;
    for (step, &(value, refused)) in s.steps.iter().enumerate().skip(1) {
        let fail = |failures: &mut Vec<String>, what: String| {
            failures.push(format!("{}\tstep {step} ({value})\t{what}", s.name))
        };
        let outcome = live.apply(&Op::Type("go", value.into()));
        let accepted = outcome.contains("Accepted");
        if accepted == refused {
            fail(&mut failures, format!("verdict {outcome}"));
        }
        if !refused {
            state = value;
        }
        if let Err(e) = settle(&mut live) {
            fail(&mut failures, format!("publication {e}"));
        }
        for d in live.engine.check.as_mut().unwrap().1.drain(..) {
            fail(&mut failures, d);
        }
        if let Some(d) = shown_agrees(&live) {
            fail(&mut failures, d);
        }
        // A press through a retained handler context, on both.
        let pressed = |h: &mut Host<'_>| {
            let found = h.engine.sync(Question::Find {
                test_id: s.press.into(),
            });
            let Ok(Answered::Node(Some(node))) = found else {
                return "absent".to_string();
            };
            let verdict = h.apply(&Op::PressNode(node));
            settle(h).map_or_else(|e| e, |_| verdict)
        };
        let cold_plan = contract::compile(&(s.source)(state)).unwrap();
        let mut cold = booted(&cold_plan);
        // A refused step keeps the press the last step made; the cold engine makes it too.
        if refused && step > 1 {
            pressed(&mut cold);
        }
        if let Some(d) = first_difference(&seen(&mut live), &seen(&mut cold)) {
            fail(&mut failures, format!("cold build {d}"));
        }
        let (a, b) = (pressed(&mut live), pressed(&mut cold));
        if a != b {
            fail(&mut failures, format!("press: live {a}, cold {b}"));
        }
        for d in live.engine.check.as_mut().unwrap().1.drain(..) {
            fail(&mut failures, d);
        }
        if let Some(d) = shown_agrees(&live) {
            fail(&mut failures, d);
        }
        if let Some(d) = first_difference(&seen(&mut live), &seen(&mut cold)) {
            fail(&mut failures, format!("after the press {d}"));
        }
    }
    if !compare {
        failures.retain(|f| !f.contains("built from rows") && !f.contains("in place"));
    }
    let checked = live.engine.check.as_ref().unwrap().0;
    // A native catalogue builds every revision from the whole projection.
    if cfg!(not(exact_native)) && checked < s.rows_only {
        let at_least = s.rows_only;
        failures.push(format!(
            "{}\t{checked} revisions built from rows, at least {at_least}",
            s.name
        ));
    }
    failures
}

/// A list chosen by step: `lists[i]` while `step` is `i`.
fn chosen(lists: &[&[&str]]) -> String {
    let quoted = |l: &[&str]| {
        let items: Vec<String> = l.iter().map(|s| format!("\"{s}\"")).collect();
        format!("[{}]", items.join(", "))
    };
    let mut out = quoted(lists[lists.len() - 1]);
    for (i, l) in lists.iter().enumerate().rev().skip(1) {
        out = format!("(step == \"{i}\" ? {} : {out})", quoted(l));
    }
    out
}

const ROWS: [&[&str]; 8] = [
    &["a", "b", "c", "d", "e"],
    &["e", "a", "b", "c", "d"],
    &["e", "b", "c", "d", "a", "x"],
    &["b", "b", "c", "y", "a"],
    &["a", "b", "c", "b", "b"],
    &[],
    &["c", "a"],
    &["d", "c", "b", "a", "e", "f"],
];
const GROUPS: [&[&str]; 8] = [
    &["g1", "g2"],
    &["g2", "g3", "g1"],
    &[],
    &["g1"],
    &["g3", "g1"],
    &[],
    &["g2", "g1"],
    &["g1", "g2", "g3"],
];

/// The head every schedule's plan shares: the step, the press's result and the input.
fn head(initial: &str) -> String {
    format!(
        "component App\n  state step = \"{initial}\"\n  state picked = \"\"\n  action go(v: string)\n    step = v\n    picked = \"\"\n  action pick(v: string)\n    picked = v\n  view\n    column\n      text \"go\" input=go testId=\"go\"\n      text picked testId=\"picked\"\n"
    )
}

pub(crate) fn schedules() -> Vec<Schedule> {
    let walk = |steps: &[usize]| -> Vec<(&'static str, bool)> {
        const NAMES: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
        steps.iter().map(|&i| (NAMES[i], false)).collect()
    };
    vec![
        Schedule {
            name: "rows",
            source: |initial| {
                head(initial)
                    + &format!(
                        "      view\n        for item in {} key=item\n          button press=pick(item) testId=`row-${{item}}` aria-label=`${{item}} row`\n            text `${{item}}!`\n",
                        chosen(&ROWS)
                    )
            },
            steps: walk(&[0, 1, 2, 3, 4, 5, 6, 0, 7, 3, 1, 4, 2, 6, 7, 0, 5, 4, 1]),
            press: "row-b",
            rows_only: 4,
        },
        // A parent and its nested list edited in one action: both set, both cleared.
        Schedule {
            name: "nested",
            source: |initial| {
                head(initial)
                    + &format!(
                        "      view\n        for g in {} key=g\n          view\n            for item in {} key=item\n              button press=pick(`${{g}}:${{item}}`) testId=`row-${{g}}-${{item}}`\n                text `${{g}}:${{item}}`\n",
                        chosen(&GROUPS),
                        chosen(&ROWS)
                    )
            },
            steps: walk(&[0, 1, 2, 3, 4, 5, 6, 7, 0, 5, 1, 2, 7, 3, 6, 4, 0]),
            press: "row-g1-b",
            rows_only: 4,
        },
        // An `if` and an `else` of equal width flipped inside a kept occurrence.
        Schedule {
            name: "branch",
            source: |initial| {
                head(initial)
                    + "      view\n        for item in [\"a\", \"b\", \"c\"] key=item\n          if step == \"1\" or item == \"c\"\n            button press=pick(item) testId=`row-${item}`\n              text `${item} on`\n          else\n            button press=pick(item) testId=`row-${item}`\n              text `${item} off`\n"
            },
            steps: walk(&[0, 1, 0, 2, 1, 1, 0]),
            press: "row-b",
            rows_only: 4,
        },
        // A field changed from +0 to -0 under a binding that divides by it.
        Schedule {
            name: "signed-zero",
            source: |initial| {
                head(initial)
                    + "      view\n        for n in (step == \"1\" ? [0 * -1, 1] : [0, 1]) key=n\n          button press=pick(`${1 / n > 0}`) testId=`row-${n}`\n            text (1 / n > 0 ? \"plus\" : \"minus\")\n"
            },
            steps: walk(&[0, 1, 0, 1]),
            press: "row-0",
            rows_only: 4,
        },
        // Traps inside nested rendering: an infinite key and one that is not a number
        // refuse the turn and leave the rows as they were.
        Schedule {
            name: "nested-refusal",
            source: |initial| {
                head(initial)
                    + &format!(
                        "      view\n        for g in [\"g1\", \"g2\"] key=g\n          view\n            for n in (step == \"1\" ? [3, 1, 2] : step == \"2\" ? [2] : [1, 2, 3]) key=(step == \"8\" and n == 2 ? n / 0 : step == \"9\" and n == 3 ? 0 / 0 : n)\n              button press=pick(`${{g}}:${{n}}`) testId=`row-${{g}}-${{n}}`\n                text `${{g}}:${{n}}`\n",
                    )
            },
            steps: vec![
                ("0", false),
                ("8", true),
                ("1", false),
                ("9", true),
                ("2", false),
                ("8", true),
                ("0", false),
            ],
            press: "row-g1-2",
            rows_only: 4,
        },
        // Two keyed rows moved, then both changed in one turn.
        Schedule {
            name: "moved-then-changed",
            source: |initial| {
                let gone = "(step == \"2\" and (item == \"a\" or item == \"d\") or step == \"5\" and (item == \"e\" or item == \"d\"))";
                head(initial)
                    + &format!("      view width=80\n        for item in (step == \"0\" ? [\"a\", \"b\", \"c\", \"d\"] : step == \"3\" ? [\"b\", \"c\", \"d\"] : step == \"4\" or step == \"5\" ? [\"e\", \"b\", \"c\", \"d\"] : [\"d\", \"b\", \"c\", \"a\"]) key=item\n          view\n            button press=pick(item) testId=`row-${{item}}`\n              text item\n            text ({gone} ? \"\" : item)\n            text ({gone} ? \"\" : `${{item}}.`)\n")
            },
            steps: walk(&[0, 1, 2, 1, 3, 4, 5, 4, 5, 0]),
            press: "row-a",
            rows_only: 4,
        },
        // Rows moved, then two of them widened in one turn, in a column that sizes each
        // row to its content: two changed records out of slot order.
        Schedule {
            name: "moved-and-widened",
            source: |initial| {
                let wide = "(step == \"2\" and (item == \"a\" or item == \"d\"))";
                head(initial)
                    + &format!("      column align-items=\"start\"\n        for item in (step == \"0\" ? [\"a\", \"b\", \"c\", \"d\"] : [\"d\", \"b\", \"c\", \"a\"]) key=item\n          button press=pick(item) testId=`row-${{item}}`\n            text ({wide} ? `${{item}}${{item}}${{item}}` : item)\n")
            },
            steps: walk(&[0, 1, 2, 1, 2, 0]),
            press: "row-a",
            rows_only: 2,
        },
        // A routed plan whose navigation key is bound to ordinary state under an outlet;
        // it has no region, since a region refuses a positioned outlet.
        Schedule {
            name: "routed",
            source: |initial| {
                format!("routes nav\n  home \"/\"\ncomponent App\n  state step = \"{initial}\"\n  action go(v: string)\n    step = v\n  view\n    view navigationBack=\"back\"\n      view navigationKey=(step == \"1\" ? \"0\" : \"7\")\n        text \"go\" input=go testId=\"go\"\n        text step testId=\"row-a\"\n")
            },
            steps: walk(&[0, 1, 2, 3, 2, 1, 0]),
            press: "row-a",
            rows_only: 2,
        },
        // A kept row whose text wraps to another line inside a scroll port: later rows'
        // frames and hit targets, the scroll maximum and the accessibility rows.
        Schedule {
            name: "wrap",
            source: |initial| {
                head(initial)
                    + "      scroll height=60 width=80 testId=\"port\"\n        for item in [\"a\", \"b\", \"c\", \"d\"] key=item\n          button press=pick(item) testId=`row-${item}` aria-label=(step == \"1\" and item == \"b\" ? \"b, now a long label\" : item)\n            text (step == \"1\" and item == \"b\" ? \"b grows until it wraps\" : item)\n"
            },
            steps: walk(&[0, 1, 0, 1, 2, 1]),
            press: "row-c",
            rows_only: 4,
        },
    ]
}

#[test]
fn kept_rows_equal_a_cold_build_on_everything_a_host_sees() {
    let mut failures = vec![];
    for s in schedules() {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&s))) {
            Ok(found) => failures.extend(found),
            Err(e) => failures.push(format!("{}\tpanicked: {}", s.name, panic_text(&e))),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

pub(crate) fn panic_text(e: &Box<dyn std::any::Any + Send>) -> String {
    e.downcast_ref::<String>()
        .cloned()
        .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

/// A rows-only publication refused after its first rebuilt row, or by the scene's change,
/// leaves everything a retry reads: the retry's revision and every later frame equal a
/// clean control's.
#[cfg(not(exact_native))]
#[test]
fn a_refused_rows_only_publication_retries_as_a_clean_control() {
    let schedule = schedules()
        .into_iter()
        .find(|s| s.name == "moved-then-changed")
        .unwrap();
    let plan = contract::compile(&(schedule.source)("1")).unwrap();
    let mut failures = vec![];
    for seed in ["after the first row", "in the change"] {
        let (mut control, mut seeded) = (booted(&plan), booted(&plan));
        for h in [&mut control, &mut seeded] {
            assert!(h.apply(&Op::Type("go", "2".into())).contains("Accepted"));
        }
        match seed {
            "after the first row" => seeded.engine.sites.refuse_after_row = true,
            _ => seeded.engine.scene.refuse = true,
        }
        let refused = seeded.engine.take_revision();
        seeded.engine.sites.refuse_after_row = false;
        if refused.is_ok() {
            failures.push(format!(
                "{seed}: the seeded take was not refused: {refused:?}"
            ));
        }
        let bytes = |h: &mut Host<'_>| {
            let r = h.engine.take_revision();
            // Each construction issues its own document generation.
            let mut same = r.clone();
            if let Ok(Some(r)) = &mut same {
                r.header.generation = 0;
            }
            let text = serde_json::to_string(&same.ok()).unwrap();
            if let Ok(Some(r)) = r {
                h.scene.apply(&r).unwrap();
                let a =
                    Acknowledgement::new(r.header.session, r.header.revision, r.header.generation);
                assert_eq!(h.engine.acknowledge(a), Verdict::Accepted);
            }
            text
        };
        let (a, b) = (bytes(&mut control), bytes(&mut seeded));
        if a != b {
            failures.push(format!("{seed}: retry {b}\ncontrol {a}"));
        }
        for h in [&mut control, &mut seeded] {
            assert!(h.apply(&Op::Type("go", "1".into())).contains("Accepted"));
            settle(h).unwrap();
        }
        if let Some(d) = first_difference(&seen(&mut seeded), &seen(&mut control)) {
            failures.push(format!("{seed}: after the next turn {d}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Each instrument refuses its seed: revision rows out of the comparison's order are
/// refused by the comparison of revisions, and a side row left out of the scene by the
/// comparison with a cold build alone.
#[cfg(not(exact_native))]
#[test]
fn the_instruments_refuse_their_seeds() {
    let schedule = schedules()
        .into_iter()
        .find(|s| s.name == "moved-then-changed")
        .unwrap();
    let unordered = run_seeded(&schedule, Seed::Unordered, true);
    assert!(
        unordered.iter().any(|f| f.contains("built from rows")),
        "{unordered:#?}"
    );
    let dropped = run_seeded(&schedule, Seed::DropRow, false);
    assert!(
        dropped.iter().any(|f| f.contains("cold build")),
        "{dropped:#?}"
    );
}
