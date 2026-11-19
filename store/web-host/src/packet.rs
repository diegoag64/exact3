use exact_store_api::{Batch, Bound, Operation, Range, Refusal};

pub(crate) fn invalid() -> Refusal {
    Refusal::HostFailure("invalid byte store request".into())
}

pub(crate) struct Packet<'a>(&'a [u8]);

impl<'a> Packet<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], Refusal> {
        let (head, rest) = self.0.split_at_checked(count).ok_or_else(invalid)?;
        self.0 = rest;
        Ok(head)
    }

    fn number(&mut self) -> Result<u32, Refusal> {
        let bytes = self.take(4)?.try_into().map_err(|_| invalid())?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn end(&self) -> Result<(), Refusal> {
        self.0.is_empty().then_some(()).ok_or_else(invalid)
    }

    pub(crate) fn keys(mut self) -> Result<Vec<&'a [u8]>, Refusal> {
        let count = self.number()? as usize;
        if count > self.0.len() / 4 {
            return Err(invalid());
        }
        let mut keys = Vec::new();
        keys.try_reserve_exact(count).map_err(|_| Refusal::Full)?;
        for _ in 0..count {
            let len = self.number()? as usize;
            keys.push(self.take(len)?);
        }
        self.end()?;
        Ok(keys)
    }

    fn bound(&mut self) -> Result<Bound<&'a [u8]>, Refusal> {
        let tag = self.take(1)?[0];
        if tag == 0 {
            return Ok(Bound::Unbounded);
        }
        let len = self.number()? as usize;
        let key = self.take(len)?;
        match tag {
            1 => Ok(Bound::Included(key)),
            2 => Ok(Bound::Excluded(key)),
            _ => Err(invalid()),
        }
    }

    pub(crate) fn range(mut self, reverse: bool) -> Result<Range<'a>, Refusal> {
        let lo = self.bound()?;
        let hi = self.bound()?;
        let limit = self.number()? as usize;
        self.end()?;
        Ok(Range {
            lo,
            hi,
            limit,
            reverse,
        })
    }

    fn edit(&mut self, remaining: &mut usize) -> Result<Operation, Refusal> {
        let key_len = self.number()? as usize;
        let value_len = self.number()?;
        let key = self.take(key_len)?;
        exact_store_api::validate_key(key)?;
        let value = if value_len == u32::MAX {
            None
        } else {
            Some(self.take(value_len as usize)?)
        };
        *remaining = remaining
            .checked_sub(key.len() + value.map_or(0, <[u8]>::len))
            .ok_or(Refusal::BatchOutOfBounds)?;
        Ok(match value {
            Some(value) => Operation::Put(key.to_vec(), value.to_vec()),
            None => Operation::Delete(key.to_vec()),
        })
    }

    pub(crate) fn batch(mut self) -> Result<Batch, Refusal> {
        let count = self.number()? as usize;
        if count > self.0.len() / 8 {
            return Err(invalid());
        }
        let mut remaining = exact_store_api::MAX_BATCH_BYTES;
        let mut failure = Ok(());
        let edits = (0..count).map_while(|_| match self.edit(&mut remaining) {
            Ok(edit) => Some(edit),
            Err(error) => {
                failure = Err(error);
                None
            }
        });
        let batch = Batch::new(edits)?;
        failure?;
        self.end()?;
        Ok(batch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_packets_borrow_keys_and_reject_trailing_bytes() {
        let keys = [2, 0, 0, 0, 1, 0, 0, 0, 7, 2, 0, 0, 0, 8, 9];
        assert_eq!(Packet::new(&keys).keys().unwrap(), [&[7][..], &[8, 9]]);
        let packet = [1, 1, 0, 0, 0, 7, 0, 3, 0, 0, 0, 9];
        let range = Packet::new(&packet[..11]).range(true).unwrap();
        assert!(range.reverse);
        assert_eq!(range.lo, Bound::Included(&[7][..]));
        assert_eq!(range.hi, Bound::Unbounded);
        assert_eq!(range.limit, 3);
        assert!(Packet::new(&packet).range(false).is_err());
    }

    #[test]
    fn seeded_truncated_edit_cannot_commit_its_prefix() {
        let input = [
            2, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 42, 77, 1, 0, 0, 0, 1, 0, 0, 0, 5,
        ];
        assert_eq!(Packet::new(&input).batch(), Err(invalid()));
    }
}
