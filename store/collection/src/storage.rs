//! Ordered key families and the durable primary record.

use exact_collection_api::{
    Collection, CollectionId, Identity, Invalid, Position, Refusal, Row, SourceId, Value, Wire,
};
use exact_store_api::validate_key;

const PRIMARY_VERSION: u8 = 1;
// A collection in this slice declares one order.
const ORDER: u32 = 1;
pub(crate) const INITIAL_GENERATION: u64 = 0;

fn prefix(tag: u8, id: u32) -> [u8; 6] {
    let [a, b, c, d] = id.to_be_bytes();
    [tag, 1, a, b, c, d]
}

pub fn collection_prefix(collection: CollectionId) -> [u8; 6] {
    prefix(b'C', collection)
}

pub fn head_key(source: SourceId) -> Vec<u8> {
    [prefix(b'S', source).as_slice(), b"head"].concat()
}

pub fn state_key(source: SourceId) -> Vec<u8> {
    [prefix(b'S', source).as_slice(), b"state"].concat()
}

pub fn primary_key(collection: &Collection<'_>, key: &[Value]) -> Result<Vec<u8>, Refusal> {
    let mut bytes = collection_prefix(collection.id).to_vec();
    bytes.push(1);
    bytes.extend(collection.key(key).map_err(|_| Refusal::WrongKey)?);
    validate_key(&bytes).map_err(|_| Refusal::WrongKey)?;
    Ok(bytes)
}

/// The order ID and encoded prefix precede the generation and interleaved position bytes.
pub fn order_key(
    collection: &Collection<'_>,
    position: &Position,
    generation: u64,
) -> Result<Vec<u8>, Refusal> {
    let mut bytes = collection_prefix(collection.id).to_vec();
    bytes.push(2);
    bytes.extend(ORDER.to_be_bytes());
    let prefix = position
        .order
        .get(..collection.prefix_len)
        .ok_or(Refusal::WrongKey)?;
    bytes.extend(
        collection
            .prefix_key(prefix)
            .map_err(|_| Refusal::WrongKey)?,
    );
    bytes.extend(generation.to_be_bytes());
    bytes.extend(
        collection
            .position_key(position)
            .map_err(|_| Refusal::WrongKey)?,
    );
    validate_key(&bytes).map_err(|_| Refusal::WrongKey)?;
    Ok(bytes)
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrimaryRecord {
    pub body: Row,
    pub identity: Identity,
    pub position: Position,
    pub generation: u64,
    pub stamp: u64,
}

impl PrimaryRecord {
    pub fn encode(&self) -> Result<Vec<u8>, Invalid> {
        let mut bytes = vec![PRIMARY_VERSION];
        self.body.write(&mut bytes)?;
        self.identity.write(&mut bytes)?;
        self.position.write(&mut bytes)?;
        self.generation.write(&mut bytes)?;
        self.stamp.write(&mut bytes)?;
        Ok(bytes)
    }

    pub fn decode(mut bytes: &[u8]) -> Result<Self, Invalid> {
        if u8::read(&mut bytes)? != PRIMARY_VERSION {
            return Err(Invalid::Version);
        }
        let record = Self {
            body: Row::read(&mut bytes)?,
            identity: Identity::read(&mut bytes)?,
            position: Position::read(&mut bytes)?,
            generation: u64::read(&mut bytes)?,
            stamp: u64::read(&mut bytes)?,
        };
        if !bytes.is_empty() {
            return Err(Invalid::Trailing);
        }
        Ok(record)
    }

    pub(crate) fn visible(&self) -> bool {
        self.generation == INITIAL_GENERATION
    }
}

pub(crate) fn read_head(value: Option<Vec<u8>>) -> Result<u64, Refusal> {
    value.map_or(Ok(0), |bytes| {
        bytes
            .as_slice()
            .try_into()
            .map(u64::from_be_bytes)
            .map_err(|_| Refusal::DamagedStore)
    })
}

pub(crate) fn read_primary(
    collection: &Collection<'_>,
    key: &[u8],
    value: Option<Vec<u8>>,
) -> Result<Option<PrimaryRecord>, Refusal> {
    value
        .map(|bytes| {
            let record = PrimaryRecord::decode(&bytes).map_err(|_| Refusal::DamagedStore)?;
            let projected = collection
                .position(&record.body)
                .map_err(|error| match error {
                    Invalid::Shape => Refusal::SchemaChanged,
                    _ => Refusal::DamagedStore,
                })?;
            if record.identity.collection != collection.id
                || projected != record.position
                || primary_key(collection, &record.position.key)
                    .map_err(|_| Refusal::DamagedStore)?
                    != key
            {
                return Err(Refusal::DamagedStore);
            }
            Ok(record)
        })
        .transpose()
}
