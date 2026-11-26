use exact_collection_api::*;

pub const MESSAGES: CollectionId = 7;
pub const ARCHIVE: CollectionId = 8;
pub const OTHER_MESSAGES: CollectionId = 9;
pub const CHAT: SourceId = 3;
pub const OTHER: SourceId = 4;

const FIELDS: &[Field] = &[
    Field {
        number: 10,
        scalar: Scalar::Text,
        nullable: false,
    },
    Field {
        number: 20,
        scalar: Scalar::Text,
        nullable: false,
    },
    Field {
        number: 30,
        scalar: Scalar::Number,
        nullable: false,
    },
    Field {
        number: 40,
        scalar: Scalar::Text,
        nullable: false,
    },
    Field {
        number: 50,
        scalar: Scalar::Text,
        nullable: false,
    },
];
const ORDER: &[Projection] = &[
    Projection {
        field: 20,
        descending: false,
    },
    Projection {
        field: 30,
        descending: false,
    },
];
const fn messages(id: CollectionId) -> Collection<'static> {
    Collection {
        id,
        holding: Holding::Windowed,
        shape: 2,
        version: 1,
        fields: FIELDS,
        primary: &[10],
        order: ORDER,
        prefix_len: 1,
    }
}

pub static SCHEMA: Descriptor<'static> = Descriptor {
    sources: &[
        Source {
            id: CHAT,
            collections: &[MESSAGES, ARCHIVE],
        },
        Source {
            id: OTHER,
            collections: &[OTHER_MESSAGES],
        },
    ],
    collections: &[
        messages(MESSAGES),
        messages(ARCHIVE),
        messages(OTHER_MESSAGES),
    ],
};

#[derive(Clone)]
pub struct Message {
    pub id: String,
    pub thread: String,
    pub sent_at: f64,
    pub from: String,
    pub text: String,
}

impl Message {
    pub fn row(self) -> Row {
        let Self {
            id,
            thread,
            sent_at,
            from,
            text,
        } = self;
        Row {
            shape: 2,
            version: 1,
            fields: vec![
                Value::Text(id),
                Value::Text(thread),
                Value::Number(sent_at),
                Value::Text(from),
                Value::Text(text),
            ],
        }
    }

    pub fn from_row(row: Row) -> Self {
        let Row {
            shape,
            version,
            fields,
        } = row;
        assert_eq!((shape, version), (2, 1));
        let [Value::Text(id), Value::Text(thread), Value::Number(sent_at), Value::Text(from), Value::Text(text)]: [Value; 5] =
            fields
                .try_into()
                .unwrap_or_else(|_: Vec<Value>| panic!("message has five fields"))
        else {
            panic!("message field types differ from its descriptor")
        };
        Self {
            id,
            thread,
            sent_at,
            from,
            text,
        }
    }
}

pub fn message(id: &str, sent_at: f64) -> Row {
    Message {
        id: id.into(),
        thread: "room\0".into(),
        sent_at,
        from: "sender".into(),
        text: "body".into(),
    }
    .row()
}

pub fn key(id: &str) -> Key {
    vec![Value::Text(id.into())]
}

pub fn all() -> Span {
    Span {
        prefix: key("room\0"),
        lo: Cut::Low,
        hi: Cut::High,
    }
}

pub fn demand(anchor: Anchor) -> Demand {
    Demand {
        collection: MESSAGES,
        prefix: all().prefix,
        anchor,
        before: 0,
        after: 0,
        velocity_rows_per_second: 0.0,
    }
}

pub fn delta(edit: DeltaEdit) -> Delta {
    Delta {
        collection: MESSAGES,
        edit,
    }
}

pub fn batch(seq: u64, deltas: impl IntoIterator<Item = Delta>) -> Batch {
    Batch {
        source: CHAT,
        seq,
        state: SourceState::Keep,
        durability: Durability::Strict,
        deltas: deltas.into_iter().collect(),
    }
}

pub fn roundtrip<T: Record + std::fmt::Debug + PartialEq>(value: &T) -> T {
    let bytes = encode(&SCHEMA, value).unwrap();
    let decoded = decode(&SCHEMA, &bytes).unwrap();
    assert_eq!(value, &decoded);
    decoded
}
