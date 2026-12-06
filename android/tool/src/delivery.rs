//! What an app's `delivery.json` adds to its APK (LLP 1172.014; LLP 1193 D1; P9).
//!
//! Without the file the APK takes exactly the inputs it always took, under Hello's ledger row.
//! With it the build validates the bootstrap against the wall clock, compiles
//! `ExactDelivery.java` beside the Activity, links the native library with
//! `--features delivery`, stores the file, and measures the APK against the delivery row.

use crate::{Product, Result};
use std::path::{Path, PathBuf};

/// Where the validated bootstrap is stored in the APK.
pub(crate) const ASSET: &str = "assets/delivery.json";
pub(crate) const JAVA: &str = "android/session/java/dev/exact/core/ExactDelivery.java";
/// The Cargo feature of `exact-android-hello` that links the delivery entry points.
pub(crate) const FEATURE: &str = "delivery";

/// What an opted-in Hello adds to its APK.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Delivery {
    /// The Java source compiled with the Activity.
    pub java: PathBuf,
    /// The canonical validated `delivery.json`, stored at [`ASSET`].
    pub bootstrap: Vec<u8>,
}

/// Reads what `product` takes from `app_dir`'s `delivery.json`. Only Hello carries a native
/// library, so only Hello reads it; an unreadable, malformed, forged or expired file is
/// refused with its fix.
pub(crate) fn inputs(
    workspace: &Path,
    product: Product,
    app_dir: &Path,
) -> Result<Option<Delivery>> {
    let path = app_dir.join("delivery.json");
    if matches!(product, Product::Reference) || !path.is_file() {
        return Ok(None);
    }
    let raw = std::fs::read(&path).map_err(|error| {
        format!(
            "read {}: {error}; supply a readable delivery.json",
            path.display()
        )
    })?;
    let (bootstrap, _) =
        exact_delivery::DeliveryBootstrap::parse_and_validate(&raw).map_err(|error| {
            format!(
                "invalid {}: {error}; fix the signed root or delivery.json fields",
                path.display()
            )
        })?;
    let bootstrap = serde_json::to_vec(&bootstrap)
        .map_err(|error| format!("serialize {}: {error}", path.display()))?;
    Ok(Some(Delivery {
        java: workspace.join(JAVA),
        bootstrap,
    }))
}
