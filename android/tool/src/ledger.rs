use crate::{Product, Result, Sizes};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Ledger {
    hello: LedgerRow,
    reference: LedgerRow,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LedgerRow {
    measured: Sizes,
    ceiling: Sizes,
}

impl Ledger {
    pub fn read(input: &str) -> Result<Self> {
        let ledger: Self =
            toml::from_str(input).map_err(|error| format!("read android/ledger.toml: {error}"))?;
        for (name, row) in [("hello", &ledger.hello), ("reference", &ledger.reference)] {
            for (part, limit) in row.ceiling.parts() {
                if limit % 4096 != 0 {
                    return Err(format!(
                        "android/ledger.toml {name}.{part} ceiling {limit} B must be a multiple of 4096 B"
                    ));
                }
            }
            row.measured.check(row.ceiling)?;
        }
        Ok(ledger)
    }

    pub fn ceiling(&self, product: Product) -> Sizes {
        match product {
            Product::Hello => self.hello.ceiling,
            Product::Reference => self.reference.ceiling,
        }
    }
}
