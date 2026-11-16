//! The census: every authored action of the population, walked once, with
//! the compiler's own `analyze-read-after-assign` warnings beside it.

use crate::analysis::{Flag, Place, Via};
use crate::population::{self, Act, Entry};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// One authored action and the entry it was first reached from.
pub struct Row {
    pub source: &'static str,
    pub entry: String,
    pub path: Option<std::path::PathBuf>,
    pub act: Act,
    pub names: Vec<String>,
    /// The authored action's text.
    pub text: String,
}

/// Per source: entries, accepted entries, refusals by id, distinct actions.
#[derive(Default)]
pub struct Tally {
    pub entries: usize,
    pub accepted: usize,
    /// Refused only at lowering or by the design, and counted.
    pub late: usize,
    pub refused: BTreeMap<String, usize>,
    pub actions: usize,
    pub unexpanded: usize,
}

pub struct Census {
    pub rows: Vec<Row>,
    pub tally: BTreeMap<&'static str, Tally>,
    /// The compiler's read-after-assign warnings: `file:line:col`.
    pub warned: BTreeSet<String>,
    /// Entries whose warnings were cut at the compiler's cap.
    pub capped: usize,
    /// `change` tasks that sequence a second turn after a write: (entry, task, slot).
    pub sequenced: Vec<(String, String, String)>,
    /// Entries that declare a name `old`.
    pub old_names: Vec<String>,
}

pub fn census(entries: Vec<Entry>) -> Census {
    let mut rows: Vec<Row> = Vec::new();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut tally: BTreeMap<&'static str, Tally> = BTreeMap::new();
    let mut warned = BTreeSet::new();
    let mut capped = 0;
    let mut sequenced = Vec::new();
    let mut old_names = Vec::new();
    let root = population::root();
    for e in entries {
        let t = tally.entry(e.source).or_default();
        t.entries += 1;
        let (result, warnings) = match &e.path {
            Some(p) => {
                let (r, w) = contract::compile_path_all_warned(p, false);
                (r.map(|_| ()).map_err(|all| all[0].id.clone()), w)
            }
            None => {
                let (r, w) = contract::compile_warned(&e.text);
                (r.map(|_| ()).map_err(|x| x.id), w)
            }
        };
        // Refused at lowering or by its design file: its actions type-checked.
        let late = |id: &str| id.starts_with("lower-") || id.starts_with("forma-");
        match result {
            Ok(()) => t.accepted += 1,
            Err(id) if late(&id) => {
                t.late += 1;
                *t.refused.entry(id).or_default() += 1;
            }
            Err(id) => {
                if std::env::var_os("DRAFT_READS_REFUSED").is_some() && e.path.is_some() {
                    eprintln!("refused {} {id}", e.name);
                }
                *t.refused.entry(id).or_default() += 1;
                continue;
            }
        }
        if warnings.len() >= 20 {
            capped += 1;
        }
        for w in warnings
            .iter()
            .filter(|w| w.id == "analyze-read-after-assign")
        {
            let file = w
                .file
                .as_ref()
                .map(|f| match &e.alias {
                    Some((dir, real)) if f.starts_with(dir) => {
                        format!("{real}/{}", f.strip_prefix(dir).unwrap().display())
                    }
                    _ => f.strip_prefix(&root).unwrap_or(f).display().to_string(),
                })
                .unwrap_or_else(|| e.name.clone());
            warned.insert(format!("{file}:{}:{}", w.span.line, w.span.col));
        }
        let Ok((file, names)) = population::load(&e) else {
            t.unexpanded += 1;
            continue;
        };
        let (seq, old) = population::program_facts(&file);
        for (task, slot) in seq {
            if !sequenced
                .iter()
                .any(|x: &(String, String, String)| x.1 == task && x.0 == e.name)
            {
                sequenced.push((e.name.clone(), task, slot));
            }
        }
        if old {
            old_names.push(e.name.clone());
        }
        let (acts, errors) = population::actions(&file, &names, crate::analysis::Seed::None);
        if !errors.is_empty() {
            t.unexpanded += 1;
        }
        for act in acts {
            match seen.get(&act.key) {
                Some(&i) => {
                    let into = &mut rows[i].act.found;
                    for f in act.found.flags {
                        if !into
                            .flags
                            .iter()
                            .any(|x| x.read == f.read && x.write == f.write)
                        {
                            into.flags.push(f);
                        }
                    }
                }
                None => {
                    t.actions += 1;
                    seen.insert(act.key.clone(), rows.len());
                    let (src, a, b) = act.lines;
                    let file_text = match src {
                        0 => e.text.clone(),
                        _ => std::fs::read_to_string(root.join(&names[src as usize]))
                            .unwrap_or_default(),
                    };
                    let text = file_text
                        .lines()
                        .skip(a as usize - 1)
                        .take((b - a + 1) as usize)
                        .collect::<Vec<_>>()
                        .join("\n");
                    rows.push(Row {
                        text,
                        source: e.source,
                        entry: e.name.clone(),
                        path: e.path.clone(),
                        act,
                        names: names.clone(),
                    });
                }
            }
        }
    }
    Census {
        rows,
        tally,
        warned,
        capped,
        sequenced,
        old_names,
    }
}

/// The classes a flag belongs to.
pub fn classes(f: &Flag) -> Vec<&'static str> {
    let mut c = vec![match f.via {
        Via::Direct => "direct",
        Via::Derive(_) | Via::ChildDerive(_) => "derive",
        Via::Substituted => "substituted",
    }];
    if f.in_condition || f.place == Place::Condition {
        c.push("condition");
    }
    if f.across_call {
        c.push("call");
    }
    if f.in_callback {
        c.push("callback");
    }
    c.push(if f.sure { "sure" } else { "may" });
    c
}

/// Whether any flag of the action could change its observable result.
pub fn differs(a: &Act) -> bool {
    a.found.flags.iter().any(Flag::could_differ)
}

pub fn row_json(r: &Row) -> Value {
    let at = |s| population::at(&r.names, s);
    let flags: Vec<Value> = r
        .act
        .found
        .flags
        .iter()
        .map(|f| {
            json!({
                "slot": f.slot,
                "via": format!("{:?}", f.via),
                "place": format!("{:?}", f.place),
                "classes": classes(f),
                "field_unchanged": f.field_unchanged,
                "exclusive": f.exclusive,
                "dead": f.dead,
                "could_differ": f.could_differ(),
                "read": at(f.read),
                "write": at(f.write),
            })
        })
        .collect();
    json!({
        "key": r.act.key,
        "source": r.source,
        "entry": r.entry,
        "component": r.act.component,
        "action": r.act.name,
        "statements": r.act.statements,
        "flags": flags,
        "self_updates": r.act.found.self_updates.len(),
        "double_writes": r.act.found.double_writes.iter().map(|d| json!([d.0, at(d.1), at(d.2), d.3])).collect::<Vec<_>>(),
        "capture_after_call": r.act.found.capture_after_call.iter().map(|s| at(*s)).collect::<Vec<_>>(),
        "temporary": r.act.work.temporary.iter().map(|s| at(*s)).collect::<Vec<_>>(),
        "recomputed": r.act.work.recomputed.iter().map(|s| at(*s)).collect::<Vec<_>>(),
        "keeping": keeping(r),
        "text": if r.act.found.flags.is_empty() && r.act.work.temporary.is_empty() && r.act.work.recomputed.is_empty() {
            ""
        } else {
            r.text.as_str()
        },
        "differs": differs(&r.act),
    })
}

/// One line per finding of `a`, in a canonical form the fixtures compare.
pub fn describe(a: &Act) -> std::collections::BTreeSet<String> {
    let short = |s: &str| s.split(['#', '@']).next().unwrap_or(s).to_string();
    let mut out = std::collections::BTreeSet::new();
    for f in &a.found.flags {
        let via = match &f.via {
            Via::Direct => "direct".to_string(),
            Via::Derive(d) => format!("derive({})", short(d)),
            Via::ChildDerive(d) => format!("child-derive({})", short(d)),
            Via::Substituted => "substituted".to_string(),
        };
        let place = match &f.place {
            Place::Assign(t) => format!("assign({})", short(t)),
            Place::Effect(e) => format!("effect({})", short(e)),
            Place::Let(t) => format!("let({})", short(t)),
            Place::Condition => "condition".to_string(),
        };
        let mut tags = vec![if f.sure { "sure" } else { "may" }];
        if f.across_call {
            tags.push("call");
        }
        if f.in_condition {
            tags.push("in-condition");
        }
        if f.in_callback {
            tags.push("callback");
        }
        let outcome = if f.dead {
            "dead"
        } else if f.exclusive {
            "exclusive"
        } else if f.field_unchanged {
            "unchanged"
        } else {
            "differs"
        };
        out.insert(format!(
            "{} {} {} {} {}",
            f.slot,
            via,
            place,
            tags.join(","),
            outcome
        ));
    }
    if !a.found.self_updates.is_empty() {
        out.insert(format!("self-updates {}", a.found.self_updates.len()));
    }
    for d in &a.found.double_writes {
        out.insert(format!(
            "double {} {}",
            d.0,
            if d.3 { "sure" } else { "may" }
        ));
    }
    if !a.found.capture_after_call.is_empty() {
        out.insert("capture-after-call".to_string());
    }
    out
}

/// The census by class: (label, actions, read sites), per source and in total.
pub fn summary(rows: &[Row]) -> Vec<(String, BTreeMap<String, (usize, usize)>)> {
    let mut sources: Vec<&str> = rows.iter().map(|r| r.source).collect();
    sources.dedup();
    let mut sets: Vec<(String, Vec<&Row>)> = vec![("all".into(), rows.iter().collect())];
    let mut seen = BTreeSet::new();
    for s in sources {
        if seen.insert(s) {
            sets.push((s.into(), rows.iter().filter(|r| r.source == s).collect()));
        }
    }
    let mut out = Vec::new();
    for (name, rs) in sets {
        let mut t: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        let mut add = |label: &str, n: usize| {
            if n > 0 {
                let e = t.entry(label.to_string()).or_default();
                e.0 += 1;
                e.1 += n;
            }
        };
        for r in rs {
            let f = &r.act.found;
            add("0 actions", 1);
            add("0 actions that assign", usize::from(f.writes > 0));
            add("1 flagged", f.flags.len());
            for class in [
                "direct",
                "derive",
                "substituted",
                "condition",
                "call",
                "callback",
                "sure",
                "may",
            ] {
                add(
                    &format!("2 {class}"),
                    f.flags
                        .iter()
                        .filter(|x| classes(x).contains(&class))
                        .count(),
                );
            }
            add(
                "3 could differ",
                f.flags.iter().filter(|x| x.could_differ()).count(),
            );
            add("3 dead", f.flags.iter().filter(|x| x.dead).count());
            add(
                "3 exclusive",
                f.flags.iter().filter(|x| x.exclusive).count(),
            );
            add(
                "3 field unchanged",
                f.flags.iter().filter(|x| x.field_unchanged).count(),
            );
            add("4 self-update", f.self_updates.len());
            add(
                "4 two writes, sure",
                f.double_writes.iter().filter(|d| d.3).count(),
            );
            add(
                "4 two writes, may",
                f.double_writes.iter().filter(|d| !d.3).count(),
            );
            add("4 capture after call", f.capture_after_call.len());
            add(
                "5 read of own write in the action's text",
                f.flags
                    .iter()
                    .filter(|x| x.via == Via::Direct && !x.across_call)
                    .count(),
            );
            let shapes = keeping(r);
            add(
                "6 old(): every read local",
                usize::from(!shapes.is_empty() && shapes.iter().all(|s| *s == "local")),
            );
            for s in ["local", "derive", "callee"] {
                add(
                    &format!("6 old() at a {s} read"),
                    shapes.iter().filter(|x| **x == s).count(),
                );
            }
            add("7 workaround: temporary", r.act.work.temporary.len());
            add("7 workaround: recomputed", r.act.work.recomputed.len());
        }
        out.push((name, t));
    }
    out
}

/// For each read that could differ, where `old(…)` must go to keep today's
/// meaning: at the read in the action's own text (`local`), at a read of a
/// derive (`derive`: `old(d)` if `old` takes a derive, else the derive's
/// body with `old` on its slots), or in a callee's text (`callee`).
pub fn keeping(r: &Row) -> Vec<&'static str> {
    let (src, a, b) = r.act.lines;
    r.act
        .found
        .flags
        .iter()
        .filter(|f| f.could_differ())
        .map(|f| match f.via {
            Via::Derive(_) | Via::ChildDerive(_) => "derive",
            _ if f.read.source_id == src && a <= f.read.line && f.read.line <= b => "local",
            _ => "callee",
        })
        .collect()
}
