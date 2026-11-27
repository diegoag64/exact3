//! Reduces each differing development document to a smaller one that keeps
//! the same first difference, and clusters the reductions. Held-out cases are
//! never printed, reduced or compared here.
use crate::{
    browser::Browser,
    captures::{atomic_write, data_path, hex, load, render_frames, Expected, BATCH},
    document::Node,
    engine::{read, Reading},
    generate::{generate, Set},
    geometry::{compare, Difference, Frames},
    property::{Css, Kind},
};
use exact_layout::Display;
use std::{collections::BTreeMap, fmt::Write, fs};

pub struct Reduced {
    document: Node,
    expected: Frames,
    actual: Frames,
    difference: Difference,
}

impl Reduced {
    fn measure(document: Node, expected: Frames) -> Result<Option<Self>, String> {
        let (actual, difference) = match read(&document)? {
            Reading::Frames(actual) => match compare(&expected, &actual) {
                Some(difference) => (actual, difference),
                None => return Ok(None),
            },
            Reading::Fragments { node, count } => (
                vec![],
                Difference {
                    node,
                    edge: "fragments",
                    expected: Some(i32::from(expected[node].is_some())),
                    actual: Some(count as i32),
                },
            ),
            Reading::Refused(_) | Reading::Trapped(_) => return Ok(None),
        };
        Ok(Some(Self {
            document,
            expected,
            actual,
            difference,
        }))
    }

    fn witness(&self) -> Witness {
        let d = self.difference;
        let mut rows = Vec::new();
        visit_with_parent(&self.document, Display::Block, &mut rows);
        let (node, parent) = rows[d.node];
        Witness {
            id: node.reduction_id,
            display: node.display(),
            parent,
            edge: d.edge,
            change: change(d),
        }
    }

    fn output(&self, rule: &str) -> String {
        format!(
            "{}\t{rule}\t{}\t{}\t{}",
            self.difference,
            self.document.html(),
            compact_frames(&self.expected),
            compact_frames(&self.actual),
        )
    }
}

/// The difference's sign and magnitude: the engine's value less the browser's,
/// or both presences where one side has no box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Delta(i64),
    Presence(Option<i32>, Option<i32>),
}

fn change(d: Difference) -> Change {
    match (d.expected, d.actual) {
        (Some(expected), Some(actual)) if d.edge != "box" && d.edge != "fragments" => {
            Change::Delta(i64::from(actual) - i64::from(expected))
        }
        (expected, actual) => Change::Presence(expected, actual),
    }
}

/// What a reduction must keep: the first difference's box, its display and
/// formatting context, its field, and its sign and magnitude.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Witness {
    id: usize,
    display: Display,
    parent: Display,
    edge: &'static str,
    change: Change,
}

fn visit<'a>(node: &'a Node, rows: &mut Vec<&'a Node>) {
    rows.push(node);
    for child in &node.children {
        visit(child, rows);
    }
}

fn visit_with_parent<'a>(node: &'a Node, parent: Display, rows: &mut Vec<(&'a Node, Display)>) {
    rows.push((node, parent));
    let display = node.display();
    let context = if display == Display::Contents {
        parent
    } else {
        display
    };
    for child in &node.children {
        visit_with_parent(child, context, rows);
    }
}

fn alignment_in_scope(node: &Node, parent: Display) -> bool {
    let display = node.display();
    let grid = matches!(display, Display::Grid | Display::InlineGrid);
    let grid_item = matches!(parent, Display::Grid | Display::InlineGrid);
    let flex = matches!(display, Display::Flex | Display::InlineFlex);
    node.properties
        .iter()
        .all(|property| match property.kind() {
            Kind::JustifyItems => grid,
            Kind::JustifySelf => grid_item,
            Kind::AlignContent => grid || flex,
            _ => true,
        })
}

fn number(node: &mut Node, next: &mut usize) {
    node.reduction_id = *next;
    *next += 1;
    for child in &mut node.children {
        number(child, next);
    }
}

fn score(document: &Node) -> (usize, usize, usize, usize) {
    let mut nodes = Vec::new();
    visit(document, &mut nodes);
    let properties = nodes.iter().map(|n| n.properties.len()).sum();
    let text_bytes = nodes.iter().map(|n| n.text.len()).sum();
    (nodes.len(), properties, text_bytes, document.html().len())
}

fn find_mut(document: &mut Node, id: usize) -> Option<&mut Node> {
    if document.reduction_id == id {
        return Some(document);
    }
    document
        .children
        .iter_mut()
        .find_map(|child| find_mut(child, id))
}

fn collect_candidates(document: &Node, witness: Witness) -> Vec<Node> {
    let target = witness.id;
    let mut nodes = Vec::new();
    visit(document, &mut nodes);
    let mut edits = Vec::new();
    for node in nodes {
        let mut edit = |change: &dyn Fn(&mut Node)| {
            let mut next = document.clone();
            change(find_mut(&mut next, node.reduction_id).unwrap());
            edits.push(next);
        };
        if node.children.len() > 1 {
            edit(&|n| n.children.clear());
        }
        for (i, child) in node.children.iter().enumerate() {
            edit(&|n| {
                n.children.remove(i);
            });
            if !child.children.is_empty() && child.reduction_id != target {
                edit(&|n| {
                    let child = n.children.remove(i);
                    n.children.splice(i..i, child.children);
                });
            }
        }
        if node.properties.len() > 1 {
            edit(&|n| n.properties.clear());
        }
        for (i, property) in node.properties.iter().enumerate() {
            edit(&|n| {
                n.properties.remove(i);
            });
            for simple in property.simpler() {
                edit(&|n| n.properties[i] = simple.clone());
            }
        }
        if !node.text.is_empty() {
            edit(&|n| n.text.clear());
            for (i, _) in node.text.char_indices() {
                edit(&|n| {
                    n.text.remove(i);
                });
            }
            if node.text != "X" {
                edit(&|n| n.text = "X".into());
            }
        }
    }
    let current = score(document);
    edits.retain(|candidate| {
        let mut nodes = Vec::new();
        visit_with_parent(candidate, Display::Block, &mut nodes);
        nodes.iter().any(|&(node, parent)| {
            node.reduction_id == target
                && node.display() == witness.display
                && parent == witness.parent
        }) && nodes
            .iter()
            .all(|&(node, parent)| alignment_in_scope(node, parent))
            && score(candidate) <= current
    });
    edits.sort_by_cached_key(score);
    edits.dedup();
    edits
}

fn minimize(
    browser: &mut Browser,
    mut current: Reduced,
    captures: &mut usize,
) -> Result<Reduced, String> {
    let witness = current.witness();
    loop {
        let candidates = collect_candidates(&current.document, witness);
        let mut next = None;
        for batch in candidates.chunks(BATCH) {
            let documents: Vec<_> = batch.iter().collect();
            let geometry = browser.capture(&documents)?;
            *captures += geometry.len();
            for (document, frames) in batch.iter().cloned().zip(geometry) {
                if let Some(reading) = Reduced::measure(document, frames)? {
                    if reading.witness() == witness {
                        next = Some(reading);
                        break;
                    }
                }
            }
            if next.is_some() {
                break;
            }
        }
        match next {
            Some(next) => current = next,
            None => return Ok(current),
        }
    }
}

/// The reduced tree with every declaration's value.
fn shape(node: &Node, output: &mut String) {
    output.push_str(&node.display().css());
    if !node.text.is_empty() {
        output.push_str("+text");
    }
    output.push('[');
    let declarations: Vec<_> = node
        .properties
        .iter()
        .filter(|p| p.kind() != Kind::Display)
        .map(|p| {
            let (name, value) = p.declaration();
            format!("{name}:{value}")
        })
        .collect();
    output.push_str(&declarations.join(";"));
    output.push(']');
    if !node.children.is_empty() {
        output.push('(');
        for (i, child) in node.children.iter().enumerate() {
            if i != 0 {
                output.push(',');
            }
            shape(child, output);
        }
        output.push(')');
    }
}

fn cluster(reduced: &Reduced) -> String {
    let mut key = String::new();
    shape(&reduced.document, &mut key);
    let d = reduced.difference;
    match change(d) {
        Change::Delta(delta) => write!(key, "/{}:{}{delta:+}", d.node, d.edge),
        Change::Presence(..) => write!(key, "/{}:{}", d.node, d.edge),
    }
    .unwrap();
    key
}

fn compact_frames(frames: &Frames) -> String {
    render_frames(frames).replace('\t', " ")
}

fn dev_case(seed: u64) -> Result<Frames, String> {
    if !Set::Development.seeds().contains(&seed) {
        return Err("Choose a seed from the development range 0–2999".into());
    }
    match load(Set::Development)?.swap_remove(seed as usize) {
        (_, Expected::Frames(frames)) => Ok(frames),
        (_, Expected::Digest(_)) => Err("the development store holds frames".into()),
    }
}

pub fn inspect(seed: u64) -> Result<(), String> {
    let expected = dev_case(seed)?;
    let doc = generate(seed);
    println!("{}\nChrome  {}", doc.html(), compact_frames(&expected));
    match read(&doc)? {
        Reading::Frames(actual) => {
            println!("Engine  {}", compact_frames(&actual));
            if let Some(difference) = compare(&expected, &actual) {
                println!("Differs {difference}");
            } else {
                println!("Matched");
            }
        }
        Reading::Fragments { node, count } => println!("Differs: {count} fragments for box {node}"),
        Reading::Refused(reason) => println!("Refused {reason}"),
        Reading::Trapped(reason) => println!("Trapped {reason}"),
    }
    Ok(())
}

pub fn one(seed: u64) -> Result<(), String> {
    let expected = dev_case(seed)?;
    let mut browser = Browser::start()?;
    let mut captures = 0;
    let row = reduce_seed(&mut browser, seed, &expected, &mut captures)?;
    let reduced =
        row.ok_or_else(|| format!("Development seed {seed} has no geometry difference to reduce"))?;
    println!(
        "{}\n{} browser candidates",
        reduced.output("").replace('\t', "\n"),
        captures
    );
    Ok(())
}

fn reduce_seed(
    browser: &mut Browser,
    seed: u64,
    stored: &Frames,
    captures: &mut usize,
) -> Result<Option<Reduced>, String> {
    let mut document = generate(seed);
    number(&mut document, &mut 0);
    let Some(initial) = Reduced::measure(document, stored.clone())? else {
        return Ok(None);
    };
    let fresh = browser.capture(&[&initial.document])?.pop().unwrap();
    if let Some(diff) = compare(stored, &fresh) {
        return Err(format!(
            "Development seed {seed} drifted before reduction: {diff}"
        ));
    }
    minimize(browser, initial, captures).map(Some)
}

const REDUCER: &str = include_str!("reduce.rs");
const CLUSTERS: &str = "development-clusters.tsv";
const RULES: &str = "cluster-rules.tsv";

fn read_data(name: &str) -> Result<String, String> {
    fs::read_to_string(data_path(name)).map_err(|e| format!("read {name}: {e}"))
}

/// The inputs the cluster file was made from, by digest: the development
/// ledger, this reducer, the rule table and the capture generation.
fn binding(ledger: &str) -> Result<String, String> {
    let generation = read_data("development.frames")?
        .lines()
        .next()
        .and_then(|header| header.split("generation ").nth(1))
        .and_then(|rest| rest.split(';').next())
        .ok_or("the development captures have no generation")?
        .to_owned();
    Ok(format!(
        "ledger {}; reducer {}; rules {}; generation {generation}",
        hex(ledger),
        hex(REDUCER),
        hex(read_data(RULES)?),
    ))
}

const COLUMNS: &str = "# count\tshape\tdevelopment seed\tfirst difference\trule\tminimal document\tChrome frames\tengine frames\n";

fn rules() -> Result<BTreeMap<String, String>, String> {
    Ok(read_data(RULES)?
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('\t'))
        .map(|(shape, rule)| (shape.to_owned(), rule.to_owned()))
        .collect())
}

pub fn all() -> Result<(), String> {
    let mut browser = Browser::start()?;
    let rules = rules()?;
    let mut clusters: BTreeMap<String, (usize, u64, Reduced)> = BTreeMap::new();
    let mut cases = 0;
    let mut candidates = 0;
    for (seed, stored) in load(Set::Development)? {
        let Expected::Frames(stored) = stored else {
            return Err("the development store holds frames".into());
        };
        if let Some(reduced) = reduce_seed(&mut browser, seed, &stored, &mut candidates)? {
            cases += 1;
            let entry = clusters.entry(cluster(&reduced));
            match entry {
                std::collections::btree_map::Entry::Vacant(slot) => {
                    slot.insert((1, seed, reduced));
                }
                std::collections::btree_map::Entry::Occupied(mut slot) => {
                    let (count, old_seed, smallest) = slot.get_mut();
                    *count += 1;
                    if score(&reduced.document) < score(&smallest.document) {
                        *old_seed = seed;
                        *smallest = reduced;
                    }
                }
            }
        }
    }
    let mut clusters: Vec<_> = clusters.into_iter().collect();
    clusters.sort_by(|(a, (n, _, _)), (b, (m, _, _))| m.cmp(n).then_with(|| a.cmp(b)));
    let mut body = String::from(COLUMNS);
    println!(
        "Reduced {cases} cases into {} clusters from {candidates} candidate captures",
        clusters.len()
    );
    for (shape, (count, seed, smallest)) in clusters {
        let rule = rules.get(&shape).map_or("unattributed", String::as_str);
        writeln!(body, "{count}\t{shape}\t{seed}\t{}", smallest.output(rule)).unwrap();
    }
    let ledger = read_data("development.tsv")?;
    let header = format!(
        "# layout corpus clusters; {}; body {}",
        binding(&ledger)?,
        hex(&body)
    );
    atomic_write(&data_path(CLUSTERS), &format!("{header}\n{body}"))
}

/// Checks the cluster file against what it was made from: the digests, its
/// own body, a count per differing development case and a rule per cluster.
pub fn verify_clusters(file: &str, ledger: &str) -> Result<(), String> {
    let (header, body) = file
        .split_once('\n')
        .ok_or("the cluster file has no header")?;
    let expected = format!(
        "# layout corpus clusters; {}; body {}",
        binding(ledger)?,
        hex(body)
    );
    if header != expected {
        return Err(format!(
            "the cluster file is not bound to the current ledger, reducer, rules and captures, or was edited; run `cluster`\n  {header}\n  {expected}"
        ));
    }
    let differing: BTreeMap<u64, &str> = ledger
        .lines()
        .filter_map(|line| {
            let fields: Vec<_> = line.split('\t').collect();
            (fields.len() > 2 && fields[2] == "differs")
                .then(|| Some((fields[0].parse().ok()?, fields[1])))
                .flatten()
        })
        .collect();
    let mut total = 0;
    for line in body.lines().skip(1) {
        let fields: Vec<_> = line.split('\t').collect();
        let [count, _, seed, _, rule, ..] = fields[..] else {
            return Err(format!("a cluster row has too few fields: {line}"));
        };
        total += count
            .parse::<usize>()
            .map_err(|_| format!("bad count: {line}"))?;
        let seed: u64 = seed.parse().map_err(|_| format!("bad seed: {line}"))?;
        if !differing.contains_key(&seed) {
            return Err(format!(
                "representative seed {seed} does not differ in the ledger"
            ));
        }
        if rule.is_empty() {
            return Err(format!(
                "cluster of seed {seed} has no rule or `unattributed`"
            ));
        }
    }
    if total != differing.len() {
        return Err(format!(
            "the clusters hold {total} cases; the ledger has {} differing",
            differing.len()
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "reduce_tests.rs"]
mod tests;
