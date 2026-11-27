use super::*;
use crate::{geometry::Frame, ranges::LEGACY};

fn frame(width: i32) -> Option<Frame> {
    Some(Frame::new([0, 0, width, 0], [0, 0], None))
}

fn reading(document: &Node, expected: &Frames, actual: &Frames) -> Reduced {
    Reduced {
        difference: compare(expected, actual).unwrap(),
        document: document.clone(),
        expected: expected.clone(),
        actual: actual.clone(),
    }
}

#[test]
fn seeded_reducer_refuses_lost_target_and_changed_sign_or_magnitude() {
    let mut doc = Node::default();
    doc.children.extend([Node::default(), Node::default()]);
    number(&mut doc, &mut 0);
    let expected = vec![frame(128), frame(64), frame(64)];
    let original = reading(&doc, &expected, &vec![frame(128), frame(64), frame(65)]);
    let witness = original.witness();
    assert_eq!(witness.change, Change::Delta(1));
    let choices = collect_candidates(&doc, witness);
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].children[0].reduction_id, 2);
    // Another sign, another magnitude and another box are other differences.
    for actual in [
        vec![frame(128), frame(64), frame(63)],
        vec![frame(128), frame(64), frame(464)],
        vec![frame(128), frame(65), frame(65)],
    ] {
        assert_ne!(reading(&doc, &expected, &actual).witness(), witness);
    }
    assert!(
        Reduced::measure(LEGACY, Node::default(), vec![frame(51200)])
            .unwrap()
            .is_some()
    );
}

#[test]
fn cluster_keys_keep_declaration_values_and_the_delta() {
    use crate::property::{Property, Size};
    let mut doc = Node::default();
    doc.children
        .push(Node::default().with(Property::Width(Size::Percent(1))));
    let expected = vec![frame(51200), frame(512)];
    let one = reading(&doc, &expected, &vec![frame(51200), frame(511)]);
    let mut other = doc.clone();
    other.children[0].set(Property::Width(Size::Percent(3)));
    let three = reading(&other, &expected, &vec![frame(51200), frame(511)]);
    assert_eq!(cluster(&one), "block[](block[width:1%])/1:width-1");
    assert_ne!(cluster(&one), cluster(&three));
}

#[test]
fn clusters_are_bound_to_the_ledger_reducer_and_captures() {
    let file = read_data(CLUSTERS).unwrap();
    let ledger = read_data("development.tsv").unwrap();
    verify_clusters(LEGACY, &file, &ledger).unwrap();
    // An edited count, an edited representative and a stale ledger.
    let (header, body) = file.split_once('\n').unwrap();
    let mut rows: Vec<_> = body.lines().map(str::to_owned).collect();
    let count: usize = rows[1].split('\t').next().unwrap().parse().unwrap();
    rows[1] = rows[1].replacen(&count.to_string(), &(count + 1).to_string(), 1);
    let recounted = rows.join("\n") + "\n";
    let restamped = format!(
        "{}body {}\n{recounted}",
        header.rsplit_once("body ").unwrap().0,
        hex(&recounted)
    );
    let error = verify_clusters(LEGACY, &restamped, &ledger).unwrap_err();
    assert!(error.contains("ledger has"), "{error}");
    let edited = file.replacen('0', "1", 1);
    assert!(verify_clusters(LEGACY, &edited, &ledger)
        .unwrap_err()
        .contains("not bound"));
    let mut stale = ledger.clone();
    stale.push('\n');
    assert!(verify_clusters(LEGACY, &file, &stale)
        .unwrap_err()
        .contains("not bound"));
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_reducer_reaches_a_smaller_document_with_real_geometry() {
    let ledger = read_data("development.tsv").unwrap();
    let seed: u64 = ledger
        .lines()
        .filter(|line| !line.starts_with('#'))
        .find(|line| line.split('\t').nth(2) == Some("differs"))
        .and_then(|line| line.split('\t').next()?.parse().ok())
        .unwrap();
    let stored = dev_case(seed).unwrap();
    let mut browser = Browser::start().unwrap();
    let mut candidates = 0;
    let reduced = reduce_seed(&mut browser, seed, &stored, &mut candidates)
        .unwrap()
        .unwrap();
    assert!(score(&reduced.document) <= score(&generate(seed)));
    assert!(candidates > 0);
    for batch in collect_candidates(&reduced.document, reduced.witness()).chunks(BATCH) {
        let cases = browser.capture(&batch.iter().collect::<Vec<_>>()).unwrap();
        for (candidate, frames) in batch.iter().cloned().zip(cases) {
            assert!(Reduced::measure(Corpus::for_seed(seed), candidate, frames)
                .unwrap()
                .is_none_or(|r| r.witness() != reduced.witness()));
        }
    }
    assert!(dev_case(3000).unwrap_err().contains("development range"));
}
