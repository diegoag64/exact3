//! The record driver through the shells the derive writes: a save's fields are found
//! by tag wherever it put them, an absent field takes its default, a field no longer
//! declared is refused, and the reader is left after the record, so the value saved
//! after it decodes right. Each `seeded_` case is a wrong shell or planner the same
//! acceptance refuses.
use exact_game_core::data::{
    fnv1a, skip, CodecFault, Cursor, DecodeError, Reader, Shape, Slot, Wire, Writer,
};
use exact_game_core::Data;

/// The record as a save holds it.
mod saved {
    #[derive(Clone, Copy, Debug, PartialEq, exact_game_core::Data)]
    #[data(name = "gauge")]
    pub struct Gauge {
        pub limit: u32,
        pub level: u32,
    }

    #[derive(Clone, Copy, Debug, PartialEq, exact_game_core::Data)]
    #[data(name = "kind")]
    pub enum Kind {
        Empty,
        Full(Gauge),
    }

    #[derive(Clone, Debug, PartialEq, exact_game_core::Data)]
    #[data(name = "holder")]
    pub struct Holder {
        #[data(owned)]
        pub kinds: Vec<Kind>,
        pub last: Option<Gauge>,
    }
}

/// Its fields declared in the other order.
mod reordered {
    #[derive(Clone, Copy, Debug, PartialEq, exact_game_core::Data)]
    #[data(name = "gauge")]
    pub struct Gauge {
        #[data(tag = 1)]
        pub level: u32,
        #[data(tag = 0)]
        pub limit: u32,
    }

    #[derive(Clone, Copy, Debug, PartialEq, exact_game_core::Data)]
    #[data(name = "kind")]
    pub enum Kind {
        Empty,
        Full(Gauge),
    }

    /// Evolved too, so its plan steps over an enum and a sequence of evolved records.
    #[derive(Clone, Debug, PartialEq, exact_game_core::Data)]
    #[data(name = "holder")]
    pub struct Holder {
        #[data(tag = 1)]
        pub last: Option<Gauge>,
        #[data(tag = 0, owned)]
        pub kinds: Vec<Kind>,
    }
}

/// A field added with a default.
mod added {
    #[derive(Clone, Copy, Debug, PartialEq, exact_game_core::Data)]
    #[data(name = "gauge")]
    pub struct Gauge {
        pub limit: u32,
        pub level: u32,
        #[data(default)]
        pub warned: bool,
    }
}

/// A field removed.
mod removed {
    #[derive(Clone, Copy, Debug, PartialEq, exact_game_core::Data)]
    #[data(name = "gauge")]
    pub struct Gauge {
        pub limit: u32,
    }
}

const SENTINEL: u32 = 0xfeed_f00d;

/// `value` under its own declaration, then the sentinel, decoded as `N` through a
/// wire made from the two shapes (or `wire` when given), with `fault` seeded.
fn decode<O: Data, N: Data>(
    value: &O,
    wire: Option<Wire>,
    fault: CodecFault,
) -> (Result<N, DecodeError>, Result<u32, DecodeError>) {
    let wire = wire.unwrap_or_else(|| {
        let mut wire = Wire::default();
        O::shape().evolved(&N::shape(), 0, &mut wire).unwrap();
        wire
    });
    let mut w = Writer::new();
    value.encode(&mut w);
    w.u32(SENTINEL);
    let bytes = w.into_bytes();
    let mut r = Reader::evolving(&bytes, &wire);
    r.set_fault(fault);
    let decoded = N::decode(&mut r);
    (decoded, r.u32())
}

const GAUGE: saved::Gauge = saved::Gauge { limit: 8, level: 3 };

/// The acceptance check: every failure it finds, under a seeded fault.
fn accept(fault: CodecFault) -> Vec<String> {
    let mut failures = Vec::new();
    let mut expect = |what: &str, ok: bool, got: String| {
        if !ok {
            failures.push(format!("{what}: {got}"));
        }
    };
    let (gauge, after) = decode::<_, reordered::Gauge>(&GAUGE, None, fault);
    let want = reordered::Gauge { level: 3, limit: 8 };
    expect("reordered", gauge == Ok(want), format!("{gauge:?}"));
    expect(
        "after reordered",
        after == Ok(SENTINEL),
        format!("{after:?}"),
    );

    let (gauge, after) = decode::<_, added::Gauge>(&GAUGE, None, fault);
    let want = added::Gauge {
        limit: 8,
        level: 3,
        warned: false,
    };
    expect("added", gauge == Ok(want), format!("{gauge:?}"));
    expect("after added", after == Ok(SENTINEL), format!("{after:?}"));

    let ty = fnv1a(b"gauge");
    let refused = saved::Gauge::shape().evolved(&removed::Gauge::shape(), 0, &mut Wire::default());
    let unknown = Err(DecodeError::UnknownField { ty, tag: 1 });
    expect(
        "removed, by the schema",
        refused == unknown.clone().map(drop),
        format!("{refused:?}"),
    );
    let mut wire = Wire::default();
    wire.record(ty, &[0, 1]);
    let (gauge, _) = decode::<_, removed::Gauge>(&GAUGE, Some(wire), fault);
    expect(
        "removed, by the decode",
        gauge == unknown,
        format!("{gauge:?}"),
    );

    let holder = saved::Holder {
        kinds: vec![
            saved::Kind::Full(GAUGE),
            saved::Kind::Empty,
            saved::Kind::Full(GAUGE),
        ],
        last: Some(saved::Gauge { limit: 1, level: 2 }),
    };
    let (read, after) = decode::<_, reordered::Holder>(&holder, None, fault);
    let full = reordered::Kind::Full(reordered::Gauge { level: 3, limit: 8 });
    let want = reordered::Holder {
        kinds: vec![full, reordered::Kind::Empty, full],
        last: Some(reordered::Gauge { level: 2, limit: 1 }),
    };
    expect("nested", read == Ok(want), format!("{read:?}"));
    expect("after nested", after == Ok(SENTINEL), format!("{after:?}"));
    failures
}

#[test]
fn derived_records_decode_a_reordered_an_added_and_a_nested_save_and_refuse_a_removed_field() {
    assert_eq!(accept(CodecFault::None), Vec::<String>::new());
}

#[test]
fn the_current_declaration_reads_in_place_and_lists_its_fields_in_declaration_order() {
    let mut w = Writer::new();
    GAUGE.encode(&mut w);
    w.u32(SENTINEL);
    let bytes = w.into_bytes();
    let mut r = Reader::new(&bytes);
    assert_eq!(saved::Gauge::decode(&mut r), Ok(GAUGE));
    assert_eq!(r.u32(), Ok(SENTINEL));
    let Shape::Record(record) = reordered::Gauge::shape() else {
        unreachable!("a struct's shape is a record")
    };
    let tags: Vec<u32> = record.fields.iter().map(|f| f.tag).collect();
    assert_eq!(tags, [1, 0]);
}

#[test]
#[cfg(debug_assertions)]
fn seeded_a_shell_that_does_not_finish_is_refused() {
    let failures = accept(CodecFault::NoFinish);
    assert!(
        failures.iter().any(|f| f.starts_with("after reordered")),
        "{failures:?}"
    );
}

#[test]
#[cfg(debug_assertions)]
fn seeded_a_shell_that_reads_fields_out_of_order_is_refused() {
    let failures = accept(CodecFault::SavedOrder);
    assert!(
        failures.iter().any(|f| f.starts_with("reordered:")),
        "{failures:?}"
    );
    assert!(
        failures.iter().any(|f| f.starts_with("nested:")),
        "{failures:?}"
    );
}

/// A hand-built table whose second field it calls defaulted, read by a shell that
/// calls that field required: the cursor, not the plan, must refuse it.
static LOOSE: &[Slot] = &[
    Slot {
        tag: 0,
        name: "limit",
        shape: u32::shape,
        skip: skip::<u32>,
        default: None,
    },
    Slot {
        tag: 1,
        name: "level",
        shape: u32::shape,
        skip: skip::<u32>,
        default: Some(|w| w.u32(0)),
    },
];

fn loose(fault: CodecFault) -> Result<(u32, u32), DecodeError> {
    let ty = fnv1a(b"loose");
    let mut wire = Wire::default();
    wire.record(ty, &[0]);
    let bytes = [8, 0, 0, 0, 3, 0, 0, 0];
    let mut r = Reader::evolving(&bytes, &wire);
    r.set_fault(fault);
    let mut c = Cursor::default();
    c.plan(&mut r, ty, LOOSE)?;
    let value = (c.field(&mut r)?, c.field(&mut r)?);
    c.finish(&mut r);
    Ok(value)
}

#[test]
fn a_required_field_the_plan_did_not_find_is_refused_as_missing() {
    let ty = fnv1a(b"loose");
    assert_eq!(
        loose(CodecFault::None),
        Err(DecodeError::MissingField { ty, tag: 1 })
    );
}

#[test]
#[cfg(debug_assertions)]
fn seeded_a_cursor_that_decodes_a_field_it_did_not_find_is_refused() {
    let ty = fnv1a(b"loose");
    assert_ne!(
        loose(CodecFault::IgnoreMissing),
        Err(DecodeError::MissingField { ty, tag: 1 })
    );
}
