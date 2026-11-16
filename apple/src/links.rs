use exact_engine_interim::Links;
use std::ffi::c_void;
include!("../link_table.rs");
/// # Safety
/// Transfer the returned link selection once to exact_session_create.
#[no_mangle]
pub unsafe extern "C" fn exact_links_create() -> *mut c_void {
    Box::into_raw(Box::new(Links::CORE)).cast()
}
macro_rules! exports {
    ($($name:ident => $field:ident),*) => { $(
        pub mod $name {
            use super::*;
            /// # Safety
            /// Selection is live and exclusive, before transfer to create.
            #[export_name = concat!("exact_links_", stringify!($name))]
            pub unsafe extern "C" fn select(raw: *mut c_void) {
                (*raw.cast::<Links>()).$field = Links::ALL.$field;
            }
        }
    )* };
}
apple_links!(exports);
