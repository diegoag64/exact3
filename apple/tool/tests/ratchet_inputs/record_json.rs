use super::record::{Batch, Change, Edit};
use exact_apple_tool::{build::Product, ledger::Ledger, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) struct Measured {
    pub(super) bytes: u64,
    pub(super) digest: String,
    pub(super) raw_digest: String,
    pub(super) sections: Ledger,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ProductRow {
    executable_bytes: u64,
    sha256: String,
    content_sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    control_content_sha256: Option<String>,
    why: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    sections: Option<Ledger>,
    #[serde(skip_serializing_if = "Option::is_none")]
    control_linked_text_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    linked_text_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    current_main_unwind_info_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unwind_why: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    control_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unwind_info_bytes: Option<u64>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Products {
    recorded: String,
    hello: ProductRow,
    notes: ProductRow,
    images: ProductRow,
    list: ProductRow,
    navigation: ProductRow,
    #[serde(rename = "text-line-height")]
    text_line_height: ProductRow,
}

pub(super) struct Records {
    path: PathBuf,
    original: String,
    products: Products,
    changed: bool,
}

impl Records {
    pub(super) fn open(root: &Path) -> Result<Self> {
        let path = root.join("apple/tool/tests/images/main-products.json");
        let original =
            fs::read_to_string(&path).map_err(|e| format!("read device product rows: {e}"))?;
        let products = serde_json::from_str(&original)
            .map_err(|e| format!("parse device product rows: {e}"))?;
        Ok(Self {
            path,
            original,
            products,
            changed: false,
        })
    }

    pub(super) fn original(&self) -> &str {
        &self.original
    }

    fn row(&mut self, product: &str) -> Result<&mut ProductRow> {
        match product {
            "hello" => Ok(&mut self.products.hello),
            "notes" => Ok(&mut self.products.notes),
            "images" => Ok(&mut self.products.images),
            "list" => Ok(&mut self.products.list),
            "navigation" => Ok(&mut self.products.navigation),
            "text-line-height" => Ok(&mut self.products.text_line_height),
            _ => Err(format!("no stored device identity for {product}").into()),
        }
    }

    pub(super) fn changes(&mut self, name: &str, now: &Measured) -> Result<Vec<Change>> {
        let row = self.row(name)?;
        let mut changes = vec![
            Change::bytes(
                "identity.executable_bytes",
                Some(row.executable_bytes),
                Some(now.bytes),
            ),
            Change::text("content_sha256", &row.content_sha256, Some(&now.digest)),
        ];
        if row.content_sha256 != now.digest {
            changes.push(Change::text("sha256", &row.sha256, Some(&now.raw_digest)));
            if let Some(control) = &row.control_content_sha256 {
                changes.push(Change::text("control_content_sha256", control, None));
            }
        }
        if let Some(sections) = &row.sections {
            changes.extend(Change::bytes_in("section.", sections, &now.sections));
        }
        changes.retain(Change::differs);
        Ok(changes)
    }

    pub(super) fn stage(&mut self, name: &str, now: Measured, cause: &str) -> Result<()> {
        let row = self.row(name)?;
        row.executable_bytes = now.bytes;
        if row.content_sha256 != now.digest {
            row.content_sha256 = now.digest;
            row.sha256 = now.raw_digest;
            row.control_content_sha256 = None;
        }
        if row.sections.is_some() {
            row.sections = Some(now.sections);
        }
        row.why = cause.to_owned();
        self.changed = true;
        Ok(())
    }

    pub(super) fn product(
        &mut self,
        batch: &mut Batch,
        name: &str,
        product: &Product,
        now: Measured,
    ) -> Result<()> {
        let changes = self.changes(name, &now)?;
        let identity_changed = !changes.is_empty();
        if batch.product(name, product, changes)? && identity_changed {
            self.stage(name, now, batch.cause())?;
        }
        Ok(())
    }

    pub(super) fn finish(self) -> Result<Edit> {
        let after = if self.changed {
            serde_json::to_string_pretty(&self.products)
                .map_err(|e| format!("write device product rows: {e}"))?
                + "\n"
        } else {
            self.original.clone()
        };
        Ok(Edit {
            path: self.path,
            before: self.original,
            after,
        })
    }
}

#[cfg(test)]
#[test]
fn copying_device_rows_preserves_their_format() {
    let text = include_str!("../images/main-products.json");
    let rows: Products = serde_json::from_str(text).unwrap();
    assert_eq!(serde_json::to_string_pretty(&rows).unwrap() + "\n", text);
}
