use std::path::Path;

#[cfg(target_os = "android")]
pub(super) fn evict(path: &Path) -> bool {
    use rustix::{
        fs::{fadvise, Advice},
        mm::{mmap, munmap, MapFlags, ProtFlags},
    };
    use std::{ffi::c_void, fs, ptr::null_mut};

    unsafe extern "C" {
        fn mincore(addr: *mut c_void, length: usize, vec: *mut u8) -> std::ffi::c_int;
    }

    for entry in fs::read_dir(path).unwrap() {
        let path = entry.unwrap().path();
        let file = fs::File::open(path).unwrap();
        let len: usize = file.metadata().unwrap().len().try_into().unwrap();
        if len == 0 {
            continue;
        }
        file.sync_all().unwrap();
        if let Err(error) = fadvise(&file, 0, None, Advice::DontNeed) {
            eprintln!("page cache advice failed: {error}");
            return false;
        }
        let mut pages = vec![0; len.div_ceil(rustix::param::page_size())];
        // The mapping is never read. Only mincore writes to the allocated residency vector.
        unsafe {
            let (prot, flags) = (ProtFlags::READ, MapFlags::SHARED);
            let addr = mmap(null_mut(), len, prot, flags, &file, 0).unwrap();
            let checked = mincore(addr, len, pages.as_mut_ptr());
            munmap(addr, len).unwrap();
            let resident = pages.iter().filter(|page| *page & 1 != 0).count();
            if checked != 0 || resident != 0 {
                eprintln!(
                    "mincore result {checked}, {resident}/{} pages resident",
                    pages.len()
                );
                return false;
            }
        }
    }
    true
}

#[cfg(not(target_os = "android"))]
pub(super) fn evict(_: &Path) -> bool {
    false
}
