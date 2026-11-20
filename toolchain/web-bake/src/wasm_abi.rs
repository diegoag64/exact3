fn give(bytes: Vec<u8>) -> u64 {
    let bytes = bytes.into_boxed_slice();
    let len = bytes.len() as u64;
    let ptr = Box::into_raw(bytes) as *mut u8;
    (len << 32) | ptr as u64
}

#[unsafe(no_mangle)]
pub extern "C" fn open() -> u32 {
    Box::into_raw(Box::new(source_data())) as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: u32) -> u32 {
    give(vec![0; len as usize]) as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn free(ptr: u32, len: u32) {
    let slice = std::ptr::slice_from_raw_parts_mut(ptr as *mut u8, len as usize);
    unsafe { drop(Box::from_raw(slice)) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn answer(data: u32, ptr: u32, len: u32) -> u64 {
    let data = unsafe { &mut *(data as *mut SourceData) };
    let input = unsafe { std::slice::from_raw_parts(ptr as *const u8, len as usize) };
    let exact_plan::Value::Record(request) = exact_plan::Value::from_bytes(input).unwrap() else {
        panic!("expected a call record");
    };
    let [source, exact_plan::Value::List(args)] = &*request else {
        panic!("expected a source and argument list");
    };
    give(
        data.query(source.as_str().unwrap(), args)
            .unwrap()
            .to_bytes(),
    )
}
