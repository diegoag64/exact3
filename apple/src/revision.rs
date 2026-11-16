use super::*;
/// # Safety
/// Revision must be live. The returned header is borrowed until release.
#[no_mangle]
pub unsafe extern "C" fn exact_revision_header(revision: *const c_void) -> *const Header {
    &(*revision.cast::<Revision>()).header
}

/// # Safety
/// Revision must be live and count writable. Read only `*count` elements of the array's
/// generated type, until release; an unknown array has none.
#[no_mangle]
pub unsafe extern "C" fn exact_revision_rows(
    revision: *const c_void,
    array: u32,
    count: *mut usize,
) -> *const c_void {
    let revision = &*revision.cast::<Revision>();
    let (rows, n) = Array::of(array).map_or((ptr::null(), 0), |a| revision.array(a));
    *count = n;
    rows.cast()
}

/// # Safety
/// Revision must be null or an unreleased pointer returned by take.
#[no_mangle]
pub unsafe extern "C" fn exact_revision_release(revision: *mut c_void) {
    if !revision.is_null() {
        drop(Box::from_raw(revision.cast::<Revision>()));
    }
}
