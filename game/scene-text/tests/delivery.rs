//! A game lists its content's types once (`authoring::Authored`), each parameter
//! record with its probe: the native export reads their names and shapes from
//! that list, and a resolve reads their decoders and probes from it as typed
//! values. The export refuses a listed type that is not a record and a type
//! listed twice in one role. That a delivery page holds nothing descriptive is
//! the page build's check (`game/web/build.mjs`, `assertNothingDescriptive`).

mod common;

use common::*;
use exact_game_core::authoring::{describe, Authored, Listing};
use exact_game_core::data::{decode, encode, Str};
use exact_game_core::Data;
use exact_game_lantern_field::authored::{At, Authored as Lantern, Tuning, Wall};
use exact_game_lantern_field::LanternField;

/// What a resolve takes of each listed type: a decoder, and for a parameter
/// record its probe's canonical bytes. No name and no shape.
#[derive(Default)]
struct Resolve {
    decoders: Vec<fn(&[u8]) -> bool>,
    probes: Vec<Vec<u8>>,
}

impl Listing for Resolve {
    fn looks<T: exact_game_core::authoring::LookRow>(&mut self) {}
    fn params<T: Data>(&mut self, probe: fn() -> T) {
        self.decoders.push(|b| decode::<T>(b).is_ok());
        self.probes.push(encode(&probe()));
    }
    fn rows<T: exact_game_core::authoring::TableRow>(&mut self) {
        self.decoders.push(|b| decode::<T>(b).is_ok());
    }
}

#[test]
fn one_list_gives_the_export_its_types_and_a_resolve_its_decoders_and_probes() {
    let mut r = Resolve::default();
    Lantern::list(&mut r);
    let values = [
        encode(&Wall::default()),
        encode(&At::default()),
        encode(&Tuning::default()),
    ];
    assert_eq!(r.decoders.len(), values.len());
    for (check, bytes) in r.decoders.iter().zip(&values) {
        assert!(check(bytes));
        assert!(!check(&bytes[..bytes.len() - 1]));
    }
    assert_eq!(r.probes, values[..2]);
    let tools = &lantern_field().description.tools;
    let paths: Vec<&str> = tools.iter().map(|t| t.path.as_str()).collect();
    assert_eq!(
        paths[2..],
        [
            "exact_game_lantern_field::authored::Wall",
            "exact_game_lantern_field::authored::At",
            "exact_game_lantern_field::authored::Tuning",
        ]
    );
}

/// A parameter record with no `Default`: its probe is a value the list states.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Sign {
    pub text: Str<4>,
}

struct Stated;

impl Authored for Stated {
    fn list(to: &mut impl Listing) {
        to.params(|| Sign {
            text: Str::new("exit").expect("four bytes"),
        });
    }
}

#[test]
fn a_record_with_no_default_is_probed_with_a_stated_value() {
    let mut r = Resolve::default();
    Stated::list(&mut r);
    let probe = Sign {
        text: Str::new("exit").expect("four bytes"),
    };
    assert_eq!(r.probes, [encode(&probe)]);
    let d = describe::<LanternField, Stated>().expect("eligible");
    assert!(d.tools[2].path.ends_with("delivery::Sign"));
}

#[derive(Clone, Copy, Data)]
enum NotRecord {
    Unit,
}
exact_game_core::authored! { NonRecord { params: [], tables: [NotRecord], looks: [] } }
struct NotARecord;

impl Authored for NotARecord {
    fn list(to: &mut impl Listing) {
        to.rows::<NotRecord>();
    }
}

struct Twice;

impl Authored for Twice {
    fn list(to: &mut impl Listing) {
        to.params(At::default);
        to.rows::<Tuning>();
        to.params(At::default);
    }
}

/// A list in one role and the other: a type may be both a parameter record and
/// a row type.
struct BothRoles;

impl Authored for BothRoles {
    fn list(to: &mut impl Listing) {
        to.params(Tuning::default);
        to.rows::<Tuning>();
    }
}

/// Item 6: the export refuses, by name with the fix, a listed type that is not
/// a record and a type listed twice in one role.
fn the_export_refuses_what_a_list_cannot_use(
    describe: fn(u8) -> Result<exact_game_core::authoring::Description, String>,
) {
    let refused = describe(0).expect_err("a row type that is not a record");
    assert!(
        refused.contains("NotRecord` is listed as a row type and is not a record; fix: "),
        "{refused}"
    );
    let refused = describe(1).expect_err("a type listed twice");
    assert!(
        refused.contains("authored::At` is listed twice as a parameter record; fix: list it once"),
        "{refused}"
    );
    assert!(describe(2).is_ok());
}

fn checked(list: u8) -> Result<exact_game_core::authoring::Description, String> {
    match list {
        0 => describe::<LanternField, NotARecord>(),
        1 => describe::<LanternField, Twice>(),
        _ => describe::<LanternField, BothRoles>(),
    }
}

#[test]
fn the_export_refuses_what_a_list_cannot_use_plain() {
    the_export_refuses_what_a_list_cannot_use(checked);
}

/// The export with its list unchecked is refused by the same check.
#[cfg(debug_assertions)]
#[test]
fn seeded_r2_6_an_unchecked_list_is_refused() {
    use exact_game_core::authoring::Description;
    let unchecked = |list: u8| match list {
        0 => Description::unchecked::<LanternField, NotARecord>(),
        1 => Description::unchecked::<LanternField, Twice>(),
        _ => Description::unchecked::<LanternField, BothRoles>(),
    };
    let seeded = std::panic::catch_unwind(|| the_export_refuses_what_a_list_cannot_use(unchecked));
    assert!(seeded.is_err());
}
