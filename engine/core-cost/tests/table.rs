//! The table-work laws (LLP 1190 C9.2): the work one operation causes at the loops that
//! can grow with a table, counted in a development build at sizes tenfold and more apart,
//! each operation against the bound it must obey. Every failure is reported in one run.
use exact_core::table_work::TableCounters;
use exact_core_cost::drive::{notes_reply, notes_type, rows_op, Op};
use exact_core_cost::*;

/// The bound one counter obeys for one operation.
#[derive(Clone, Copy, Debug)]
pub enum Bound {
    /// At most this many at every size.
    AtMost(u64),
    /// At most `per_row` per row of the list plus `fixed`: a reply's ingestion.
    PerRow { per_row: u64, fixed: u64 },
    /// At each larger size at most 1.25 times its reading at the smallest size.
    Flat,
}

/// The counters in the order the laws name them.
pub const NAMES: [&str; 8] = [
    "rows_rendered",
    "rows_reconciled",
    "bindings_run",
    "keys_compared",
    "sites_projected",
    "entries_compared",
    "acknowledgement_visits",
    "bytes_copied",
];
fn field(c: &TableCounters, name: &str) -> u64 {
    match name {
        "rows_rendered" => c.rows_rendered,
        "rows_reconciled" => c.rows_reconciled,
        "bindings_run" => c.bindings_run,
        "keys_compared" => c.keys_compared,
        "sites_projected" => c.sites_projected,
        "entries_compared" => c.entries_compared,
        "acknowledgement_visits" => c.acknowledgement_visits,
        "bytes_copied" => c.bytes_copied,
        _ => unreachable!("{name}"),
    }
}
fn minus(a: TableCounters, b: TableCounters) -> TableCounters {
    TableCounters {
        rows_rendered: a.rows_rendered - b.rows_rendered,
        rows_reconciled: a.rows_reconciled - b.rows_reconciled,
        bindings_run: a.bindings_run - b.bindings_run,
        keys_compared: a.keys_compared - b.keys_compared,
        sites_projected: a.sites_projected - b.sites_projected,
        entries_compared: a.entries_compared - b.entries_compared,
        acknowledgement_visits: a.acknowledgement_visits - b.acknowledgement_visits,
        bytes_copied: a.bytes_copied - b.bytes_copied,
    }
}

/// The operations of the table, each with the law of every counter it names. A counter a
/// law leaves out is reported and not bounded.
pub fn laws(op: &str) -> Vec<(&'static str, Bound)> {
    use Bound::*;
    let selective = |rendered: u64, reconciled: u64, projected: u64| {
        vec![
            ("rows_rendered", AtMost(rendered)),
            ("rows_reconciled", AtMost(reconciled)),
            ("bindings_run", Flat),
            ("sites_projected", AtMost(projected)),
            ("entries_compared", Flat),
            ("acknowledgement_visits", Flat),
            ("bytes_copied", Flat),
        ]
    };
    let ingest = PerRow {
        per_row: 2,
        fixed: 16,
    };
    match op {
        // One row's text changes: one row rendered and reconciled, its text node published.
        "press-head" | "press-middle" | "press-tail" => {
            let mut v = selective(1, 1, 2);
            v.push(("keys_compared", AtMost(4)));
            v
        }
        // The open note's column renders again; the list's occurrence is not visited.
        "notes-type" => {
            let mut v = selective(1, 1, 2);
            v.push(("keys_compared", Flat));
            v
        }
        "reply-equal" => {
            let mut v = selective(0, 0, 0);
            v.push(("keys_compared", ingest));
            v
        }
        // One row's title changes; matching the reply with the rows reads each key. In
        // cut Notes the list is kept inside the navigation stack's occurrence.
        "reply-one-head" | "reply-one-middle" | "reply-one-tail" | "notes-reply-one" => {
            let mut v = selective(1, 1, 2);
            v.push(("keys_compared", ingest));
            v
        }
        // The rows' parent changes a property: its own record and label, nothing of its
        // children.
        "parent-property" => {
            let mut v = selective(0, 0, 2);
            v.push(("keys_compared", AtMost(4)));
            v
        }
        // A row is added, removed or moved: the region touches that row alone, and the
        // revision is still built from the whole projection, held at its linear figure.
        "insert-head" | "insert-middle" | "insert-tail" => structural(1, 1),
        "remove-head" | "remove-middle" | "remove-tail" => structural(0, 1),
        // The moved row is taken out of the run and placed again: two order edits.
        "move-head-to-tail" => structural(0, 2),
        _ => vec![],
    }
}

fn structural(rendered: u64, reconciled: u64) -> Vec<(&'static str, Bound)> {
    use Bound::*;
    vec![
        ("rows_rendered", AtMost(rendered)),
        ("rows_reconciled", AtMost(reconciled)),
        ("bindings_run", Flat),
        (
            "keys_compared",
            PerRow {
                per_row: 2,
                fixed: 16,
            },
        ),
        (
            "sites_projected",
            PerRow {
                per_row: 2,
                fixed: 5,
            },
        ),
        (
            "entries_compared",
            PerRow {
                per_row: 6,
                fixed: 11,
            },
        ),
        ("acknowledgement_visits", Flat),
        ("bytes_copied", Flat),
    ]
}

/// The laws an insert, removal or move is to obey once its revision is built from its order
/// edits, given the nodes its revision changes (the rows it adds, removes or moves, and
/// those whose position shifts): reported beside the run, and not yet asserted.
pub fn awaited(op: &str, changed: u64) -> Vec<(&'static str, Bound)> {
    use Bound::*;
    match op.split('-').next() {
        Some("insert" | "remove" | "move") => vec![
            ("sites_projected", AtMost(changed + 2)),
            ("entries_compared", AtMost(4 * changed + 8)),
        ],
        _ => vec![],
    }
}

/// Every failure of `op`'s laws over its readings by size, smallest first.
pub fn refusals(op: &str, readings: &[(usize, TableCounters)]) -> Vec<String> {
    check(op, laws(op), readings)
}
fn check(op: &str, laws: Vec<(&str, Bound)>, readings: &[(usize, TableCounters)]) -> Vec<String> {
    let mut out = vec![];
    let (_, base) = readings[0];
    for (name, bound) in laws {
        for &(n, c) in readings {
            let v = field(&c, name);
            let ok = match bound {
                Bound::AtMost(k) => v <= k,
                Bound::PerRow { per_row, fixed } => v <= per_row * n as u64 + fixed,
                Bound::Flat => 4 * v <= 5 * field(&base, name).max(4),
            };
            if !ok {
                out.push(format!("{op} at {n}: {name} = {v} breaks {bound:?}"));
            }
        }
    }
    out
}

/// The counted work of `op` at `n` rows, and the nodes its revisions change.
fn counted_rows(n: usize, op: Op) -> (TableCounters, u64) {
    let plan = exact_engine_cost::rows_plan();
    let decoded = decode(&plan);
    let mut readings = vec![];
    let observe = |e: &exact_core_engine::CoreEngine<'_>| readings.push(e.table_work());
    let sample = rows_op(core(&decoded).unwrap(), n, op, observe);
    (work(&readings), sample.changed as u64)
}
fn counted_notes(n: usize, reply: bool) -> TableCounters {
    let decoded = decode(&notes_cut_plan());
    let mut readings = vec![];
    let observe = |e: &exact_core_engine::CoreEngine<'_>| readings.push(e.table_work());
    if reply {
        notes_reply(core(&decoded).unwrap(), n, observe);
    } else {
        notes_type(core(&decoded).unwrap(), n, observe);
    }
    work(&readings)
}
fn work(readings: &[Option<TableCounters>]) -> TableCounters {
    let before = readings[0].unwrap_or_default();
    minus(readings[1].expect("a booted session"), before)
}

fn sizes() -> Vec<usize> {
    std::env::var("EXACT_CORE_COST_SIZES")
        .map(|v| v.split(',').map(|n| n.parse().unwrap()).collect())
        .unwrap_or(vec![10, 1_000, 10_000])
}

/// Each Rows operation and a typed character in cut Notes at 10, 1,000 and 10,000 rows,
/// every counter printed and every law checked.
#[test]
#[ignore = "development counters over the table's operations at 10, 1,000 and 10,000 rows"]
fn table_work_obeys_its_laws() {
    assert!(cfg!(debug_assertions), "counting is development-only");
    let sizes = sizes();
    let mut failures = vec![];
    let names: Vec<String> = Op::matrix(10).iter().map(|op| op.name(10)).collect();
    for (i, name) in names.iter().enumerate() {
        let mut readings = vec![];
        for &n in &sizes {
            let op = Op::matrix(n)[i];
            let (c, changed) = counted_rows(n, op);
            println!("TABLE {}", line(n, name, &c));
            for f in check(name, awaited(name, changed), &[(n, c)]) {
                println!("AWAITED {f} ({changed} nodes changed)");
            }
            readings.push((n, c));
        }
        failures.extend(refusals(name, &readings));
    }
    let parent = contract::compile(&parent_source(include_str!("../../cost/src/rows.contract")))
        .unwrap()
        .encode();
    let decoded = decode(&parent);
    let mut readings = vec![];
    for &n in &sizes {
        let mut seen = vec![];
        let observe = |e: &exact_core_engine::CoreEngine<'_>| seen.push(e.table_work());
        rows_op(core(&decoded).unwrap(), n, Op::Parent, observe);
        let c = work(&seen);
        println!("TABLE {}", line(n, "parent-property", &c));
        readings.push((n, c));
    }
    failures.extend(refusals("parent-property", &readings));
    for (op, reply) in [("notes-type", false), ("notes-reply-one", true)] {
        let mut readings = vec![];
        for &n in &sizes {
            let c = counted_notes(n, reply);
            println!("TABLE {}", line(n, op, &c));
            readings.push((n, c));
        }
        failures.extend(refusals(op, &readings));
    }
    for f in &failures {
        println!("LAW {f}");
    }
    assert!(failures.is_empty(), "{} laws fail", failures.len());
}

fn line(n: usize, op: &str, c: &TableCounters) -> serde_json::Value {
    let mut m = serde_json::Map::new();
    m.insert("n".into(), n.into());
    m.insert("op".into(), op.into());
    for name in NAMES {
        m.insert(name.into(), field(c, name).into());
    }
    m.into()
}

/// The laws refuse readings that grow with the list: a press that renders every row, a
/// reply that compares every entry again, an acknowledgement that releases the scene.
#[test]
fn the_laws_refuse_each_seeded_excess() {
    let small = TableCounters {
        rows_rendered: 1,
        rows_reconciled: 1,
        bindings_run: 6,
        keys_compared: 2,
        sites_projected: 1,
        entries_compared: 9,
        acknowledgement_visits: 9,
        bytes_copied: 900,
    };
    let readings = |large: TableCounters| vec![(10, small), (10_000, large)];
    assert!(refusals("press-head", &readings(small)).is_empty());
    let seeds = [
        (
            "rows_rendered",
            TableCounters {
                rows_rendered: 10_000,
                ..small
            },
        ),
        (
            "rows_reconciled",
            TableCounters {
                rows_reconciled: 10_000,
                ..small
            },
        ),
        (
            "bindings_run",
            TableCounters {
                bindings_run: 60_000,
                ..small
            },
        ),
        (
            "keys_compared",
            TableCounters {
                keys_compared: 20_000,
                ..small
            },
        ),
        (
            "sites_projected",
            TableCounters {
                sites_projected: 10_000,
                ..small
            },
        ),
        (
            "entries_compared",
            TableCounters {
                entries_compared: 9_000,
                ..small
            },
        ),
        (
            "acknowledgement_visits",
            TableCounters {
                acknowledgement_visits: 9_000,
                ..small
            },
        ),
        (
            "bytes_copied",
            TableCounters {
                bytes_copied: 900_000,
                ..small
            },
        ),
    ];
    for (name, large) in seeds {
        let refused = refusals("press-head", &readings(large));
        assert_eq!(refused.len(), 1, "{name}: {refused:?}");
        assert!(refused[0].contains(name), "{refused:?}");
    }
    let reply = |keys| TableCounters {
        keys_compared: keys,
        ..small
    };
    assert!(refusals("reply-one-head", &readings(reply(20_016))).is_empty());
    assert_eq!(
        refusals("reply-one-head", &readings(reply(30_000))).len(),
        1
    );
}

/// The Rows plan with a second region beside its rows, so that the region is no longer the
/// root's only content and every turn renders it whole: the press laws refuse it.
fn whole_region_plan() -> Vec<u8> {
    let src = include_str!("../../cost/src/rows.contract");
    let rows = "      for item in list key=item.id\n        Counter(item=item)\n";
    assert_eq!(src.matches(rows).count(), 1, "the row loop is the anchor");
    let seeded = format!("{rows}      if true\n        text \"seeded\"\n");
    contract::compile(&src.replace(rows, &seeded))
        .unwrap()
        .encode()
}

#[test]
#[ignore = "development counters; the seeded plan renders its region whole"]
fn the_laws_refuse_a_region_rendered_whole() {
    assert!(cfg!(debug_assertions), "counting is development-only");
    let plan = whole_region_plan();
    let decoded = decode(&plan);
    let mut readings = vec![];
    for n in [10, 1_000] {
        let mut seen = vec![];
        let observe = |e: &exact_core_engine::CoreEngine<'_>| seen.push(e.table_work());
        rows_op(core(&decoded).unwrap(), n, Op::Press(0), observe);
        readings.push((n, work(&seen)));
    }
    let refused = refusals("press-head", &readings);
    println!("SEED {refused:?}");
    assert!(
        refused.iter().any(|r| r.contains("rows_rendered")),
        "{refused:?}"
    );
    assert!(
        refused.iter().any(|r| r.contains("rows_reconciled")),
        "{refused:?}"
    );
}
