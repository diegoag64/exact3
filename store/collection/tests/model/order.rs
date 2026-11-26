use exact_collection_api::*;
use std::cmp::Ordering;

pub fn compare(left: &Value, right: &Value) -> Ordering {
    match (left, right) {
        (Value::Null, Value::Null) => Ordering::Equal,
        (Value::Unsigned(a), Value::Unsigned(b)) => a.cmp(b),
        (Value::Signed(a), Value::Signed(b)) => a.cmp(b),
        (Value::Number(a), Value::Number(b)) => a.partial_cmp(b).expect("validated finite numbers"),
        (Value::Boolean(a), Value::Boolean(b)) => a.cmp(b),
        (Value::Text(a), Value::Text(b)) => a.cmp(b),
        (Value::Bytes(a), Value::Bytes(b)) => a.cmp(b),
        _ => panic!("compared different scalar types in a projection"),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogicalKey(pub Key);
impl Eq for LogicalKey {}
impl PartialOrd for LogicalKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for LogicalKey {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0
            .iter()
            .zip(&other.0)
            .map(|(a, b)| compare(a, b))
            .find(|order| order.is_ne())
            .unwrap_or_else(|| self.0.len().cmp(&other.0.len()))
    }
}

pub fn position_cmp(collection: &Collection<'_>, left: &Position, right: &Position) -> Ordering {
    left.order
        .iter()
        .zip(&right.order)
        .zip(collection.order)
        .find_map(|((a, b), field)| {
            let order = compare(a, b);
            order.is_ne().then_some(if field.descending {
                order.reverse()
            } else {
                order
            })
        })
        .unwrap_or_else(|| {
            left.key
                .iter()
                .zip(&right.key)
                .map(|(a, b)| compare(a, b))
                .find(|order| order.is_ne())
                .unwrap_or(Ordering::Equal)
        })
}

pub fn cut_cmp(collection: &Collection<'_>, left: &Cut, right: &Cut) -> Ordering {
    use Cut::*;
    match (left, right) {
        (Low, Low) | (High, High) => Ordering::Equal,
        (Low, _) | (_, High) => Ordering::Less,
        (High, _) | (_, Low) => Ordering::Greater,
        (Before(a), Before(b)) | (After(a), After(b)) => position_cmp(collection, a, b),
        (Before(a), After(b)) => position_cmp(collection, a, b).then(Ordering::Less),
        (After(a), Before(b)) => position_cmp(collection, a, b).then(Ordering::Greater),
    }
}

pub fn attach(collection: &Collection<'_>, row: Row) -> Result<Presented, Refusal> {
    let Row {
        shape,
        version,
        fields,
    } = &row;
    if (*shape, *version) != (collection.shape, collection.version)
        || fields.len() != collection.fields.len()
    {
        return Err(Refusal::WrongShape);
    }
    for (value, field) in fields.iter().zip(collection.fields) {
        if !matches_field(field, value) {
            return Err(match value {
                Value::Number(n) if !n.is_finite() => Refusal::WrongNumber,
                _ => Refusal::WrongShape,
            });
        }
    }
    let projected = |number| {
        let index = collection
            .fields
            .iter()
            .position(|field| field.number == number && !field.nullable)
            .ok_or(Refusal::WrongKey)?;
        Ok(fields[index].clone())
    };
    let order = collection
        .order
        .iter()
        .map(|p| projected(p.field))
        .collect::<Result<_, _>>()?;
    let key: Key = collection
        .primary
        .iter()
        .copied()
        .map(projected)
        .collect::<Result<_, _>>()?;
    let identity = Identity {
        collection: collection.id,
        key: key.clone(),
    };
    Ok(Presented {
        at: Located {
            identity,
            position: Position { order, key },
        },
        row,
    })
}

fn matches_field(field: &Field, value: &Value) -> bool {
    let scalar = match value {
        Value::Null => return field.nullable,
        Value::Unsigned(_) => Scalar::Unsigned,
        Value::Signed(_) => Scalar::Signed,
        Value::Number(number) => return field.scalar == Scalar::Number && number.is_finite(),
        Value::Boolean(_) => Scalar::Boolean,
        Value::Text(_) => Scalar::Text,
        Value::Bytes(_) => Scalar::Bytes,
    };
    field.scalar == scalar
}

pub fn projection(
    collection: &Collection<'_>,
    values: &[Value],
    fields: impl ExactSizeIterator<Item = u32>,
) -> bool {
    values.len() == fields.len()
        && fields.zip(values).all(|(number, value)| {
            collection.fields.iter().any(|field| {
                field.number == number && !field.nullable && matches_field(field, value)
            })
        })
}

pub fn valid_span(collection: &Collection<'_>, span: &Span) -> bool {
    let sorted_fields = || collection.order.iter().map(|p| p.field);
    projection(
        collection,
        &span.prefix,
        sorted_fields().take(collection.prefix_len),
    ) && [&span.lo, &span.hi].into_iter().all(|cut| match cut {
        Cut::Low | Cut::High => true,
        Cut::Before(p) | Cut::After(p) => {
            p.order.starts_with(&span.prefix)
                && projection(collection, &p.order, sorted_fields())
                && projection(collection, &p.key, collection.primary.iter().copied())
        }
    }) && cut_cmp(collection, &span.lo, &span.hi).is_lt()
}

pub fn contains(collection: &Collection<'_>, span: &Span, pos: &Position) -> bool {
    pos.order.starts_with(&span.prefix)
        && cut_cmp(collection, &span.lo, &Cut::Before(pos.clone())).is_le()
        && cut_cmp(collection, &Cut::After(pos.clone()), &span.hi).is_le()
}

pub fn intersects(collection: &Collection<'_>, a: &Span, b: &Span) -> bool {
    a.prefix == b.prefix
        && cut_cmp(collection, &a.lo, &b.hi).is_lt()
        && cut_cmp(collection, &b.lo, &a.hi).is_lt()
}

pub fn validate_key(collection: &Collection<'_>, key: &[Value]) -> Result<(), Refusal> {
    if !projection(collection, key, collection.primary.iter().copied()) {
        return Err(Refusal::WrongKey);
    }
    crate::price::primary_bytes(key).map(drop)
}
