//! Ordered key families and the durable primary record.

use exact_collection_api::{
    Collection, CollectionId, Cut, Identity, Invalid, Position, Refusal, Row, Scalar, SourceId,
    Value, Wire,
};
use exact_store_api::{validate_key, Range, Store};

const PRIMARY_VERSION: u8 = 1;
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

pub fn primary_key(collection: &Collection<'_>, key: &[Value]) -> Result<Vec<u8>, Refusal> {
    let mut bytes = family_key(collection.id, 1, false);
    bytes.extend(collection.key(key).map_err(|_| Refusal::WrongKey)?);
    validate_key(&bytes).map_err(|_| Refusal::WrongKey)?;
    Ok(bytes)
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
}

pub(crate) fn read_head(value: Option<Vec<u8>>) -> Result<u64, Refusal> {
    value.map_or(Ok(0), |bytes| crate::coverage::number(&bytes))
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
        .map_err(crate::definite_refusal)?;
    result
}
