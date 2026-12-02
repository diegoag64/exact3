//! Device product limits are rounded from the release link's byte attribution.

use super::*;
use std::fmt::Write;
use std::fs;

pub(crate) fn record_device_product(after: &str, app: &str, product: &Product) -> Result<()> {
    let directory = product
        .bundle
        .parent()
        .ok_or("product has no build directory")?;
    let live = ledger::of_bundle(
        &directory.join("link.map"),
        &product.bundle,
        &product.executable,
    )?;
    let mut row = format!(
        "[{app}]\nexecutable_bytes = {}\nbundle_bytes = {}",
        round(product.executable_bytes, EXECUTABLE_PAGE),
        round(product.bundle_bytes, BUNDLE_PAGE),
    );
    for (group, bytes) in ledger::components(&live) {
        let key = toml::Value::String(group);
        write!(row, "\n{key} = {}", round(bytes, component_step(bytes))).unwrap();
    }
    let file = root().join("apple/ledger.toml");
    let recorded = fs::read_to_string(&file).map_err(|error| error.to_string())?;
    let revised = add_row(&recorded, after, app, &row)?;
    let limits = parse_device_limits(&revised)?;
    let sizes = Sizes {
        executable_bytes: product.executable_bytes,
        bundle_bytes: product.bundle_bytes,
    };
    let checked = check_size(app, &live, &sizes, product_limit(&limits, app)?);
    finish(checked.failures)?;
    if revised != recorded {
        fs::write(file, revised).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn round(bytes: u64, step: u64) -> u64 {
    bytes.div_ceil(step) * step
}

/// Preserve the surrounding ledger and keep an equal row byte for byte.
fn add_row(recorded: &str, after: &str, app: &str, row: &str) -> Result<String> {
    let rows: BTreeMap<String, toml::Spanned<toml::Table>> =
        toml::from_str(recorded).map_err(|error| error.to_string())?;
    if let Some(current) = rows.get(app) {
        let proposed: BTreeMap<String, toml::Table> =
            toml::from_str(row).map_err(|error| error.to_string())?;
        if proposed.get(app) == Some(current.get_ref()) {
            return Ok(recorded.to_owned());
        }
        let span = current.span();
        eprintln!(
            "Device ledger [{app}] ceilings changed.\nOld:\n{}\nNew:\n{row}",
            &recorded[span.clone()]
        );
        return Ok(format!(
            "{}{row}{}",
            &recorded[..span.start],
            &recorded[span.end..]
        ));
    }
    let at = rows
        .get(after)
        .ok_or_else(|| format!("the ledger has no {after} row"))?
        .span()
        .end;
    Ok(format!("{}\n\n{row}{}", &recorded[..at], &recorded[at..]))
}

#[test]
fn recording_a_product_preserves_the_existing_rows() -> Result<()> {
    let recorded =
        "# Device rows\n\n[hello]\nbytes = 1\n\n[notes]\nbytes = 2\n\n[list]\nbytes = 3\n";
    let row = "[notebook]\nbytes = 4";
    let revised = add_row(recorded, "notes", "notebook", row)?;
    assert_eq!(
        revised,
        "# Device rows\n\n[hello]\nbytes = 1\n\n[notes]\nbytes = 2\n\n[notebook]\nbytes = 4\n\n[list]\nbytes = 3\n"
    );
    assert!(add_row(recorded, "missing", "notebook", row).is_err());
    assert_eq!(add_row(&revised, "notes", "notebook", row)?, revised);
    assert_eq!(
        add_row(&revised, "notes", "notebook", "[notebook]\nbytes = 5")?,
        revised.replace("[notebook]\nbytes = 4", "[notebook]\nbytes = 5")
    );
    Ok(())
}
