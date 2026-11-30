//! Explicit decoding budget shared across wire v2, passthrough frames, and
//! untrusted external decoders (LLP 1192 S1, LLP 1193 D3.3).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeBudget {
    pub max_bytes: usize,
    pub max_text: usize,
    pub max_alloc_bytes: usize,
    pub max_items: usize,
    pub max_depth: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BudgetError {
    pub field: &'static str,
    pub value: usize,
    pub limit: usize,
}

impl Default for DecodeBudget {
    fn default() -> Self {
        Self {
            max_bytes: 16_777_216,
            max_text: 4_096,
            max_alloc_bytes: 16_777_216,
            max_items: 67_108_864,
            max_depth: 64,
        }
    }
}

impl DecodeBudget {
    pub fn check_bytes(&self, len: usize) -> Result<(), BudgetError> {
        if len > self.max_bytes {
            return Err(BudgetError {
                field: "max_bytes",
                value: len,
                limit: self.max_bytes,
            });
        }
        Ok(())
    }

    pub fn check_text(&self, len: usize) -> Result<(), BudgetError> {
        if len > self.max_text {
            return Err(BudgetError {
                field: "max_text",
                value: len,
                limit: self.max_text,
            });
        }
        Ok(())
    }

    /// Bounds an allocation against both `max_alloc_bytes` and `remaining_input * 64`
    /// with zero floor so tiny remainders cannot authorize oversized allocations.
    pub fn check_alloc(&self, bytes: usize, remaining_input: usize) -> Result<(), BudgetError> {
        let cap = self.max_alloc_bytes.min(remaining_input.saturating_mul(64));
        if bytes > cap {
            return Err(BudgetError {
                field: "max_alloc_bytes",
                value: bytes,
                limit: cap,
            });
        }
        Ok(())
    }

    pub fn check_items(&self, count: usize, remaining_input: usize) -> Result<(), BudgetError> {
        let cap = self.max_items.min(remaining_input);
        if count > cap {
            return Err(BudgetError {
                field: "max_items",
                value: count,
                limit: cap,
            });
        }
        Ok(())
    }

    pub fn check_depth(&self, depth: usize) -> Result<(), BudgetError> {
        if depth > self.max_depth {
            return Err(BudgetError {
                field: "max_depth",
                value: depth,
                limit: self.max_depth,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_one_gib_prefix_refused_before_allocation() {
        let budget = DecodeBudget::default();
        assert!(budget.check_items(1 << 30, 64).is_err());
        assert!(budget.check_alloc(1 << 30, 64).is_err());
        // 1 remaining byte cannot authorize 4096 bytes.
        assert!(budget.check_alloc(4096, 1).is_err());
        assert!(budget.check_alloc(64, 1).is_ok());
        assert!(budget.check_depth(65).is_err());
        assert!(budget.check_text(4097).is_err());
        assert!(budget.check_bytes(16_777_217).is_err());
    }
}
