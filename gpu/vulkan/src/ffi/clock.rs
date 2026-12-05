#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetTickCount64() -> u64;
}

/// The nanosecond clock shared by the Vulkan frame executor and its host.
#[cfg(target_os = "windows")]
pub fn monotonic_ns() -> u64 {
    // SAFETY: This clock has no arguments or caller-owned state.
    unsafe { GetTickCount64() * 1_000_000 }
}

#[cfg(not(target_os = "windows"))]
mod unix {
    use std::ffi::c_int;

    // The exported clock_gettime uses the legacy layout on 32-bit Linux and Android.
    // Linux x32 and RISC-V start with a 64-bit time ABI.
    #[cfg(any(target_arch = "x86_64", target_arch = "riscv32"))]
    type Seconds = i64;
    #[cfg(not(any(target_arch = "x86_64", target_arch = "riscv32")))]
    type Seconds = std::ffi::c_long;
    #[cfg(target_arch = "x86_64")]
    type Nanoseconds = i64;
    #[cfg(not(target_arch = "x86_64"))]
    type Nanoseconds = std::ffi::c_long;

    #[repr(C)]
    #[derive(Default)]
    struct Timespec {
        seconds: Seconds,
        nanoseconds: Nanoseconds,
        #[cfg(target_arch = "riscv32")]
        padding: i32,
    }

    unsafe extern "C" {
        fn clock_gettime(clock: c_int, out: *mut Timespec) -> c_int;
    }

    /// The nanosecond clock shared by the Vulkan frame executor and its host.
    pub fn monotonic_ns() -> u64 {
        const CLOCK_MONOTONIC: c_int = 1;
        let mut now = Timespec::default();
        // SAFETY: CLOCK_MONOTONIC is a valid clock and now is writable storage for its C ABI.
        let status = unsafe { clock_gettime(CLOCK_MONOTONIC, &mut now) };
        assert_eq!(status, 0, "could not read CLOCK_MONOTONIC");
        now.seconds as u64 * 1_000_000_000 + now.nanoseconds as u64
    }
}

#[cfg(not(target_os = "windows"))]
pub use unix::monotonic_ns;
