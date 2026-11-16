use exact_engine_interim::{Linked, Links, RECEIPTS, WALK};
use std::ffi::c_void;
include!("../link_table.rs");
/// The core links, publishing by walking.
///
/// # Safety
/// Transfer the returned link selection once to exact_session_create.
#[no_mangle]
pub unsafe extern "C" fn exact_links_create() -> *mut c_void {
    Box::into_raw(Box::new(Linked(Links::CORE, WALK))).cast()
}
// The registry has no row for the publisher yet, so each optional link selects receipts with
// it; a plan that changes its screen with the core alone publishes by walking until it does.
macro_rules! exports {
    ($($name:ident => $field:ident),*) => { $(
        pub mod $name {
            use super::*;
            /// # Safety
            /// Selection is live and exclusive, before transfer to create.
            #[export_name = concat!("exact_links_", stringify!($name))]
            pub unsafe extern "C" fn select(raw: *mut c_void) {
                let selection = &mut *raw.cast::<Linked>();
                (selection.0.$field, selection.1) = (Links::ALL.$field, RECEIPTS);
            }
        }
    )* };
}
apple_links!(exports);
