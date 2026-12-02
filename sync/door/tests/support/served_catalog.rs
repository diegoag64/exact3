use exact_collection_api::{Collection, Descriptor, Field, Holding, Projection, Scalar, Source};
use exact_sync_api::Limits;
use exact_sync_device::{Binding, Table};

pub(super) const APP: &str = "dev.exact.notes";
pub(super) const NAME: &str = "notes";
pub(super) const SHAPE: u32 = 7;
pub(super) const VERSION: u32 = 9;
pub(super) const INCARNATION: u64 = 1;
pub(super) const LIMITS: Limits = Limits {
    run: 64,
    kept: 192,
    rows: 256,
    gone: 256,
    pending: 64,
};
pub(super) const ID: u32 = 874267116;
pub(super) const BINDING: Binding = Binding {
    source: 3,
    notes: Table {
        collection: ID,
        shape: 1,
        version: 1,
    },
    drafts: Table {
        collection: 2,
        shape: 2,
        version: 1,
    },
};

const fn field(number: u32, scalar: Scalar) -> Field {
    Field {
        number,
        scalar,
        nullable: false,
        apart: None,
    }
}

pub(super) const CATALOG: Descriptor<'static> = Descriptor {
    sources: &[Source {
        id: BINDING.source,
        collections: &[ID],
    }],
    collections: &[
        Collection {
            id: ID,
            holding: Holding::Resident,
            shape: BINDING.notes.shape,
            version: BINDING.notes.version,
            fields: &[
                field(1, Scalar::Text),
                field(2, Scalar::Text),
                field(3, Scalar::Text),
            ],
            primary: &[1],
            order: &[Projection {
                field: 1,
                descending: false,
            }],
            prefix_len: 0,
        },
        Collection {
            id: BINDING.drafts.collection,
            holding: Holding::Resident,
            shape: BINDING.drafts.shape,
            version: BINDING.drafts.version,
            fields: &[field(1, Scalar::Bytes), field(2, Scalar::Bytes)],
            primary: &[1],
            order: &[],
            prefix_len: 0,
        },
    ],
};
