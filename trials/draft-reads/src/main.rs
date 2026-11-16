use draft_reads::{population, scan};
use std::io::Write as _;

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_default();
    match mode.as_str() {
        "scan" => {
            let c = scan::census(population::entries());
            let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("flagged.jsonl");
            let mut f = std::fs::File::create(&out).expect("create");
            for r in c.rows.iter().filter(|r| {
                !r.act.found.flags.is_empty()
                    || !r.act.work.temporary.is_empty()
                    || !r.act.work.recomputed.is_empty()
            }) {
                writeln!(f, "{}", scan::row_json(r)).expect("write");
            }
            for (source, t) in &c.tally {
                println!(
                    "{source}: {} entries, {} accepted, {} refused late and counted, {} actions, {} not fully expanded, refused {:?}",
                    t.entries, t.accepted, t.late, t.actions, t.unexpanded, t.refused
                );
            }
            for (name, t) in scan::summary(&c.rows) {
                println!("-- {name}");
                for (label, (acts, sites)) in t {
                    println!("   {label}: {acts} actions, {sites} sites");
                }
            }
            for (entry, task, slot) in &c.sequenced {
                println!("sequenced: {entry}: task {task} on {slot}");
            }
            println!("entries declaring `old`: {:?}", c.old_names);
            println!(
                "compiler read-after-assign warnings: {}, entries at the warning cap: {}",
                c.warned.len(),
                c.capped
            );
            let mut tool = std::collections::BTreeSet::new();
            for r in &c.rows {
                for fl in &r.act.found.flags {
                    if fl.via == draft_reads::analysis::Via::Direct {
                        tool.insert(population::at(&r.names, fl.read));
                    }
                }
            }
            for w in c.warned.difference(&tool) {
                println!("warned, not flagged: {w}");
            }
            for t in tool.difference(&c.warned) {
                println!("flagged direct, not warned: {t}");
            }
        }
        "sample" => {
            let c = scan::census(population::entries());
            let hash = |k: &str| {
                k.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
                    (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
                })
            };
            let flagged: Vec<&scan::Row> = c
                .rows
                .iter()
                .filter(|r| !r.act.found.flags.is_empty())
                .collect();
            let mut unflagged: Vec<&scan::Row> = c
                .rows
                .iter()
                .filter(|r| {
                    r.act.found.flags.is_empty() && r.act.statements >= 2 && r.text.contains(" = ")
                })
                .collect();
            unflagged.sort_by_key(|r| hash(&r.act.key));
            for (label, rows) in [
                ("FLAGGED", flagged),
                ("UNFLAGGED", unflagged.into_iter().take(30).collect()),
            ] {
                for r in rows {
                    println!("==== {label} {} ({})", r.act.key, r.act.component);
                    println!("{}", r.text);
                    for d in scan::describe(&r.act) {
                        println!("  -> {d}");
                    }
                }
            }
        }
        "run" => {
            let c = scan::census(population::entries());
            let mut tally: std::collections::BTreeMap<String, usize> = Default::default();
            let wanted: std::collections::BTreeSet<&str> = c
                .rows
                .iter()
                .filter(|r| scan::differs(&r.act))
                .map(|r| r.entry.as_str())
                .collect();
            for e in population::entries()
                .into_iter()
                .filter(|e| wanted.contains(e.name.as_str()))
            {
                let Ok((file, _)) = population::load(&e) else {
                    continue;
                };
                for r in c
                    .rows
                    .iter()
                    .filter(|r| r.entry == e.name && scan::differs(&r.act))
                {
                    let outcome = run_one(&e, &file, r);
                    println!("{}: {outcome}", r.act.key);
                    *tally
                        .entry(outcome.split(':').next().unwrap_or("").to_string())
                        .or_default() += 1;
                }
            }
            println!("{tally:?}");
        }
        _ => {
            eprintln!("use: draft-reads scan | sample | run");
            std::process::exit(2);
        }
    }
    population::unstage();
}

/// Rewrite one action to the draft rule and compare the two runs.
fn run_one(e: &population::Entry, file: &contract_syntax::File, r: &scan::Row) -> String {
    let flags: Vec<_> = r
        .act
        .found
        .flags
        .iter()
        .filter(|f| f.could_differ())
        .cloned()
        .collect();
    let draft =
        match draft_reads::rewrite::rewrite(&e.text, file, &r.act.component, &r.act.name, &flags) {
            Ok(t) => t,
            Err(why) => return format!("not run: {why}"),
        };
    let path = e.path.as_deref();
    let before = match draft_reads::rewrite::observe(&e.name, &e.text, path) {
        Ok(o) => o,
        Err(why) => return format!("not run: original: {why}"),
    };
    let after = match draft_reads::rewrite::observe(&e.name, &draft, path) {
        Ok(o) => o,
        Err(why) => return format!("refused: {}", why.lines().next().unwrap_or("")),
    };
    match before.iter().zip(&after).position(|(a, b)| a != b) {
        Some(i) => format!("differs: snapshot `{}`, draft `{}`", before[i], after[i]),
        None if before.len() != after.len() => "differs: in length".into(),
        None => {
            let probed = draft_reads::rewrite::probe(&e.text, file, &r.act.component, &r.act.name)
                .and_then(|t| draft_reads::rewrite::observe(&e.name, &t, path).ok());
            match probed {
                Some(p) if p != before => "same: reached by its script".into(),
                Some(_) => "same: not reached by its script".into(),
                None => "same: reach unknown".into(),
            }
        }
    }
}
