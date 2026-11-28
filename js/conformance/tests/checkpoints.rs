#![forbid(unsafe_code)]
//! Images written before this version restore and continue identically. Each
//! fixture in `tests/images` is a version-16 image (its digest, then its
//! bytes, in hexadecimal) of one module: before its initializer has run, after it with a
//! suspended generator, an async function awaiting a pending promise and
//! typed arrays, and from a fork that holds a snapshot. Its `.expected` file
//! lists the answers and the fuel of three later turns under fuel schedule 3,
//! the schedule the images were written under and keep after restore.
#[path = "support/checkpoint_fixtures.rs"]
mod checkpoint_fixtures;
use checkpoint_fixtures::{bytes, continue_from, restore, IMAGES};

#[test]
fn images_written_before_this_version_restore_and_continue_identically() {
    for (name, hex, expected) in IMAGES {
        let image = &bytes(hex)[..];
        assert_eq!(
            u32::from_le_bytes(image[36..40].try_into().unwrap()),
            16,
            "{name}"
        );
        let mut realm = restore(image).unwrap_or_else(|e| panic!("{name} does not restore: {e}"));
        let (answers, fuel) = continue_from(&mut realm, name == "before-initializer");
        let (want, want_fuel): (Vec<_>, Vec<u64>) = expected
            .lines()
            .map(|line| {
                let (answer, fuel) = line.split_once('\t').unwrap();
                (answer.to_owned(), fuel.parse::<u64>().unwrap())
            })
            .unzip();
        assert_eq!(answers, want, "{name}");
        assert_eq!(fuel, want_fuel, "{name}: fuel");
        println!("{name}: fuel {fuel:?}, written with {want_fuel:?}");
    }
}

#[test]
fn seeded_a_changed_image_is_refused() {
    // The same restore refuses an image whose bytes no longer match its digest.
    let (_, hex, _) = IMAGES[1];
    let mut changed = bytes(hex);
    let last = changed.len() - 1;
    changed[last] ^= 1;
    assert!(restore(&changed).is_err());
}

/// An image `main` wrote under fuel schedule 4, before the initializer of a
/// module that reads `Array.prototype.at`, restores to the answers, fuel and
/// charged bytes `main` gave: the inventory follows the image's schedule.
#[test]
fn a_schedule_four_image_keeps_its_intrinsic_inventory() {
    use exact_js_conformance::LocalHost;
    use exact_js_vm_api::{CallOutcome, JsRealm, Shape};
    let image = bytes(include_str!("images/at-before-initializer.hex"));
    let mut realm = restore(&image).unwrap();
    let mut lines = vec![];
    let before = realm.fuel_spent();
    let setup = realm.start_call("setup", &[], &[], &Shape::Number, &mut LocalHost);
    assert!(matches!(setup, CallOutcome::Settled(Ok(_))), "{setup:?}");
    let fuel = realm.fuel_spent() - before;
    lines.push(format!("setup\t{fuel}\t{}", realm.charged_bytes()));
    for _ in 0..3 {
        let before = realm.fuel_spent();
        let CallOutcome::Settled(Ok(answer)) =
            realm.start_call("step", &[], &[], &Shape::String, &mut LocalHost)
        else {
            panic!("step did not settle");
        };
        let fuel = realm.fuel_spent() - before;
        lines.push(format!(
            "{}\t{fuel}\t{}",
            answer.text(),
            realm.charged_bytes()
        ));
    }
    let expected: Vec<_> = include_str!("images/at-before-initializer.expected")
        .lines()
        .collect();
    assert_eq!(lines, expected);
}
