use super::{Refusal, MAX_RECORD_BYTES};

/// UTF-8 staging for a whole record. A write past the bound latches a refusal.
#[derive(Default)]
pub struct BoundedText {
    text: String,
    full: bool,
}
impl std::fmt::Write for BoundedText {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        if s.len() > MAX_RECORD_BYTES - self.text.len() {
            self.full = true;
            return Err(std::fmt::Error);
        }
        let needed = self.text.len() + s.len();
        let current = self.text.capacity();
        if needed > current {
            let capacity = current.saturating_mul(2).clamp(needed, MAX_RECORD_BYTES);
            self.text.reserve_exact(capacity - self.text.len());
        }
        self.text.push_str(s);
        Ok(())
    }
}

/// Last delivered sequence and fields. Compare plain publication bytes to skip unchanged writes.
pub struct Record<S> {
    fields: Option<S>,
    sequence: u64,
}
impl<S> Default for Record<S> {
    fn default() -> Self {
        Self {
            fields: None,
            sequence: 0,
        }
    }
}
impl<S: PartialEq> Record<S> {
    /// Require the next whole snapshot, even when its fields are empty.
    pub fn whole(&mut self) {
        self.fields = None;
    }

    /// Replace out only after the writer and the size and sequence checks pass.
    /// Name the publication responsible for growth so the host can report it.
    pub fn write(
        &mut self,
        fields: S,
        publication: &str,
        out: &mut String,
        json: impl FnOnce(&mut BoundedText) -> std::fmt::Result,
    ) -> Result<Option<u64>, Refusal> {
        if self.fields.as_ref() == Some(&fields) {
            return Ok(None);
        }
        let mut stage = BoundedText::default();
        if json(&mut stage).is_err() || stage.full {
            return Err(Refusal(format!(
                "{publication} exceeds the record bound; shorten its value"
            )));
        }
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or_else(|| Refusal("record sequence exhausted; remount".into()))?;
        self.fields = Some(fields);
        *out = stage.text;
        Ok(Some(self.sequence))
    }
}
