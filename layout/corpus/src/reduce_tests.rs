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
        Reduced::measure(Node::default(), vec![frame(51200)], &|document| read_for(
            LEGACY, document
        ))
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
    // Rebind after adding a disagreement without its cluster. This seed
    // also exercises a development ledger with no real disagreements.
    let (_, body) = file.split_once('\n').unwrap();
    let expanded = format!("{ledger}{}\tblock\tdiffers\t0 width 1 0\n", u64::MAX);
    let restamped = format!(
        "# layout corpus clusters; {}; body {}\n{body}",
        binding(LEGACY, &expanded).unwrap(),
        hex(body)
    );
    let error = verify_clusters(LEGACY, &restamped, &expanded).unwrap_err();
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
    use crate::engine::{read_seeded, Seeds};
    use crate::property::{Property as P, Size};

    let corpus = crate::ranges::CORPORA[1];
    let mut document = Node {
        children: vec![
            Node::default().with(P::Width(Size::Px(29))),
            Node::default().with(P::Height(Size::Px(13))),
        ],
        ..Node::default()
    }
    .with(P::Width(Size::Px(73)));
    number(&mut document, &mut 0);
    let mut browser = Browser::start_for(corpus).unwrap();
    let expected = browser.capture(&[&document]).unwrap().pop().unwrap();
    assert!(
        Reduced::measure(document.clone(), expected.clone(), &|document| {
            read_for(corpus, document)
        })
        .unwrap()
        .is_none()
    );
    let read = |document: &Node| {
        read_seeded(
            document,
            &Seeds {
                current: true,
                shift: [1, 0],
                ..Seeds::default()
            },
        )
    };
    let start = score(&document);
    let initial = Reduced::measure(document, expected, &read)
        .unwrap()
        .unwrap();
    let witness = initial.witness();
    assert_eq!(
        (witness.id, witness.edge, witness.change),
        (0, "x", Change::Delta(1))
    );
    let mut candidates = 0;
    let reduced = minimize(&mut browser, initial, &mut candidates, &read).unwrap();
    assert_eq!(reduced.witness(), witness);
    assert!(score(&reduced.document) < start);
    assert!(candidates > 0);
    for batch in collect_candidates(&reduced.document, reduced.witness()).chunks(BATCH) {
        let cases = browser.capture(&batch.iter().collect::<Vec<_>>()).unwrap();
        for (candidate, frames) in batch.iter().cloned().zip(cases) {
            assert!(Reduced::measure(candidate, frames, &read)
                .unwrap()
                .is_none_or(|r| r.witness() != reduced.witness()));
        }
    }
    assert!(dev_case(3000).unwrap_err().contains("development range"));
}
