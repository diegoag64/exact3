use crate::{CollectionId, Descriptor, SourceId};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// An engine opening error identifies the declaration or store to correct.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DescriptorError {
    DuplicateSource(SourceId),
    DuplicateCollection(CollectionId),
    DuplicateField(CollectionId, u32),
    MissingField(CollectionId, u32),
    NullableProjection(CollectionId, u32),
    EmptyPrimary(CollectionId),
    InvalidPrefix(CollectionId),
    UnknownCollection(SourceId, CollectionId),
    DuplicateOwner(CollectionId, SourceId, SourceId),
    MissingOwner(CollectionId),
    OpenStore(CollectionId, &'static str),
}

impl fmt::Display for DescriptorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::DuplicateSource(id) => write!(f, "declare source {id} once"),
            Self::DuplicateCollection(id) => write!(f, "declare collection {id} once"),
            Self::DuplicateField(id, field) => {
                write!(f, "declare field {field} once in collection {id}")
            }
            Self::MissingField(id, field) => {
                write!(f, "declare projected field {field} in collection {id}")
            }
            Self::NullableProjection(id, field) => write!(
                f,
                "use a non-null projection for field {field} in collection {id}"
            ),
            Self::EmptyPrimary(id) => write!(f, "declare a primary key for collection {id}"),
            Self::InvalidPrefix(id) => {
                write!(f, "fit the prefix inside the order for collection {id}")
            }
            Self::UnknownCollection(source, id) => {
                write!(f, "declare collection {id} listed by source {source}")
            }
            Self::DuplicateOwner(id, first, second) => write!(
                f,
                "list collection {id} once across sources {first} and {second}"
            ),
            Self::MissingOwner(id) => write!(f, "assign a source to collection {id}"),
            Self::OpenStore(id, remedy) => write!(f, "collection {id} open failed ({remedy})"),
        }
    }
}

impl std::error::Error for DescriptorError {}

impl Descriptor<'_> {
    pub fn validate(&self) -> Result<(), DescriptorError> {
        use DescriptorError::*;

        let mut collections = BTreeSet::new();
        for collection in self.collections {
            let id = collection.id;
            if !collections.insert(id) {
                return Err(DuplicateCollection(id));
            }
            let mut fields = BTreeMap::new();
            for field in collection.fields {
                if fields.insert(field.number, field.nullable).is_some() {
                    return Err(DuplicateField(id, field.number));
                }
            }
            if collection.primary.is_empty() {
                return Err(EmptyPrimary(id));
            }
            if collection.prefix_len > collection.order.len() {
                return Err(InvalidPrefix(id));
            }
            for number in collection
                .primary
                .iter()
                .copied()
                .chain(collection.order.iter().map(|p| p.field))
            {
                match fields.get(&number) {
                    None => return Err(MissingField(id, number)),
                    Some(true) => return Err(NullableProjection(id, number)),
                    Some(false) => {}
                }
            }
        }

        let mut sources = BTreeSet::new();
        let mut owners = BTreeMap::new();
        for source in self.sources {
            if !sources.insert(source.id) {
                return Err(DuplicateSource(source.id));
            }
            for &id in source.collections {
                if !collections.contains(&id) {
                    return Err(UnknownCollection(source.id, id));
                }
                if let Some(first) = owners.insert(id, source.id) {
                    return Err(DuplicateOwner(id, first, source.id));
                }
            }
        }
        if let Some(id) = collections.into_iter().find(|id| !owners.contains_key(id)) {
            return Err(MissingOwner(id));
        }
        Ok(())
    }
}
