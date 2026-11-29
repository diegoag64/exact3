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
        apart: None,
    },
    Field {
        number: 20,
        scalar: Scalar::Text,
        nullable: false,
        apart: None,
    },
    Field {
        number: 30,
        scalar: Scalar::Number,
        nullable: false,
        apart: None,
    },
    Field {
        number: 40,
        scalar: Scalar::Text,
        nullable: false,
        apart: None,
    },
    Field {
        number: 50,
        scalar: Scalar::Text,
        nullable: false,
        apart: None,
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
// The text is stored apart (a collection stores at most one); the id, thread and time are the
// key and order.
const APART_FIELDS: &[Field] = &[
    field(10, Scalar::Text, false),
    field(20, Scalar::Text, false),
    field(30, Scalar::Number, false),
    field(40, Scalar::Text, false),
    Field {
        apart: APART,
        ..field(50, Scalar::Text, false)
    },
];

const fn messages(id: CollectionId) -> Collection<'static> {
    messages_with(id, FIELDS)
}

const fn messages_with(id: CollectionId, fields: &'static [Field]) -> Collection<'static> {
    Collection {
        id,
        holding: Holding::Windowed,
        shape: 2,
        version: 1,
        fields,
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

/// `SCHEMA` with two fields stored apart: the same rows, another storage layout.
pub static APART_SCHEMA: Descriptor<'static> = Descriptor {
    sources: SCHEMA.sources,
    collections: &[
        messages_with(MESSAGES, APART_FIELDS),
        messages_with(ARCHIVE, APART_FIELDS),
        messages_with(OTHER_MESSAGES, APART_FIELDS),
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
    roundtrip_with(&SCHEMA, value)
}

pub fn roundtrip_with<T: Record + std::fmt::Debug + PartialEq>(
    schema: &Descriptor<'_>,
    value: &T,
) -> T {
    let bytes = encode(schema, value).unwrap();
    let decoded = decode(schema, &bytes).unwrap();
    assert_eq!(value, &decoded);
    decoded
}

const fn field(number: u32, scalar: Scalar, nullable: bool) -> Field {
    Field {
        number,
        scalar,
        nullable,
        apart: None,
    }
}

const MIXED_FIELDS: &[Field] = &[
    field(1, Scalar::Unsigned, false),
    field(2, Scalar::Signed, false),
    field(3, Scalar::Number, false),
    field(4, Scalar::Boolean, false),
    field(5, Scalar::Text, false),
    field(6, Scalar::Bytes, false),
    field(7, Scalar::Unsigned, false),
    field(8, Scalar::Signed, false),
    field(9, Scalar::Number, false),
    field(10, Scalar::Boolean, false),
    field(11, Scalar::Text, false),
    field(12, Scalar::Bytes, false),
    field(13, Scalar::Text, true),
    field(14, Scalar::Number, true),
];

const fn projections(reverse: bool) -> [Projection; 6] {
    [
        Projection {
            field: 7,
            descending: reverse,
        },
        Projection {
            field: 8,
            descending: !reverse,
        },
        Projection {
            field: 9,
            descending: reverse,
        },
        Projection {
            field: 10,
            descending: !reverse,
        },
        Projection {
            field: 11,
            descending: reverse,
        },
        Projection {
            field: 12,
            descending: !reverse,
        },
    ]
}

// The one nullable Text field outside the key and order is stored apart.
const MIXED_APART_FIELDS: &[Field] = &[
    field(1, Scalar::Unsigned, false),
    field(2, Scalar::Signed, false),
    field(3, Scalar::Number, false),
    field(4, Scalar::Boolean, false),
    field(5, Scalar::Text, false),
    field(6, Scalar::Bytes, false),
    field(7, Scalar::Unsigned, false),
    field(8, Scalar::Signed, false),
    field(9, Scalar::Number, false),
    field(10, Scalar::Boolean, false),
    field(11, Scalar::Text, false),
    field(12, Scalar::Bytes, false),
    Field {
        apart: APART,
        ..field(13, Scalar::Text, true)
    },
    field(14, Scalar::Number, true),
];

const fn mixed(id: CollectionId, order: &'static [Projection]) -> Collection<'static> {
    mixed_with(id, order, MIXED_FIELDS)
}

const fn mixed_with(
    id: CollectionId,
    order: &'static [Projection],
    fields: &'static [Field],
) -> Collection<'static> {
    Collection {
        id,
        holding: Holding::Windowed,
        shape: 3,
        version: 2,
        fields,
        primary: &[1, 2, 3, 4, 5, 6],
        order,
        prefix_len: 2,
    }
}

pub static MIXED_SCHEMA: Descriptor<'static> = Descriptor {
    sources: &[
        Source {
            id: CHAT,
            collections: &[MESSAGES],
        },
        Source {
            id: OTHER,
            collections: &[OTHER_MESSAGES],
        },
    ],
    collections: &[
        mixed(MESSAGES, &projections(false)),
        mixed(OTHER_MESSAGES, &projections(true)),
    ],
};

pub static MIXED_APART_SCHEMA: Descriptor<'static> = Descriptor {
    sources: MIXED_SCHEMA.sources,
    collections: &[
        mixed_with(MESSAGES, &projections(false), MIXED_APART_FIELDS),
        mixed_with(OTHER_MESSAGES, &projections(true), MIXED_APART_FIELDS),
    ],
};
