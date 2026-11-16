//! Trial lines aggregated into the table LLP 1172.013 §6 Q9's rule reads.

use serde_json::Value;
use std::collections::BTreeMap;

fn scored(l: &Value) -> bool {
    matches!(l["outcome"].as_str(), Some("pass" | "fail"))
}

fn first_defect(l: &Value) -> bool {
    scored(l) && !l["pass_first"].as_bool().unwrap_or(false)
}

/// The table, as text.
pub fn table(lines: &[Value]) -> String {
    let mut groups: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for line in lines { groups.entry(line["condition"].as_str().unwrap_or("full").into()).or_default().push(line.clone()); }
    let mut out = String::new();
    for (condition, rows) in groups {
        out += &format!("condition {condition}\n");
        let mut authors: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        for row in &rows { authors.entry(row["author"].as_str().unwrap_or("-").into()).or_default().push(row.clone()); }
        for (author, own) in authors { out += &format!("author {author}\n{}\n", group(&own)); }
        out += &format!("all authors, condition {condition}\n{}\n", group(&rows));
    }
    out
}

fn first_class(l: &Value) -> &'static str {
    let f = &l["failures"][0];
    match (f["cause"].as_str(), f["kind"].as_str()) {
        (Some("read-after-write"), Some("accept")) => "silent",
        (Some("read-after-write"), Some("compile")) => "refused",
        _ => "other",
    }
}

// Every author must have the same tasks in every arm and seed, without exclusions or duplicates.
fn complete(lines: &[Value]) -> bool {
    use std::collections::BTreeSet;
    let mut cells: BTreeMap<(&str, &str, &str), BTreeSet<&str>> = BTreeMap::new();
    let mut seeds: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for l in lines {
        if !scored(l) { return false; }
        let (a, arm, seed, task) = (l["author"].as_str().unwrap_or("-"), l["arm"].as_str().unwrap_or("?"), l["seed"].as_str().unwrap_or("?"), l["task"].as_str().unwrap_or("?"));
        if !cells.entry((a, arm, seed)).or_default().insert(task) { return false; }
        seeds.entry(a).or_default().insert(seed);
    }
    for (a, repeats) in seeds {
        if repeats.len() < 3 { return false; }
        let Some(reference) = cells.get(&(a, "S", *repeats.first().unwrap())) else { return false; };
        for seed in repeats { for arm in ["S", "D", "E"] {
            if cells.get(&(a, arm, seed)) != Some(reference) { return false; }
        } }
    }
    !lines.is_empty()
}

fn group(lines: &[Value]) -> String {
    let mut out = String::new();
    let arms = ["S", "D", "E"];
    let by = |arm: &'static str| lines.iter().filter(move |l| l["arm"] == arm);
    // Per arm.
    for arm in arms {
        let all: Vec<&Value> = by(arm).collect();
        let s: Vec<&Value> = all.iter().copied().filter(|l| scored(l)).collect();
        let count = |o: &str| all.iter().filter(|l| l["outcome"] == o).count();
        out += &format!(
            "arm {arm}: {} trials, {} scored, {} arm cannot run this, {} author failed\n",
            all.len(),
            s.len(),
            count("cannot-run"),
            count("author-failed")
        );
        if s.is_empty() {
            continue;
        }
        let rate = |v: &[&Value]| {
            if v.is_empty() {
                "-".to_string()
            } else {
                format!("{:.2} ({} of {})", v.iter().filter(|l| first_defect(l)).count() as f64 / v.len() as f64, v.iter().filter(|l| first_defect(l)).count(), v.len())
            }
        };
        let of_kind = |k: &str| s.iter().copied().filter(|l| l["kind"] == k).collect::<Vec<_>>();
        out += &format!(
            "  defects per task at first attempt: {}; read-after-write tasks {}; other tasks {}\n",
            rate(&s),
            rate(&of_kind("read-after-write")),
            rate(&of_kind("other"))
        );
        let defects: Vec<_> = s.iter().copied().filter(|l| first_defect(l)).collect();
        let classes: Vec<_> = ["silent", "refused", "other"].map(|c| defects.iter().filter(|l| first_class(l) == c).count()).into();
        let recoveries = defects.iter().filter(|l| first_class(l) == "refused" && l["pass"] == true && l["attempts"] == 2).count();
        let repair_total: u64 = s.iter().filter(|l| l["pass"] == true).map(|l| l["attempts"].as_u64().unwrap_or(1) - 1).sum();
        out += &format!("  first-attempt silent / refused / other: {} / {} / {}; repairs to pass total: {repair_total}; one-repair recoveries after refusal: {recoveries}\n", classes[0], classes[1], classes[2]);
        let passed: Vec<&&Value> = s.iter().filter(|l| l["pass"] == true).collect();
        let repairs: f64 = passed.iter().map(|l| l["attempts"].as_f64().unwrap_or(1.0) - 1.0).sum();
        out += &format!(
            "  passed: {} of {}; repairs to pass: {} (mean over passing trials)\n",
            passed.len(),
            s.len(),
            if passed.is_empty() { "-".into() } else { format!("{:.2}", repairs / passed.len() as f64) }
        );
        let mut causes: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for l in &s {
            for f in l["failures"].as_array().into_iter().flatten() {
                let k = format!("{} ({})", f["cause"].as_str().unwrap_or("?"), f["kind"].as_str().unwrap_or("?"));
                let e = causes.entry(k).or_default();
                e.0 += 1;
                e.1 += usize::from(f["attempt"] == 1);
            }
        }
        let shown: Vec<String> = causes.iter().map(|(k, (n, first))| format!("{k} {n} ({first} at first attempt)")).collect();
        out += &format!("  failures by cause: {}\n", if shown.is_empty() { "none".into() } else { shown.join("; ") });
    }
    // The spread: per author, each repeat's defects at first attempt over the tasks it ran.
    out += "\nrepeats (first-attempt defects over the tasks each repeat ran):\n";
    let mut cells: BTreeMap<(String, String), BTreeMap<String, (usize, usize)>> = BTreeMap::new();
    for l in lines.iter().filter(|l| scored(l)) {
        let author = l["author"].as_str().unwrap_or("-").to_string();
        let arm = l["arm"].as_str().unwrap_or("?").to_string();
        let seed = l["seed"].as_str().unwrap_or("?").to_string();
        let e = cells.entry((author, arm)).or_default().entry(seed).or_default();
        e.0 += usize::from(first_defect(l));
        e.1 += 1;
    }
    let mut spread_sum = 0.0;
    let mut diff_sum = 0.0;
    let mut compared = 0;
    let authors: Vec<String> = {
        let mut a: Vec<String> = cells.keys().map(|(a, _)| a.clone()).collect();
        a.dedup();
        a
    };
    for author in &authors {
        let mut means = BTreeMap::new();
        let mut ranges = Vec::new();
        for arm in arms {
            let Some(seeds) = cells.get(&(author.clone(), arm.to_string())) else {
                continue;
            };
            let totals: Vec<usize> = seeds.values().map(|(d, _)| *d).collect();
            let mean = totals.iter().sum::<usize>() as f64 / totals.len() as f64;
            let range = totals.iter().max().unwrap_or(&0) - totals.iter().min().unwrap_or(&0);
            out += &format!(
                "  author {author}, arm {arm}: {} (mean {mean:.2}, range {range})\n",
                seeds.iter().map(|(s, (d, n))| format!("seed {s}: {d} of {n}")).collect::<Vec<_>>().join(", ")
            );
            means.insert(arm, mean);
            ranges.push(range);
        }
        if let (Some(e), Some(d)) = (means.get("E"), means.get("D")) {
            compared += 1;
            diff_sum += e - d;
            spread_sum += *ranges.iter().max().unwrap_or(&0) as f64;
        }
    }
    let verdict = if compared == 0 {
        "E versus D unmeasured"
    } else if !complete(lines) {
        "incomplete or unmatched repeats; no conclusion"
    } else if diff_sum.abs() > spread_sum {
        if diff_sum > 0.0 { "D shows fewer defects beyond the spread" } else { "E shows fewer defects beyond the spread" }
    } else {
        "within the spread; keep snapshot reads with the refusal"
    };
    out += &format!(
        "\ndecision inputs: defects per repeat, E minus D, summed over authors: {diff_sum:.2}; spread (each author's largest range across three arms, summed): {spread_sum:.0}; {verdict}\n"
    );
    // Per task.
    out += "\nper task: first-attempt passes, passes, mean attempts, cannot run\n";
    let mut tasks: Vec<&str> = lines.iter().filter_map(|l| l["task"].as_str()).collect();
    tasks.sort();
    tasks.dedup();
    for t in tasks {
        let mut row = format!("  {t:<26}");
        for arm in arms {
            let v: Vec<&Value> = by(arm).filter(|l| l["task"] == t).collect();
            let sc: Vec<&&Value> = v.iter().filter(|l| scored(l)).collect();
            let first = sc.iter().filter(|l| l["pass_first"] == true).count();
            let pass = sc.iter().filter(|l| l["pass"] == true).count();
            let att: f64 = sc.iter().map(|l| l["attempts"].as_f64().unwrap_or(0.0)).sum();
            let cannot = v.iter().filter(|l| l["outcome"] == "cannot-run").count();
            row += &format!(
                " {arm}: {first}/{n} {pass}/{n} {:.1} {cannot}  ",
                if sc.is_empty() { 0.0 } else { att / sc.len() as f64 },
                n = sc.len()
            );
        }
        out += row.trim_end();
        out.push('\n');
    }
    out
}
