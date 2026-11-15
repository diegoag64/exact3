use super::*;
use std::panic::{catch_unwind, AssertUnwindSafe};

pub(super) fn check_restore(table: &Routes, value: &Location, bytes: &[u8]) -> Location {
    let restored = table.restore(bytes).unwrap();
    assert_eq!(&restored, value, "restore round trip");
    restored
}

pub(super) fn back_sequence(
    projected: Projection,
    expected: Projection,
    cold: Projection,
    order: Vec<Destination>,
) {
    assert_eq!(projected, expected, "cold projection");
    let mut remaining = expected;
    let mut actual = Vec::new();
    while let Some(active) = remaining.active().cloned() {
        actual.push(active.clone());
        assert_eq!(remaining.pop(), Some(active));
        if actual.len() == 1 {
            assert_eq!(cold, remaining, "cold Back preserves underlying panes");
        }
    }
    assert_eq!(actual, order);
    assert_eq!(remaining, Projection::default());
}
fn refused(f: impl FnOnce(), message: &str) {
    let panic = catch_unwind(AssertUnwindSafe(f)).expect_err("mutant passed");
    let text = panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap();
    assert!(text.contains(message), "{text}");
    println!("seed refused: {message}");
}

struct LoseUrlState;
impl Spelling for LoseUrlState {
    fn name(&self) -> &'static str {
        "lost-url-state"
    }
    fn extra_forms(&self) -> usize {
        0
    }
    fn write(&self, table: &Routes, mut wire: Wire) -> Result<String, Refusal> {
        wire.context = None;
        wire.outlets.clear();
        Query.write(table, wire)
    }
    fn read(&self, table: &Routes, url: &str) -> Result<Wire, Refusal> {
        Query.read(table, url)
    }
}

#[test]
fn seeded_url_round_trip() {
    for case in cases() {
        for (_, value) in case
            .states
            .iter()
            .filter(|(_, v)| v.context().is_some() || !v.outlets().is_empty())
        {
            round_trip(&Query, &case.table, value);
            refused(
                || round_trip(&LoseUrlState, &case.table, value),
                "URL round trip",
            );
        }
    }
}

#[test]
fn seeded_restore_round_trip() {
    let table = design();
    let value = leaf(&table, "document", &[("document", text("a"))]);
    let mut bytes = value.serialize(&table).unwrap();
    check_restore(&table, &value, &bytes);
    // Change the saved typed argument while keeping a valid versioned value.
    let at = bytes.iter().rposition(|b| *b == b'a').unwrap();
    bytes[at] = b'b';
    assert!(table.restore(&bytes).is_ok());
    refused(
        || {
            check_restore(&table, &value, &bytes);
        },
        "restore round trip",
    );
}

#[test]
fn seeded_cold_back() {
    let table = design();
    let value = table.open("/documents/a/inspect").unwrap();
    for width in [Width::Phone, Width::Wide] {
        let projection = table.project(&value, width).unwrap();
        let cold = table.cold_back(&value, width).unwrap();
        let order = vec![
            value.destination().clone(),
            dest(&table, "document", &[("document", text("a"))]),
        ];
        back_sequence(projection.clone(), projection.clone(), cold, order.clone());
        refused(
            || back_sequence(projection.clone(), projection, Projection::default(), order),
            "cold Back preserves underlying panes",
        );
    }
}
