use exact_collection_api::*;

#[path = "model/bounds.rs"]
mod bounds;
#[allow(dead_code)]
#[path = "model/counted.rs"]
mod counted;
#[path = "model/durable.rs"]
mod durable;
#[path = "model/mark_seeds.rs"]
mod mark_seeds;
#[path = "model/mark_work.rs"]
mod mark_work;
#[path = "model/marks.rs"]
mod marks;
#[path = "model/point.rs"]
mod point;
#[path = "model/point_work.rs"]
mod point_work;

#[path = "model/drive.rs"]
mod drive;
#[path = "model/generate.rs"]
mod generate;

#[path = "model/page_candidate.rs"]
mod candidate_pages;
#[path = "model/consumer.rs"]
mod consumer;
#[path = "model/fixture.rs"]
mod fixture;
#[path = "model/order.rs"]
mod order;
#[path = "model/page_work.rs"]
mod page_work;
#[path = "model/pages.rs"]
mod pages;
#[path = "model/price.rs"]
mod price;
#[path = "model/reference.rs"]
mod reference;
#[path = "model/window.rs"]
mod window;

use consumer::{Answer, Consumer};
use fixture::*;
use generate::Seed;

fn check_receipt(
    consumer: &mut Consumer,
    receipt: Receipt,
    expected: &Answer,
    demand: &Demand,
) -> Result<(), &'static str> {
    consumer.apply(roundtrip(&receipt), (1, 1, 1), demand, 1)?;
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
    check_receipt(&mut Consumer::default(), receipt, &expected, &demand)
}

#[test]
fn window_matches_reference() {
    tied_receipt(|reference, demand, expected| Ok(reference.receipt(demand, expected, None, 0)))
        .unwrap();
    let observed = generate::schedule(Seed::None).observed;
    observed.floors().unwrap();
    println!("{observed:?}");
    for (schema, fields) in [(&SCHEMA, 15), (&MIXED_SCHEMA, 28)] {
        let (cases, steps) = generate::descriptor_steps(schema);
        drive::Drive::with_schema(schema).run(steps);
        assert_eq!(cases.fields, fields);
        if std::ptr::eq(schema, &MIXED_SCHEMA) {
            assert_eq!(cases.scalars, [4, 4, 6, 4, 6, 4], "scalar arms below floor");
            assert_eq!(cases.keys, [2; 6], "primary-key scalar arms below floor");
            assert_eq!(
                cases.order_by_direction, [[1; 6]; 2],
                "order scalar arms below floor in either direction"
            );
        }
        println!(
            "generated {fields} field changes, scalar arms {:?}",
            cases.scalars
        );
    }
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
    let error = generate::schedule(Seed::RefuseBatches)
        .observed
        .floors()
        .unwrap_err();
    assert!(error
        .iter()
        .any(|line| line == "accepted batches below floor 1"));
    println!("{}", error[0]);

    let errors = generate::schedule(Seed::NeverMove)
        .observed
        .floors()
        .unwrap_err();
    assert_eq!(errors, ["Move receipt edits below floor 1"]);
    println!("{}", errors[0]);

    let errors = generate::schedule(Seed::NoHoleEdges)
        .observed
        .floors()
        .unwrap_err();
    assert_eq!(
        errors,
        [
            "low Hole edges below floor 1",
            "high Hole edges below floor 1"
        ]
    );
    println!("{}", errors.join(", "));
}

#[test]
fn window_matches_candidate() {
    point::compare_backends();
}

#[test]
fn window_matches_candidate_marks() {
    marks::compare_backends();
}

#[test]
fn window_matches_candidate_pages() {
    candidate_pages::compare_backends();
}

#[test]
fn window_matches_candidate_run() {
    panic!("error: collection window and anchors await slice 7");
}

#[test]
fn move_observations_include_the_associated_body_update() {
    let observed = generate::schedule(Seed::SkipBodyEdit).observed;
    assert!(
        observed.edits[drive::EditKind::Update as usize] > 0,
        "the move's actual body update was discarded by the tally"
    );
}
