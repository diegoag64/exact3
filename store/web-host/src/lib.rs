//! The worker's wire interface to LLP 1172.026.004.

#[cfg(any(target_arch = "wasm32", test))]
mod debt;
#[cfg(any(target_arch = "wasm32", test))]
mod packet;
#[cfg(any(target_arch = "wasm32", test))]
mod pool;

#[cfg(target_arch = "wasm32")]
mod files;
#[cfg(target_arch = "wasm32")]
macro_rules! session_export {
    ($selection:ident $function:item) => {
        #[no_mangle]
        $function
    };
}

#[cfg(target_arch = "wasm32")]
mod session;

#[cfg(test)]
#[path = "../../web/tests/measure/mod.rs"]
mod measure;
#[cfg(test)]
#[path = "../tests/pool/mod.rs"]
mod pool_tests;
