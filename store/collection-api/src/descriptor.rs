use crate::wire::canonical;
use crate::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Holding {
    Resident,
    Windowed,
    Scoped,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scalar {
    Unsigned,
    Signed,
    Number,
    Boolean,
    Text,
    Bytes,
}

/// Descriptor field order assigns value slots. Projections name field numbers.
pub struct Field {
    pub number: u32,
    pub scalar: Scalar,
    pub nullable: bool,
    /// `APART` keeps a Text or Bytes field under its own key, put only when its bytes change.
    pub apart: Option<Apart>,
}

pub struct Projection {
    pub field: u32,
    pub descending: bool,
}

pub struct Source<'a> {
    pub id: SourceId,
    pub collections: &'a [CollectionId],
}

pub struct Collection<'a> {
    pub id: CollectionId,
    pub holding: Holding,
    pub shape: u32,
    pub version: u32,
    pub fields: &'a [Field],
    pub primary: &'a [u32],
    pub order: &'a [Projection],
    pub prefix_len: usize,
}

#[derive(Default)]
pub struct Descriptor<'a> {
    pub sources: &'a [Source<'a>],
    pub collections: &'a [Collection<'a>],
}

impl Descriptor<'_> {
    pub fn collection(&self, id: CollectionId) -> Result<&Collection<'_>, Invalid> {
        self.collections
            .iter()
            .find(|row| row.id == id)
            .ok_or(Invalid::Collection)
    }

    pub fn bound(&self, source: SourceId, id: CollectionId) -> Result<&Collection<'_>, Invalid> {
        let source = self
            .sources
            .iter()
            .find(|row| row.id == source)
            .ok_or(Invalid::Source)?;
        require(source.collections.contains(&id), Invalid::Collection)?;
        self.collection(id)
    }
}

impl Collection<'_> {
    fn slot(&self, number: u32) -> Result<usize, Invalid> {
        self.fields
            .iter()
            .position(|field| field.number == number)
            .ok_or(Invalid::Projection)
    }

    pub fn position(&self, row: &Row) -> Result<Position, Invalid> {
        require(
            (row.shape, row.version) == (self.shape, self.version),
            Invalid::Shape,
        )?;
        if row.fields.len() != self.fields.len()
            || self.primary.is_empty()
            || self.prefix_len > self.order.len()
        {
            return Err(Invalid::Projection);
        }
        for (value, field) in row.fields.iter().zip(self.fields) {
            if value != &Value::Null || !field.nullable {
                field.check(value)?;
            }
        }
        let project = |number| {
            let index = self.slot(number)?;
            require(!self.fields[index].nullable, Invalid::Projection)?;
            Ok(row.fields[index].clone())
        };
        let order = self.order.iter().map(|p| project(p.field));
        let key = self.primary.iter().copied().map(project);
        Ok(Position {
            order: order.collect::<Result<_, _>>()?,
            key: key.collect::<Result<_, _>>()?,
        })
    }

    pub fn key(&self, key: &[Value]) -> Result<Vec<u8>, Invalid> {
        require(!self.primary.is_empty(), Invalid::Projection)?;
        self.components(key, self.primary.iter().map(|&field| (field, false)))
    }

    /// Refuses a primary key wider than the given bound before encoding any component.
    pub fn key_with_limit(&self, key: &[Value], limit: usize) -> Result<Vec<u8>, Invalid> {
        key.iter()
            .try_fold(limit, component_room)
            .ok_or(Invalid::Length)?;
        self.key(key)
    }

    pub fn prefix_key(&self, prefix: &[Value]) -> Result<Vec<u8>, Invalid> {
        let projections = self
            .order
            .get(..self.prefix_len)
            .ok_or(Invalid::Projection)?;
        self.components(prefix, order(projections))
    }

    /// A stored order key places the order prefix and generation before these position bytes.
    pub fn position_key(&self, position: &Position) -> Result<Vec<u8>, Invalid> {
        self.position_bytes(position, 1)
    }

    fn position_bytes(&self, position: &Position, discriminator: u8) -> Result<Vec<u8>, Invalid> {
        let (prefix, suffix) = position
            .order
            .split_at_checked(self.prefix_len)
            .ok_or(Invalid::Projection)?;
        self.prefix_key(prefix)?;
        let mut bytes = vec![1];
        bytes.extend(self.components(suffix, order(&self.order[self.prefix_len..]))?);
        bytes.extend(self.key(&position.key)?);
        bytes.push(discriminator);
        Ok(bytes)
    }

    pub fn cut_key(&self, prefix: &[Value], cut: &Cut) -> Result<Vec<u8>, Invalid> {
        self.prefix_key(prefix)?;
        match cut {
            Cut::Low => Ok(vec![0]),
            Cut::High => Ok(vec![2]),
            Cut::Before(position) | Cut::After(position) => {
                require(position.order.starts_with(prefix), Invalid::Projection)?;
                self.position_bytes(position, if matches!(cut, Cut::After(_)) { 2 } else { 0 })
            }
        }
    }

    pub fn span(&self, span: &Span) -> Result<(), Invalid> {
        self.span_keys(span).map(drop)
    }

    pub(super) fn span_keys(&self, span: &Span) -> Result<(Vec<u8>, Vec<u8>), Invalid> {
        let lo = self.cut_key(&span.prefix, &span.lo)?;
        let hi = self.cut_key(&span.prefix, &span.hi)?;
        require(lo < hi, Invalid::Span)?;
        Ok((lo, hi))
    }

    fn components(
        &self,
        values: &[Value],
        fields: impl ExactSizeIterator<Item = (u32, bool)>,
    ) -> Result<Vec<u8>, Invalid> {
        require(values.len() == fields.len(), Invalid::Projection)?;
        let mut bytes = Vec::new();
        for (value, (number, descending)) in values.iter().zip(fields) {
            let field = &self.fields[self.slot(number)?];
            require(!field.nullable, Invalid::Projection)?;
            field.check(value)?;
            let encoded = order_component(value)?;
            bytes.extend(
                encoded
                    .into_iter()
                    .map(|byte| if descending { !byte } else { byte }),
            );
        }
        Ok(bytes)
    }
}

fn order(fields: &[Projection]) -> impl ExactSizeIterator<Item = (u32, bool)> + '_ {
    fields.iter().map(|p| (p.field, p.descending))
}

impl Field {
    fn check(&self, value: &Value) -> Result<(), Invalid> {
        let scalar = match value {
            Value::Null => return Err(Invalid::Projection),
            Value::Unsigned(_) => Scalar::Unsigned,
            Value::Signed(_) => Scalar::Signed,
            Value::Number(n) => {
                canonical(*n)?;
                Scalar::Number
            }
            Value::Boolean(_) => Scalar::Boolean,
            Value::Text(_) => Scalar::Text,
            Value::Bytes(_) => Scalar::Bytes,
        };
        require(scalar == self.scalar, Invalid::Projection)
    }
}

pub fn order_component(value: &Value) -> Result<Vec<u8>, Invalid> {
    const SIGN: u64 = 1 << 63;
    Ok(match value {
        Value::Null => return Err(Invalid::Projection),
        Value::Unsigned(n) => n.to_be_bytes().into(),
        Value::Signed(n) => ((*n as u64) ^ SIGN).to_be_bytes().into(),
        Value::Number(n) => {
            let bits = canonical(*n)?.to_bits();
            (if bits & SIGN == 0 { bits ^ SIGN } else { !bits })
                .to_be_bytes()
                .into()
        }
        Value::Boolean(bit) => vec![u8::from(*bit)],
        Value::Text(text) => escaped(text.as_bytes()),
        Value::Bytes(bytes) => escaped(bytes),
    })
}

fn escaped(bytes: &[u8]) -> Vec<u8> {
    let mut key = Vec::new();
    for &byte in bytes {
        key.push(byte);
        if byte == 0 {
            key.push(255);
        }
    }
    key.extend([0, 0]);
    key
}

fn component_room(remaining: usize, value: &Value) -> Option<usize> {
    let bytes = match value {
        Value::Text(text) => text.as_bytes(),
        Value::Bytes(bytes) => bytes,
        Value::Boolean(_) => return remaining.checked_sub(1),
        Value::Unsigned(_) | Value::Signed(_) | Value::Number(_) => {
            return remaining.checked_sub(8)
        }
        Value::Null => return None,
    };
    let remaining = remaining.checked_sub(bytes.len())?.checked_sub(2)?;
    remaining.checked_sub(bytes.iter().filter(|&&byte| byte == 0).count())
}
