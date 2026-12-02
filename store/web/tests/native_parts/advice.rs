use super::*;

#[test]
fn advice_names_only_nonempty_extents_in_a_listed_value_file() {
    let file = RunFile {
        number: 2,
        values: true,
        end: UNIT + 1024,
        ..RunFile::default()
    };
    let part = RunFile {
        number: 3,
        values: false,
        ..file
    };
    let files = [(file.number, file), (part.number, part)]
        .into_iter()
        .collect();
    let valid = Pointer {
        file: file.number,
        offset: UNIT,
        length: 1024,
        checksum: 0,
    };
    assert!(check_value_range(&files, valid).is_ok());
    let mut invalid = Vec::new();
    for (bad, reason) in [
        (Pointer { length: 0, ..valid }, "zero length"),
        (
            Pointer { file: 99, ..valid },
            "retired number absent from root",
        ),
        (
            Pointer {
                offset: u64::MAX - 7,
                ..valid
            },
            "end overflows",
        ),
        (
            Pointer {
                offset: UNIT - 1,
                ..valid
            },
            "starts in header",
        ),
        (
            Pointer {
                file: part.number,
                ..valid
            },
            "a part file",
        ),
        (
            Pointer {
                offset: UNIT + 1,
                ..valid
            },
            "past the published end",
        ),
    ] {
        assert!(check_value_range(&files, bad).is_err());
        let extents = Gather::plan(&files, &[&valid.encode(), &bad.encode()]).extents;
        if extents != [(file.number, UNIT, 1024)] {
            invalid.push((reason, extents));
        }
    }
    assert!(
        invalid.is_empty(),
        "advice names invalid extents: {invalid:?}"
    );
}
