/// Bodies a hostile or broken server can send, each delivered to both engines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hostile {
    DeepNesting,
    IgnoredArray,
    Whitespace,
    HugeNumber,
    IgnoredHugeNumber,
    LongInteger,
    LongFraction,
    DuplicateKeys,
    InvalidUtf8,
    IgnoredInvalidUtf8,
    ByteOrderMark,
    TrailingBytes,
    TrailingSpace,
    LoneSurrogate,
    ControlByte,
}

impl Hostile {
    pub(super) const ALL: [Self; 15] = [
        Self::DeepNesting,
        Self::IgnoredArray,
        Self::Whitespace,
        Self::HugeNumber,
        Self::IgnoredHugeNumber,
        Self::LongInteger,
        Self::LongFraction,
        Self::DuplicateKeys,
        Self::InvalidUtf8,
        Self::IgnoredInvalidUtf8,
        Self::ByteOrderMark,
        Self::TrailingBytes,
        Self::TrailingSpace,
        Self::LoneSurrogate,
        Self::ControlByte,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::DeepNesting => "hostile-deep-nesting",
            Self::IgnoredArray => "hostile-ignored-array",
            Self::Whitespace => "hostile-whitespace",
            Self::HugeNumber => "hostile-huge-number",
            Self::IgnoredHugeNumber => "hostile-ignored-huge-number",
            Self::LongInteger => "hostile-long-integer",
            Self::LongFraction => "hostile-long-fraction",
            Self::DuplicateKeys => "hostile-duplicate-keys",
            Self::InvalidUtf8 => "hostile-invalid-utf8",
            Self::IgnoredInvalidUtf8 => "hostile-ignored-invalid-utf8",
            Self::ByteOrderMark => "hostile-byte-order-mark",
            Self::TrailingBytes => "hostile-trailing-bytes",
            Self::TrailingSpace => "hostile-trailing-space",
            Self::LoneSurrogate => "hostile-lone-surrogate",
            Self::ControlByte => "hostile-control-byte",
        }
    }

    pub(super) fn body(self) -> Vec<u8> {
        let valid = |count: &str, rest: &str| {
            format!(r#"{{"item":{{"name":"hostile"}},"count":{count}{rest}}}"#).into_bytes()
        };
        match self {
            Self::DeepNesting => {
                let n = 100_000;
                valid(
                    "1",
                    &format!(r#","junk":{}{}"#, "[".repeat(n), "]".repeat(n)),
                )
            }
            Self::IgnoredArray => {
                let mut junk = "0,".repeat(1_000_000);
                junk.pop();
                valid("1", &format!(r#","junk":[{junk}]"#))
            }
            Self::Whitespace => {
                let mut body = vec![b' '; 4 << 20];
                body.extend(valid("2", ""));
                body.extend(vec![b'\n'; 1 << 20]);
                body
            }
            Self::HugeNumber => valid("1e400", ""),
            Self::IgnoredHugeNumber => valid("3", r#","junk":-1e400"#),
            Self::LongInteger => valid(&"9".repeat(400), ""),
            Self::LongFraction => valid(&format!("0.{}", "3".repeat(5000)), ""),
            Self::DuplicateKeys => {
                br#"{"count":1,"item":{"name":"first","name":"second"},"count":2}"#.to_vec()
            }
            Self::InvalidUtf8 => b"{\"item\":{\"name\":\"\xff\"},\"count\":1}".to_vec(),
            Self::IgnoredInvalidUtf8 => {
                b"{\"item\":{\"name\":\"a\"},\"count\":1,\"junk\":\"\xc3\x28\"}".to_vec()
            }
            Self::ByteOrderMark => {
                let mut body = b"\xef\xbb\xbf".to_vec();
                body.extend(valid("1", ""));
                body
            }
            Self::TrailingBytes => {
                let mut body = valid("1", "");
                body.extend(b" x");
                body
            }
            Self::TrailingSpace => {
                let mut body = valid("4", "");
                body.extend(b" \r\n\t ");
                body
            }
            Self::LoneSurrogate => valid("1", r#","junk":"\ud800""#),
            Self::ControlByte => b"{\"item\":{\"name\":\"a\x01\"},\"count\":1}".to_vec(),
        }
    }
}

/// Schedules this pass adds to the generated matrix.
pub(super) fn more_schedules(fixture: &plans::Fixture) -> Vec<(&'static str, Vec<Input>)> {
    use Answer::Value;
    use Input::{Press, Reply};
    let mut out = Vec::new();
    if fixture.kind == plans::Kind::Mutation {
        // A reply of the wrong class to a send whose failure refreshes a target.
        out.push((
            "send-wrong-class",
            vec![
                Press("send"),
                Reply(2, Answer::WrongClass),
                Input::Drain(false, Value(4)),
            ],
        ));
    }
    if fixture.name == "state-arguments" {
        out.push(("exchanged", vec![Reply(1, Value(2)), Reply(0, Value(1))]));
        out.push((
            "refresh-then-replies",
            vec![Press("refresh"), Reply(1, Value(1)), Reply(2, Value(2))],
        ));
        for hostile in Hostile::ALL {
            out.push((
                hostile.label(),
                vec![
                    Reply(0, Value(1)),
                    Reply(1, Answer::Hostile(hostile)),
                    Input::Observe,
                ],
            ));
        }
    }
    out
}
