//! What the store remembers of a collection's layout: which fields it stores apart.

use crate::storage::{family_key, marker};
use exact_collection_api::{CollectionId, Descriptor, DescriptorError, Refusal};
use exact_store_api::Store;

pub use exact_collection_api::MAX_APART;

const LAYOUT_FAMILY: u8 = 7;

pub fn layout_key(collection: CollectionId) -> Vec<u8> {
    family_key(collection, LAYOUT_FAMILY, false)
}

/// Checks each collection's stored set of fields apart before any write. A schema that marks
/// nothing needs only that no collection holds a set; a marked schema compares the sets
/// through its mark.
pub(crate) fn open<S: Store>(
    schema: &Descriptor<'_>,
    store: &mut S,
) -> Result<(), DescriptorError> {
    if let Some(mark) = schema.collections.iter().find_map(marker) {
        return (mark.open)(schema, layout_key, store);
    }
    for collection in schema.collections {
        let id = collection.id;
        let stored = store.get(&layout_key(id));
        let stored =
            stored.map_err(|e| DescriptorError::OpenStore(id, crate::store_refusal(e).remedy()))?;
        if stored.is_some_and(|bytes| !bytes.is_empty()) {
            return Err(DescriptorError::OpenStore(
                id,
                Refusal::SchemaChanged.remedy(),
            ));
        }
    }
    Ok(())
}
