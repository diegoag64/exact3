use exact_collection_api::{Collection, Descriptor, Field, Holding, Projection, Scalar};

pub(crate) static SCHEMA: Descriptor<'static> = Descriptor {
    sources: &[exact_collection_api::Source {
        id: 1,
        collections: &[1],
    }],
    collections: &[Collection {
        id: 1,
        holding: Holding::Windowed,
        shape: 1,
        version: 1,
        fields: &[
            Field {
                number: 1,
                scalar: Scalar::Unsigned,
                nullable: false,
                apart: None,
            },
            Field {
                number: 2,
                scalar: Scalar::Bytes,
                nullable: false,
                apart: None,
            },
        ],
        primary: &[1],
        order: &[Projection {
            field: 1,
            descending: false,
        }],
        prefix_len: 0,
    }],
};
