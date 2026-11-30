//! Portable custom `JSMallocFunctions` with exact live-byte accounting and an
//! unforgeable atomic OOM flag covering both JS heap objects and `ArrayBuffer` backing
//! stores (LLP 1198 D3, D5).

use rquickjs_sys::{c_void, size_t, JSMallocFunctions};
use std::alloc::{alloc, alloc_zeroed, dealloc, realloc, Layout};
use std::sync::atomic::{AtomicBool, Ordering};

/// 16-byte aligned header stored immediately before every QuickJS allocation.
#[repr(C, align(16))]
struct AllocHeader {
    size: usize,
    _pad: usize,
}

const HEADER_SIZE: usize = std::mem::size_of::<AllocHeader>();
const HEADER_ALIGN: usize = std::mem::align_of::<AllocHeader>();

pub(crate) struct ExactAlloc {
    pub(crate) limit: usize,
    pub(crate) used: usize,
    pub(crate) oom_tripped: AtomicBool,
}

impl ExactAlloc {
    pub(crate) fn new(limit: usize) -> Box<Self> {
        Box::new(Self {
            limit,
            used: 0,
            oom_tripped: AtomicBool::new(false),
        })
    }

    pub(crate) fn was_oom(&self) -> bool {
        self.oom_tripped.load(Ordering::Acquire)
    }

    fn layout_for(size: usize) -> Option<Layout> {
        let total = HEADER_SIZE.checked_add(size)?;
        Layout::from_size_align(total, HEADER_ALIGN).ok()
    }
}

unsafe extern "C" fn exact_malloc(opaque: *mut c_void, size: size_t) -> *mut c_void {
    let size = size as usize;
    let a = &mut *(opaque as *mut ExactAlloc);
    let alloc_size = size.max(1);
    let Some(layout) = ExactAlloc::layout_for(alloc_size) else {
        a.oom_tripped.store(true, Ordering::Release);
        return std::ptr::null_mut();
    };
    if a.limit > 0 && (alloc_size > a.limit || a.used > a.limit - alloc_size) {
        a.oom_tripped.store(true, Ordering::Release);
        return std::ptr::null_mut();
    }
    let raw = alloc(layout);
    if raw.is_null() {
        a.oom_tripped.store(true, Ordering::Release);
        return std::ptr::null_mut();
    }
    let hdr = raw as *mut AllocHeader;
    hdr.write(AllocHeader {
        size: alloc_size,
        _pad: 0,
    });
    a.used += alloc_size;
    hdr.add(1) as *mut c_void
}

unsafe extern "C" fn exact_calloc(opaque: *mut c_void, count: size_t, size: size_t) -> *mut c_void {
    let (count, size) = (count as usize, size as usize);
    let a = &mut *(opaque as *mut ExactAlloc);
    let Some(total) = count.checked_mul(size) else {
        a.oom_tripped.store(true, Ordering::Release);
        return std::ptr::null_mut();
    };
    let alloc_size = total.max(1);
    let Some(layout) = ExactAlloc::layout_for(alloc_size) else {
        a.oom_tripped.store(true, Ordering::Release);
        return std::ptr::null_mut();
    };
    if a.limit > 0 && (alloc_size > a.limit || a.used > a.limit - alloc_size) {
        a.oom_tripped.store(true, Ordering::Release);
        return std::ptr::null_mut();
    }
    let raw = alloc_zeroed(layout);
    if raw.is_null() {
        a.oom_tripped.store(true, Ordering::Release);
        return std::ptr::null_mut();
    }
    let hdr = raw as *mut AllocHeader;
    hdr.write(AllocHeader {
        size: alloc_size,
        _pad: 0,
    });
    a.used += alloc_size;
    hdr.add(1) as *mut c_void
}

unsafe extern "C" fn exact_free(opaque: *mut c_void, ptr: *mut c_void) {
    if ptr.is_null() {
        return;
    }
    let a = &mut *(opaque as *mut ExactAlloc);
    let hdr = (ptr as *mut AllocHeader).sub(1);
    let old_size = (*hdr).size;
    a.used = a.used.saturating_sub(old_size);
    if let Some(layout) = ExactAlloc::layout_for(old_size) {
        dealloc(hdr as *mut u8, layout);
    }
}

unsafe extern "C" fn exact_realloc(
    opaque: *mut c_void,
    ptr: *mut c_void,
    new_size: size_t,
) -> *mut c_void {
    if ptr.is_null() {
        return exact_malloc(opaque, new_size);
    }
    if new_size == 0 {
        exact_free(opaque, ptr);
        return std::ptr::null_mut();
    }
    let new_size = new_size as usize;
    let a = &mut *(opaque as *mut ExactAlloc);
    let old_hdr = (ptr as *mut AllocHeader).sub(1);
    let old_size = (*old_hdr).size;
    let Some(old_layout) = ExactAlloc::layout_for(old_size) else {
        a.oom_tripped.store(true, Ordering::Release);
        return std::ptr::null_mut();
    };
    let Some(new_total) = HEADER_SIZE.checked_add(new_size) else {
        a.oom_tripped.store(true, Ordering::Release);
        return std::ptr::null_mut();
    };
    if new_size > old_size {
        let grow = new_size - old_size;
        if a.limit > 0 && (grow > a.limit || a.used > a.limit - grow) {
            a.oom_tripped.store(true, Ordering::Release);
            return std::ptr::null_mut();
        }
    }
    let raw = realloc(old_hdr as *mut u8, old_layout, new_total);
    if raw.is_null() {
        a.oom_tripped.store(true, Ordering::Release);
        return std::ptr::null_mut();
    }
    let hdr = raw as *mut AllocHeader;
    hdr.write(AllocHeader {
        size: new_size,
        _pad: 0,
    });
    if new_size >= old_size {
        a.used += new_size - old_size;
    } else {
        a.used = a.used.saturating_sub(old_size - new_size);
    }
    hdr.add(1) as *mut c_void
}

unsafe extern "C" fn exact_malloc_usable_size(ptr: *const c_void) -> size_t {
    if ptr.is_null() {
        return 0;
    }
    let hdr = (ptr as *const AllocHeader).sub(1);
    (*hdr).size as size_t
}

pub(crate) static EXACT_MALLOC_FUNCS: JSMallocFunctions = JSMallocFunctions {
    js_calloc: Some(exact_calloc),
    js_malloc: Some(exact_malloc),
    js_free: Some(exact_free),
    js_realloc: Some(exact_realloc),
    js_malloc_usable_size: Some(exact_malloc_usable_size),
};
