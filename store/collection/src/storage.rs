//! Ordered key families and the durable primary record.

pub use exact_collection_api::{field_key, Summary};
use exact_collection_api::{
    Apart, Collection, CollectionId, Cut, Identity, Invalid, Position, Refusal, Row, Scalar,
    SourceId, Value, Wire,
};
use exact_store_api::{validate_key, Bound, Range, Store, MAX_KEY_BYTES};

/// Every field inline. Still written for a record that holds no summary.
const PRIMARY_VERSION: u8 = 1;
/// A field stored apart is a summary in the body's place (LLP 1172.026.005 §4).
const APART_VERSION: u8 = 2;
// A collection in this slice declares one order.
const ORDER: u32 = 1;

fn prefix(tag: u8, id: u32) -> [u8; 6] {
    let [a, b, c, d] = id.to_be_bytes();
    [tag, 1, a, b, c, d]
}

pub fn collection_prefix(collection: CollectionId) -> [u8; 6] {
    prefix(b'C', collection)
}

pub(crate) fn family_key(collection: CollectionId, family: u8, ordered: bool) -> Vec<u8> {
    let mut bytes = collection_prefix(collection).to_vec();
    bytes.push(family);
    if ordered {
        bytes.extend(ORDER.to_be_bytes());
    }
    bytes
}

pub fn head_key(source: SourceId) -> Vec<u8> {
    [prefix(b'S', source).as_slice(), b"head"].concat()
}

pub fn state_key(source: SourceId) -> Vec<u8> {
    [prefix(b'S', source).as_slice(), b"state"].concat()
}

const RECORD: &[u8] = b"record/";
const RECORD_PREFIX_BYTES: usize = 6 + RECORD.len();
const MAX_RECORD_NAME: usize = MAX_KEY_BYTES - RECORD_PREFIX_BYTES;

fn source_record_key(source: SourceId, name: &[u8]) -> Vec<u8> {
    [prefix(b'S', source).as_slice(), RECORD, name].concat()
}

pub(crate) fn named_record_key(source: SourceId, name: &[u8]) -> Result<Vec<u8>, Refusal> {
    if !(1..=MAX_RECORD_NAME).contains(&name.len()) {
        return Err(Refusal::WrongKey);
    }
    Ok(source_record_key(source, name))
}

pub(crate) fn visit_records(
    store: &impl Store,
    source: SourceId,
    prefix: &[u8],
    after: Option<&[u8]>,
    limit: usize,
    visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
) -> Result<(), Refusal> {
    if prefix.len() > MAX_RECORD_NAME {
        return Err(Refusal::WrongKey);
    }
    let start = source_record_key(source, prefix);
    let mut end = start.clone();
    let last = end
        .iter()
        .rposition(|&byte| byte != u8::MAX)
        .expect("record family has a prefix");
    end.truncate(last + 1);
    end[last] += 1;
    let resume = match after {
        Some(name) if name.starts_with(prefix) => Some(named_record_key(source, name)?),
        None => None,
        _ => return Err(Refusal::WrongKey),
    };
    let lo = resume
        .as_deref()
        .map_or(Bound::Included(start.as_slice()), Bound::Excluded);
    store
        .range(
            Range {
                lo,
                hi: Bound::Excluded(&end),
                limit,
                reverse: false,
            },
            &mut |key, value| visit(&key[RECORD_PREFIX_BYTES..], value),
        )
        .map_err(crate::store_refusal)
}

pub fn primary_key(collection: &Collection<'_>, key: &[Value]) -> Result<Vec<u8>, Refusal> {
    // The collection prefix takes six bytes, the family one, and a field number four.
    let limit = MAX_KEY_BYTES - 7 - 4 * usize::from(marker(collection).is_some());
    let key = collection
        .key_with_limit(key, limit)
        .map_err(|_| Refusal::WrongKey)?;
    let mut bytes = family_key(collection.id, 1, false);
    bytes.extend(key);
    Ok(bytes)
}

/// The collection's mark, which carries what the engine does for fields apart.
pub fn marker<'a>(collection: &'a Collection<'_>) -> Option<&'a Apart> {
    collection
        .fields
        .iter()
        .find_map(|field| field.apart.as_ref())
}

pub(crate) fn order_prefix(collection: CollectionId, prefix: &[u8], generation: u64) -> Vec<u8> {
    let mut bytes = family_key(collection, 2, true);
    bytes.extend(prefix);
    bytes.extend(generation.to_be_bytes());
    bytes
}

/// The order ID and encoded prefix precede the generation and interleaved position bytes.
pub fn order_key(
    collection: &Collection<'_>,
    position: &Position,
    generation: u64,
) -> Result<Vec<u8>, Refusal> {
    let prefix = position
        .order
        .get(..collection.prefix_len)
        .ok_or(Refusal::WrongKey)?;
    let prefix = collection
        .prefix_key(prefix)
        .map_err(|_| Refusal::WrongKey)?;
    let mut bytes = order_prefix(collection.id, &prefix, generation);
    bytes.extend(
        collection
            .position_key(position)
            .map_err(|_| Refusal::WrongKey)?,
    );
    validate_key(&bytes).map_err(|_| Refusal::WrongKey)?;
    Ok(bytes)
}

/// `body` holds null in each slot `apart` summarizes, until a read assembles the row.
#[derive(Clone, Debug, PartialEq)]
pub struct PrimaryRecord {
    pub body: Row,
    pub identity: Identity,
    pub position: Position,
    pub generation: u64,
    pub stamp: u64,
    pub apart: Vec<Summary>,
}

impl PrimaryRecord {
    /// `apart` is the collection's mark, needed only when the record holds a summary.
    pub fn encode(&self, apart: Option<&Apart>) -> Result<Vec<u8>, Invalid> {
        let mut bytes;
        if self.apart.is_empty() {
            bytes = vec![PRIMARY_VERSION];
            self.body.write(&mut bytes)?;
        } else {
            bytes = vec![APART_VERSION];
            (apart.ok_or(Invalid::Projection)?.encode)(&self.body, &self.apart, &mut bytes)?;
        }
        self.identity.write(&mut bytes)?;
        self.position.write(&mut bytes)?;
        self.generation.write(&mut bytes)?;
        self.stamp.write(&mut bytes)?;
        Ok(bytes)
    }

    /// A version-2 record is read only through the collection's mark.
    pub fn decode(mut bytes: &[u8], apart: Option<&Apart>) -> Result<Self, Invalid> {
        let (body, apart) = match u8::read(&mut bytes)? {
            PRIMARY_VERSION => (Row::read(&mut bytes)?, Vec::new()),
            APART_VERSION => (apart.ok_or(Invalid::Version)?.decode)(&mut bytes)?,
            _ => return Err(Invalid::Version),
        };
        let record = Self {
            body,
            identity: Identity::read(&mut bytes)?,
            position: Position::read(&mut bytes)?,
            generation: u64::read(&mut bytes)?,
            stamp: u64::read(&mut bytes)?,
            apart,
        };
        if !bytes.is_empty() {
            return Err(Invalid::Trailing);
        }
        Ok(record)
    }
}

/// Reads a whole row from the values a whole-row read returned: the record's, then its
/// field keys' when the collection stores a field apart.
pub(crate) fn read_row(
    collection: &Collection<'_>,
    key: &[u8],
    values: &mut exact_collection_api::Values,
) -> Result<Option<PrimaryRecord>, Refusal> {
    let mut record = read_primary(collection, key, values.next().ok_or(Refusal::DamagedStore)?)?;
    if let Some(mark) = marker(collection) {
        let parts = record.as_mut().map(|r| (&mut r.body, &r.apart[..]));
        if !(mark.fill_row)(collection, parts, values) {
            return Err(Refusal::DamagedStore);
        }
    }
    Ok(record)
}

pub(crate) fn read_head(value: Option<Vec<u8>>) -> Result<u64, Refusal> {
    value.map_or(Ok(0), |bytes| crate::coverage::number(&bytes))
}

/// The record alone, as an edit reads it: fields apart stay summaries.
pub(crate) fn read_primary(
    collection: &Collection<'_>,
    key: &[u8],
    value: Option<Vec<u8>>,
) -> Result<Option<PrimaryRecord>, Refusal> {
    value
        .map(|bytes| {
            let record = PrimaryRecord::decode(&bytes, marker(collection))
                .map_err(|_| Refusal::DamagedStore)?;
            let projected = match marker(collection) {
                Some(mark) if !record.apart.is_empty() => {
                    (mark.position)(collection, &record.body, &record.apart)
                }
                _ => collection.position(&record.body),
            }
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

/// The typed suffix projections end before the ascending, encoded primary key.
pub(crate) fn primary_from_position(
    collection: &Collection<'_>,
    position: &[u8],
) -> Result<Vec<u8>, Refusal> {
    let mut encoded = position
        .strip_prefix(&[1])
        .and_then(|tail| tail.strip_suffix(&[1]))
        .ok_or(Refusal::DamagedStore)?;
    for projection in &collection.order[collection.prefix_len..] {
        let field = collection
            .fields
            .iter()
            .find(|field| field.number == projection.field)
            .ok_or(Refusal::DamagedStore)?;
        encoded = after_component(encoded, field.scalar, projection.descending)?;
    }
    if encoded.is_empty() {
        return Err(Refusal::DamagedStore);
    }
    let mut primary = family_key(collection.id, 1, false);
    primary.extend(encoded);
    Ok(primary)
}

fn after_escaped(mut bytes: &[u8], descending: bool) -> Result<&[u8], Refusal> {
    let zero = if descending { 255 } else { 0 };
    loop {
        let at = bytes
            .iter()
            .position(|&byte| byte == zero)
            .ok_or(Refusal::DamagedStore)?;
        let (&following, rest) = bytes
            .get(at + 1..)
            .and_then(|tail| tail.split_first())
            .ok_or(Refusal::DamagedStore)?;
        if following == zero {
            return Ok(rest);
        }
        if following != !zero {
            return Err(Refusal::DamagedStore);
        }
        bytes = rest;
    }
}

pub(crate) fn decode_cut(
    collection: &Collection<'_>,
    prefix: &[Value],
    cut: &[u8],
) -> Result<Cut, Refusal> {
    match cut {
        [0] => Ok(Cut::Low),
        [2] => Ok(Cut::High),
        [1, contents @ .., discriminant] => {
            let mut input = contents;
            let mut order = prefix.to_vec();
            for projection in &collection.order[collection.prefix_len..] {
                order.push(component(
                    collection,
                    &mut input,
                    projection.field,
                    projection.descending,
                )?);
            }
            let key = collection
                .primary
                .iter()
                .map(|field| component(collection, &mut input, *field, false))
                .collect::<Result<_, _>>()?;
            if !input.is_empty() {
                return Err(Refusal::DamagedStore);
            }
            let position = Position { order, key };
            match discriminant {
                0 => Ok(Cut::Before(position)),
                2 => Ok(Cut::After(position)),
                _ => Err(Refusal::DamagedStore),
            }
        }
        _ => Err(Refusal::DamagedStore),
    }
}

fn component(
    collection: &Collection<'_>,
    input: &mut &[u8],
    field: u32,
    descending: bool,
) -> Result<Value, Refusal> {
    let field = collection.fields.iter().find(|f| f.number == field);
    let scalar = field.ok_or(Refusal::DamagedStore)?.scalar;
    const SIGN: u64 = 1 << 63;
    let bytes = *input;
    *input = after_component(bytes, scalar, descending)?;
    let part = &bytes[..bytes.len() - input.len()];
    let flip = |byte: u8| if descending { !byte } else { byte };
    match scalar {
        Scalar::Boolean => match flip(part[0]) {
            0 => Ok(Value::Boolean(false)),
            1 => Ok(Value::Boolean(true)),
            _ => Err(Refusal::DamagedStore),
        },
        Scalar::Text | Scalar::Bytes => {
            let mut encoded = part[..part.len() - 2].iter().copied().map(flip);
            let mut decoded = Vec::new();
            while let Some(byte) = encoded.next() {
                decoded.push(byte);
                if byte == 0 {
                    encoded.next();
                }
            }
            if scalar == Scalar::Text {
                String::from_utf8(decoded)
                    .map(Value::Text)
                    .map_err(|_| Refusal::DamagedStore)
            } else {
                Ok(Value::Bytes(decoded))
            }
        }
        _ => {
            let raw = u64::from_be_bytes(part.try_into().map_err(|_| Refusal::DamagedStore)?);
            let value = if descending { !raw } else { raw };
            Ok(match scalar {
                Scalar::Unsigned => Value::Unsigned(value),
                Scalar::Signed => Value::Signed((value ^ SIGN) as i64),
                _ => Value::Number(f64::from_bits(if value & SIGN == 0 {
                    !value
                } else {
                    value ^ SIGN
                })),
            })
        }
    }
}

fn after_component(bytes: &[u8], scalar: Scalar, descending: bool) -> Result<&[u8], Refusal> {
    match scalar {
        Scalar::Boolean => bytes.get(1..).ok_or(Refusal::DamagedStore),
        Scalar::Unsigned | Scalar::Signed | Scalar::Number => {
            bytes.get(8..).ok_or(Refusal::DamagedStore)
        }
        Scalar::Text | Scalar::Bytes => after_escaped(bytes, descending),
    }
}

/// Order locators have no value. A bounded read returns full keys for point and page callers.
pub(crate) fn visit_order(
    store: &impl Store,
    range: Range<'_>,
    mut visit: impl FnMut(&[u8]) -> Result<(), Refusal>,
) -> Result<(), Refusal> {
    let mut result = Ok(());
    store
        .range(range, &mut |key, value| {
            result = if value.is_empty() {
                visit(key)
            } else {
                Err(Refusal::DamagedStore)
            };
            result.is_ok()
        })
        .map_err(crate::store_refusal)?;
    result
}
