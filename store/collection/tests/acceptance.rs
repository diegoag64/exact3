use exact_collection_api::*;

#[path = "model/bounds.rs"]
mod bounds;
#[allow(dead_code)]
#[path = "model/counted.rs"]
mod counted;
#[path = "model/durable.rs"]
mod durable;
#[path = "model/point.rs"]
mod point;
#[path = "model/point_work.rs"]
mod point_work;

#[path = "model/drive.rs"]
mod drive;
#[path = "model/generate.rs"]
mod generate;

#[path = "model/consumer.rs"]
mod consumer;
#[path = "model/fixture.rs"]
mod fixture;
#[path = "model/order.rs"]
mod order;
#[path = "model/pages.rs"]
mod pages;
#[path = "model/reference.rs"]
mod reference;
#[path = "model/window.rs"]
mod window;

use consumer::{Answer, Consumer};
use fixture::*;
use generate::Missing;

fn check_receipt(
    consumer: &mut Consumer,
    receipt: Receipt,
    expected: &Answer,
) -> Result<(), &'static str> {
    consumer.apply(roundtrip(&receipt), 1, 1, 1)?;
    if consumer.answer().map(|a| &a.rows) != Some(&expected.rows) {
        return Err("decoded consumer rows differ from the reference");
    }
    if consumer.answer() != Some(expected) {
        return Err("decoded consumer head, anchor or edges differ from the reference");
    }
    Ok(())
}

fn tied_receipt(
    produce: impl FnOnce(&reference::Reference<'_>, &Demand, &Answer) -> Result<Receipt, &'static str>,
) -> Result<(), &'static str> {
    let (reference, demand) = generate::tied();
    let expected = reference.window(&demand, [false; 2]).unwrap();
    assert_eq!(
        expected
            .rows
            .iter()
            .map(|row| &row.at.identity.key)
            .collect::<Vec<_>>(),
        [&key("a"), &key("a\0")]
    );
    let receipt = produce(&reference, &demand, &expected)?;
    check_receipt(&mut Consumer::default(), receipt, &expected)
}

#[test]
fn window_matches_reference() {
    tied_receipt(|reference, demand, expected| Ok(reference.receipt(demand, expected, None, 0)))
        .unwrap();
    let observed = generate::schedule(Missing::None).observed;
    observed.floors().unwrap();
    println!("{observed:?}");
    let fields = generate::descriptor_cases();
    assert_eq!(fields, 15);
    println!("generated {fields} field mutations across three collections and two sources");
}

#[test]
fn seeded_receipt_omits_tied_key() {
    let error = tied_receipt(|reference, demand, expected| {
        let mut receipt = reference.receipt(demand, expected, None, 0);
        let Changes::Reset(rows) = &mut receipt.changes else {
            unreachable!()
        };
        assert_eq!(rows.pop().unwrap().at.identity.key, key("a\0"));
        Ok(receipt)
    })
    .unwrap_err();
    assert_eq!(error, "decoded consumer rows differ from the reference");
    println!("{error}");
}

#[test]
fn seeded_generated_floors() {
    let error = generate::schedule(Missing::Batch)
        .observed
        .floors()
        .unwrap_err();
    assert!(error
        .iter()
        .any(|line| line == "accepted batches below floor 1"));
    println!("{}", error[0]);
    for kind in drive::EditKind::ALL {
        let errors = generate::schedule(Missing::Edits(kind))
            .observed
            .floors()
            .unwrap_err();
        assert_eq!(errors, [format!("{kind:?} receipt edits below floor 1")]);
        println!("{}", errors[0]);
    }
    for kind in drive::EdgeKind::ALL {
        let errors = generate::schedule(Missing::Edges(kind))
            .observed
            .floors()
            .unwrap_err();
        assert_eq!(
            errors,
            [
                format!("low {kind:?} edges below floor 1"),
                format!("high {kind:?} edges below floor 1")
            ]
        );
        println!("{}", errors.join(", "));
    }
}

#[test]
fn window_matches_candidate() {
    point::compare_backends();
}

#[test]
fn window_matches_candidate_marks() {
    panic!("error: collection marks and visible-state count seed await slice 5");
}

#[test]
fn window_matches_candidate_pages() {
    panic!("error: collection pages await slice 6");
}

#[test]
fn window_matches_candidate_run() {
    panic!("error: collection window and anchors await slice 7");
}
