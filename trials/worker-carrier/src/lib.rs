#![cfg(target_arch = "wasm32")]

use exact_plan::Value;

#[derive(Debug)]
enum DataError {
    BadArguments(String),
    Unavailable(String),
    UnknownSource(String),
}

impl DataError {
    fn detail(self) -> String {
        match self {
            Self::BadArguments(detail) => format!("bad arguments: {detail}"),
            Self::Unavailable(detail) => format!("unavailable: {detail}"),
            Self::UnknownSource(detail) => format!("unknown source: {detail}"),
        }
    }
}

include!(concat!(env!("OUT_DIR"), "/home.rs"));

fn give(bytes: Vec<u8>) -> u64 {
    let bytes = bytes.into_boxed_slice();
    let len = bytes.len() as u64;
    let ptr = Box::into_raw(bytes) as *mut u8;
    (len << 32) | ptr as u64
}

#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: u32) -> u32 {
    give(vec![0; len as usize]) as u32
}

/// The caller supplies the pointer and exact length from this instance.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn free(ptr: u32, len: u32) {
    let slice = std::ptr::slice_from_raw_parts_mut(ptr as *mut u8, len as usize);
    unsafe { drop(Box::from_raw(slice)) };
}

/// The caller owns input for the duration of the call and frees the returned span.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn answer(ptr: u32, len: u32) -> u64 {
    let input = unsafe { std::slice::from_raw_parts(ptr as *const u8, len as usize) };
    let result = (|| {
        let Value::Record(call) = Value::from_bytes(input).map_err(|err| format!("{err:?}"))?
        else {
            return Err("call must be a record".into());
        };
        let [source, Value::List(args)] = &*call else {
            return Err("call must carry a source and argument list".into());
        };
        let source = source.as_str().ok_or("source must be a string")?;
        Caltrain.query(source, args).map_err(DataError::detail)
    })();
    let value = match result {
        Ok(value) => Value::record(vec![Value::Bool(true), value]),
        Err(detail) => Value::record(vec![Value::Bool(false), Value::str(&detail)]),
    };
    give(value.to_bytes())
}

#[cfg(feature = "probes")]
#[unsafe(no_mangle)]
pub extern "C" fn spin() -> ! {
    loop {
        std::hint::spin_loop();
    }
}

#[cfg(feature = "probes")]
#[unsafe(no_mangle)]
pub extern "C" fn burn(iterations: u32) -> u32 {
    let mut value: u32 = 0;
    for i in 0..iterations {
        value = std::hint::black_box(value.wrapping_mul(31).wrapping_add(i));
    }
    value
}

#[cfg(feature = "probes")]
#[unsafe(no_mangle)]
pub extern "C" fn beyond_max(pages: usize) -> usize {
    std::arch::wasm32::memory_grow(0, pages)
}

#[cfg(feature = "probes")]
#[unsafe(no_mangle)]
pub extern "C" fn trap() {
    std::arch::wasm32::unreachable();
}
