#![forbid(unsafe_code)]
//! Images written before this version restore and continue identically. Each
//! fixture in `tests/images` is a version-16 image (its digest, then its
//! bytes, in hexadecimal) of one module: before its initializer has run, after it with a
//! suspended generator, an async function awaiting a pending promise and
//! typed arrays, and from a fork that holds a snapshot. Its `.expected` file
//! lists the answers and the fuel of three later turns under fuel schedule 3,
//! the schedule the images were written under and keep after restore.
use exact_js_bigint::{BigIntTypedArrays, BigInts};
use exact_js_conformance::LocalHost;
use exact_js_vm::Realm;
use exact_js_vm_api::{CallOutcome, EncodedSnapshot, JsRealm, Limits, Shape};

const IMAGES: [(&str, &str, &str); 3] = [
    (
        "before-initializer",
        include_str!("images/before-initializer.hex"),
        include_str!("images/before-initializer.expected"),
    ),
    (
        "suspended",
        include_str!("images/suspended.hex"),
        include_str!("images/suspended.expected"),
    ),
    (
        "forked-holder",
        include_str!("images/forked-holder.hex"),
        include_str!("images/forked-holder.expected"),
    ),
];

/// The bytes of a fixture written as hexadecimal lines.
fn bytes(hex: &str) -> Vec<u8> {
    let digits: Vec<u8> = hex.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn restore(image: &[u8]) -> Result<Realm, String> {
    let (digest, bytes) = image.split_at(32);
    let encoded = EncodedSnapshot {
        bytes: bytes.to_vec(),
        digest: digest.try_into().unwrap(),
    };
    let host = Realm::with_builtins(Limits::default(), Default::default(), &BigIntTypedArrays)
        .with_bigint_provider(&BigInts);
    host.restore_in_session(&encoded, Limits::default(), None)
        .map_err(|e| format!("{e:?}"))
}

/// The answers of the three turns after restore, then their fuel.
fn continue_from(realm: &mut Realm, setup: bool) -> (Vec<String>, Vec<u64>) {
    if setup {
        let outcome = realm.start_call("setup", &[], &[], &Shape::Number, &mut LocalHost);
        assert!(
            matches!(outcome, CallOutcome::Settled(Ok(_))),
            "{outcome:?}"
        );
    }
    let mut answers = Vec::new();
    let mut fuel = Vec::new();
    for _ in 0..3 {
        let before = realm.fuel_spent();
        match realm.start_call("step", &[], &[], &Shape::String, &mut LocalHost) {
            CallOutcome::Settled(Ok(value)) => answers.push(value.text().to_owned()),
            other => panic!("step answered {other:?}"),
        }
        fuel.push(realm.fuel_spent() - before);
    }
    (answers, fuel)
}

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
