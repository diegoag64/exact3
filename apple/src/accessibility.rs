//! The accessibility publisher. An app whose plan uses an accessibility role or state selects
//! it through its generated registry, after the links that choose walk or receipts; only that
//! app links the reader of state (LLP 1172.023.000 R11).
use exact_engine_interim::{Linked, Publish, RECEIPTS, ROW_PAIRS, WALK};
use exact_scene::Facts;
use std::ffi::c_void;
const ACCESS: Option<exact_scene::Access> = Some(exact_scene::access::read);
/// The walk publisher, reading each node's accessibility state.
pub const ACCESSIBLE_WALK: Publish = |h, k, f| {
    WALK(
        h,
        k,
        &Facts {
            access: ACCESS,
            ..*f
        },
    )
};
/// The receipt publisher, reading each node's accessibility state.
pub const ACCESSIBLE_RECEIPTS: Publish = |h, k, f| {
    RECEIPTS(
        h,
        k,
        &Facts {
            access: ACCESS,
            ..*f
        },
    )
};
/// # Safety
/// Selection is live and exclusive, before transfer to create, and selects no optional link.
#[no_mangle]
pub unsafe extern "C" fn exact_links_accessibility_walk(raw: *mut c_void) {
    (*raw.cast::<Linked>()).1 = ACCESSIBLE_WALK;
}
/// # Safety
/// Selection is live and exclusive, before transfer to create, after its optional links.
#[no_mangle]
pub unsafe extern "C" fn exact_links_accessibility_receipts(raw: *mut c_void) {
    (*raw.cast::<Linked>()).1 = ACCESSIBLE_RECEIPTS;
}
/// The paired receipt publisher, reading each node's accessibility state.
pub const ACCESSIBLE_ROW_PAIRS: Publish = |h, k, f| {
    ROW_PAIRS(
        h,
        k,
        &Facts {
            access: ACCESS,
            ..*f
        },
    )
};
/// # Safety
/// Selection is live and exclusive, before transfer to create, after its list links.
#[no_mangle]
pub unsafe extern "C" fn exact_links_accessibility_row_pairs(raw: *mut c_void) {
    (*raw.cast::<Linked>()).1 = ACCESSIBLE_ROW_PAIRS;
}
