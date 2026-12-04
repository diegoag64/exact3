/// Export the identity of the scene catalogue linked into this library.
#[doc(hidden)]
#[macro_export]
macro_rules! android_catalogue_jni {
    ($fingerprint:expr) => {
        #[unsafe(no_mangle)]
        pub extern "system" fn Java_dev_exact_core_SceneCatalogueJni_fingerprint(
            _env: *mut core::ffi::c_void,
            _receiver: *mut core::ffi::c_void,
        ) -> i64 {
            $fingerprint as i64
        }
    };
}
