//! Re-runs each cluster's smallest document in the engine, so the cluster
//! file's engine frames and first differences cannot go stale while the
//! ledgers still pass. A representative holds only declarations the
//! generator writes or the reducer puts in their place, so it is read back
//! through the same typed rows.
use crate::{
    captures::{parse_frames, render_frames},
    document::{Element, Node},
    engine::{read_for, Reading},
    generate::generate,
    geometry::compare,
    property::Property,
    ranges::{Corpus, Set},
};
use std::collections::BTreeMap;

/// Every declaration the generator and reducer can write, by its text.
fn declarations(corpus: Corpus) -> BTreeMap<String, Property> {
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
        for seed in corpus.seeds(set) {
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
        let tag = ["div", "span", "img"]
            .into_iter()
            .find(|tag| rest.starts_with(&format!("<{tag} ")))
            .ok_or_else(|| format!("expected box {index}"))?;
        let open = format!("<{tag} data-box=\"{index}\"");
        *rest = rest
            .strip_prefix(open.as_str())
            .ok_or_else(|| format!("expected box {index}"))?;
        *index += 1;
        let element = match tag {
            "div" => Element::Div,
            "span" => Element::Span,
            "img" => {
                let (size, tail) = rest
                    .strip_prefix(" data-natural=\"")
                    .and_then(|tail| tail.split_once('"'))
                    .ok_or("expected natural image size")?;
                let (width, height) = size.split_once('x').ok_or("expected width and height")?;
                let pixels = |value: &str| {
                    value
                        .parse::<std::num::NonZeroU16>()
                        .map(|n| n.get())
                        .map_err(|_| "invalid natural image dimension")
                };
                let (_, tail) = tail
                    .strip_prefix(" src=\"")
                    .and_then(|tail| tail.split_once('"'))
                    .ok_or("expected image source")?;
                *rest = tail;
                Element::image(pixels(width)?, pixels(height)?)
            }
            _ => unreachable!(),
        };
        let mut document = Node {
            element,
            ..Node::default()
        };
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
        if document.element.pixels().is_some() {
            return Ok(document);
        }
        let text_end = rest.find('<').ok_or("unterminated box")?;
        document.text = rest[..text_end]
            .replace("&#10;", "\n")
            .replace("&#9;", "\t")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&");
        *rest = &rest[text_end..];
        while ["<div ", "<span ", "<img "]
            .iter()
            .any(|tag| rest.starts_with(tag))
        {
            document.children.push(node(rest, index, rows)?);
        }
        *rest = rest
            .strip_prefix(&format!("</{tag}>"))
            .ok_or_else(|| format!("expected closing {tag}"))?;
        Ok(document)
    }
    let mut rest = html;
    let document = node(&mut rest, &mut 0, rows)?;
    if !rest.is_empty() || document.html() != html {
        return Err("the document does not read back as written".into());
    }
    Ok(document)
}

/// Every cluster row's document, re-run: its engine frames, its first
/// difference and its cluster key must be the stored ones.
pub fn verify(corpus: Corpus, clusters: &str) -> Result<usize, String> {
    let rows = declarations(corpus);
    let mut checked = 0;
    let mut failures = Vec::new();
    for line in clusters.lines().filter(|line| !line.starts_with('#')) {
        let fields: Vec<_> = line.split('\t').collect();
        let [_, key, seed, difference, _, html, chrome, engine] = fields[..] else {
            return Err(format!("a cluster row has the wrong fields: {line}"));
        };
        let result = (|| {
            let document = parse(html, &rows)?;
            let seed: u64 = seed.parse().map_err(|_| "bad seed")?;
            let chrome = parse_frames(seed, chrome.split(' '))?;
            let (frames, first) = match read_for(corpus, &document)? {
                Reading::Frames(actual) => (
                    render_frames(&actual).replace('\t', " "),
                    compare(&chrome, &actual),
                ),
                Reading::Fragments { node, count } => (
                    String::new(),
                    Some(crate::geometry::Difference {
                        node,
                        edge: "fragments",
                        expected: Some(i32::from(chrome[node].is_some())),
                        actual: Some(count as i32),
                    }),
                ),
                other => return Err(format!("the engine now reads {other:?}")),
            };
            let text = first.map(|d| d.to_string());
            if frames != engine || text.as_deref() != Some(difference) {
                return Err(format!(
                    "now {} with engine frames {frames}",
                    text.unwrap_or_else(|| "matches".into())
                ));
            }
            let recomputed = crate::shape::key(&document, first.unwrap());
            if recomputed != key {
                return Err(format!("the cluster key is now {recomputed}"));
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
    use crate::ranges::LEGACY;

    #[test]
    fn text_that_spells_host_attributes_is_only_text() {
        let document = Node {
            text: "data-bars=\"10\" <img data-natural=\"40x20\">\n&#10;".into(),
            ..Node::default()
        };
        let round_trip = parse(&document.html(), &BTreeMap::new()).unwrap();
        assert_eq!(round_trip, document);
        assert_eq!(round_trip.count(), 1);
    }

    #[test]
    fn seeded_representative_refuses_stale_engine_frames() {
        let document = Node {
            children: vec![Node::default()],
            ..Node::default()
        };
        let Reading::Frames(actual) = read_for(LEGACY, &document).unwrap() else {
            panic!("expected two frames");
        };
        let mut wrong = actual.clone();
        wrong[1].as_mut().unwrap().rect[2] -= 1;
        let difference = compare(&wrong, &actual).unwrap();
        let key = crate::shape::key(&document, difference);
        let engine = render_frames(&actual).replace('\t', " ");
        let chrome = render_frames(&wrong).replace('\t', " ");
        let file = format!(
            "1\t{key}\t0\t{difference}\tunattributed\t{}\t{chrome}\t{engine}\n",
            document.html()
        );
        assert_eq!(verify(LEGACY, &file), Ok(1));
        let stale = engine.replacen('0', "1", 1);
        let error = verify(
            LEGACY,
            &file.replace(&format!("\t{engine}\n"), &format!("\t{stale}\n")),
        )
        .unwrap_err();
        assert!(error.contains("cluster of seed 0: "), "{error}");
        let bad = file.replacen("data-box=\"1\"", "data-box=\"9\"", 1);
        assert!(verify(LEGACY, &bad).unwrap_err().contains("expected box 1"));
        // A stored key the shape construction would not make now.
        let moved = file.replacen(&key, &key.replacen('[', "[@", 1), 1);
        let error = verify(LEGACY, &moved).unwrap_err();
        assert!(error.contains("the cluster key is now"), "{error}");
    }
}
