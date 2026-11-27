//! Re-runs each cluster's smallest document in the engine, so the cluster
//! file's engine frames and first differences cannot go stale while the
//! ledgers still pass. A representative holds only declarations the
//! generator writes or the reducer puts in their place, so it is read back
//! through the same typed rows.
use crate::{
    captures::{parse_frames, render_frames},
    document::Node,
    engine::{read, Reading},
    generate::{generate, Set},
    geometry::compare,
    property::Property,
};
use std::collections::BTreeMap;

/// Every declaration the generator and reducer can write, by its text.
fn declarations() -> BTreeMap<String, Property> {
    fn collect(node: &Node, rows: &mut BTreeMap<String, Property>) {
        let mut pending = node.properties.clone();
        while let Some(property) = pending.pop() {
            pending.extend(property.simpler());
            let (name, value) = property.declaration();
            rows.insert(format!("{name}:{value}"), property);
        }
        for child in &node.children {
            collect(child, rows);
        }
    }
    let mut rows = BTreeMap::new();
    for set in [Set::Development, Set::HeldOut] {
        for seed in set.seeds() {
            collect(&generate(seed), &mut rows);
        }
    }
    rows
}

/// Reads back a document `Node::html` wrote.
fn parse(html: &str, rows: &BTreeMap<String, Property>) -> Result<Node, String> {
    fn node<'a>(
        rest: &mut &'a str,
        index: &mut usize,
        rows: &BTreeMap<String, Property>,
    ) -> Result<Node, String> {
        let open = format!("<div data-box=\"{index}\"");
        *rest = rest
            .strip_prefix(open.as_str())
            .ok_or_else(|| format!("expected box {index}"))?;
        *index += 1;
        let mut document = Node::default();
        if let Some(style) = rest.strip_prefix(" style=\"") {
            let end = style.find('"').ok_or("unterminated style")?;
            for declaration in style[..end].split(';') {
                let property = rows
                    .get(declaration)
                    .ok_or_else(|| format!("unknown declaration {declaration}"))?;
                document.set(property.clone());
            }
            *rest = &style[end + 1..];
        }
        *rest = rest.strip_prefix('>').ok_or("unterminated tag")?;
        let text_end = rest.find('<').ok_or("unterminated box")?;
        document.text = rest[..text_end]
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&");
        *rest = &rest[text_end..];
        while rest.starts_with("<div") {
            document.children.push(node(rest, index, rows)?);
        }
        *rest = rest.strip_prefix("</div>").ok_or("expected </div>")?;
        Ok(document)
    }
    let mut rest = html;
    let document = node(&mut rest, &mut 0, rows)?;
    if !rest.is_empty() || document.html() != html {
        return Err("the document does not read back as written".into());
    }
    Ok(document)
}

/// Every cluster row's document, re-run: its engine frames and first
/// difference must be the stored ones.
pub fn verify(clusters: &str) -> Result<usize, String> {
    let rows = declarations();
    let mut checked = 0;
    let mut failures = Vec::new();
    for line in clusters.lines().filter(|line| !line.starts_with('#')) {
        let fields: Vec<_> = line.split('\t').collect();
        let [_, _, seed, difference, _, html, chrome, engine] = fields[..] else {
            return Err(format!("a cluster row has the wrong fields: {line}"));
        };
        let result = (|| {
            let document = parse(html, &rows)?;
            let seed: u64 = seed.parse().map_err(|_| "bad seed")?;
            let chrome = parse_frames(seed, chrome.split(' '))?;
            let (frames, first) = match read(&document)? {
                Reading::Frames(actual) => (
                    render_frames(&actual).replace('\t', " "),
                    compare(&chrome, &actual).map(|d| d.to_string()),
                ),
                Reading::Fragments { node, count } => (
                    String::new(),
                    Some(format!(
                        "{node} fragments {} {count}",
                        i32::from(chrome[node].is_some())
                    )),
                ),
                other => return Err(format!("the engine now reads {other:?}")),
            };
            if frames != engine || first.as_deref() != Some(difference) {
                return Err(format!(
                    "now {} with engine frames {frames}",
                    first.unwrap_or_else(|| "matches".into())
                ));
            }
            Ok(())
        })();
        match result {
            Ok(()) => checked += 1,
            Err(error) => failures.push(format!("cluster of seed {seed}: {error}")),
        }
    }
    if failures.is_empty() {
        Ok(checked)
    } else {
        Err(failures.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::captures::data_path;

    #[test]
    fn seeded_representative_refuses_stale_engine_frames() {
        let file = std::fs::read_to_string(data_path("development-clusters.tsv")).unwrap();
        assert_eq!(verify(&file), Ok(file.lines().count() - 2));
        let row = file.lines().nth(2).unwrap();
        let engine = row.rsplit('\t').next().unwrap();
        let stale = engine.replacen('0', "1", 1);
        let error = verify(&file.replacen(engine, &stale, 1)).unwrap_err();
        let seed = row.split('\t').nth(2).unwrap();
        assert!(
            error.contains(&format!("cluster of seed {seed}: ")),
            "{error}"
        );
        let bad = file.replacen("data-box=\"1\"", "data-box=\"9\"", 1);
        assert!(verify(&bad).unwrap_err().contains("expected box 1"));
    }
}
