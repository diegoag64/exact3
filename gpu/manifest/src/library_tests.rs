use super::*;

/// A library container listing the given functions and nothing else, for tests that need
/// a library's list without the compiler.
pub(crate) fn listing(functions: &[(&str, u8)]) -> Vec<u8> {
    let mut groups = Vec::new();
    for (name, kind) in functions {
        let mut group = Vec::new();
        group.extend(b"NAME");
        group.extend((name.len() as u16 + 1).to_le_bytes());
        group.extend(name.as_bytes());
        group.push(0);
        group.extend(b"TYPE\x01\x00");
        group.push(*kind);
        group.extend(b"ENDT");
        groups.extend((group.len() as u32 + 4).to_le_bytes());
        groups.extend(group);
    }
    let mut bytes = b"MTLB".to_vec();
    bytes.resize(24, 0);
    bytes.extend(40u64.to_le_bytes());
    bytes.extend((groups.len() as u64).to_le_bytes());
    bytes.extend((functions.len() as u32).to_le_bytes());
    bytes.extend(groups);
    bytes
}

#[test]
fn seeded_function_lists_are_read_and_bounded() {
    let both = listing(&[("vs_", 0), ("fs_", 1), ("cs_", 2)]);
    assert_eq!(
        functions(&both).unwrap(),
        [
            ("vs_", Some(Stages::Vertex)),
            ("fs_", Some(Stages::Fragment)),
            ("cs_", Some(Stages::Compute)),
        ]
    );
    assert_eq!(functions(&listing(&[])).unwrap(), []);
    let mut extended = both.clone();
    extended.push(0);
    let mut cut = both.clone();
    cut.truncate(both.len() - 1);
    let mut counted = both.clone();
    counted[40] = 4;
    let mut magic = both.clone();
    magic[0] = 0;
    for (bytes, reason) in [
        (cut, MALFORMED),
        (counted, MALFORMED),
        (magic, "invalid Metal library magic"),
    ] {
        assert_eq!(functions(&bytes).unwrap_err(), reason);
    }
    assert_eq!(functions(&extended).unwrap().len(), 3);
}
