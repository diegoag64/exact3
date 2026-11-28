use super::*;

/// A reply of `k` records, each with a selected name and number and an unselected
/// member holding three numbers and a string.
fn body(k: usize) -> (Vec<u8>, usize) {
    let mut out = String::from(r#"{"items":["#);
    for i in 0..k {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            r#"{{"name":"row {i}","n":{i}.5,"skip":{{"a":[1,2e3,-3],"b":"unselected {i}"}}}}"#
        ));
    }
    out.push_str("]}");
    let numbers = 4 * k;
    (out.into_bytes(), numbers)
}

/// The whole decode and projection reads each byte once, converts each number once and
/// builds each selected value once, at sizes eightfold apart. The seed traverses again
/// inside the decode and fails the same bound.
#[test]
fn a_reply_is_read_converted_and_projected_once() {
    let shape = Shape::List(Box::new(Shape::Record(vec![
        ("name".into(), Shape::String),
        ("n".into(), Shape::Number),
    ])));
    let pointer = vec!["items".to_owned()];
    for k in [16, 128] {
        let (bytes, numbers) = body(k);
        let bound = Counts {
            bytes: bytes.len() as u64,
            numbers: numbers as u64,
            values: 3 * k as u64 + 1,
        };
        for repeat in [false, true] {
            let selection = Selection {
                pointer: &pointer,
                shape: &shape,
                errors: false,
                repeat,
            };
            let start = std::time::Instant::now();
            let (value, counts) = select(&bytes, &selection);
            let elapsed = start.elapsed();
            let Some(Value::List(items)) = value else {
                panic!("a projected list")
            };
            assert_eq!(items.len(), k);
            let within = |c: Counts| (c == bound).then_some(()).ok_or(c);
            if repeat {
                assert!(
                    within(counts).is_err(),
                    "the seed exceeds the bound: {counts:?}"
                );
            } else {
                assert_eq!(within(counts), Ok(()));
            }
            println!(
                "{k} records, {} bytes, repeat={repeat}: {counts:?} against {bound:?} in {elapsed:?}",
                bytes.len()
            );
        }
    }
}
