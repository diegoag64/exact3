#![no_std]

use core::{marker::PhantomData, mem, slice, str};

#[path = "map-body.rs"]
mod map_body;

include!("layout.rs");

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    trap()
}

fn trap() -> ! {
    core::arch::wasm32::unreachable()
}

#[repr(C)]
#[derive(Clone, Copy)]
struct List<T> {
    offset: u32,
    count: u32,
    item: PhantomData<T>,
}

impl<T> List<T> {
    fn get(self, input: &[u8]) -> &[T] {
        let offset = self.offset as usize;
        let count = self.count as usize;
        if offset > input.len()
            || count > (input.len() - offset) / mem::size_of::<T>()
            || offset % mem::align_of::<T>() != 0
        {
            trap();
        }
        // The generated types have no invalid bit patterns. The caller aligns
        // the input, and the bounds above cover the complete borrowed slice.
        unsafe { slice::from_raw_parts(input.as_ptr().add(offset).cast(), count) }
    }
}

#[repr(transparent)]
#[derive(Clone, Copy)]
struct Text(List<u8>);

impl Text {
    fn get(self, input: &[u8]) -> &str {
        str::from_utf8(self.0.get(input)).unwrap_or_else(|_| trap())
    }
}

#[repr(transparent)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct Boolean(u64);

#[repr(C)]
struct Rectangle {
    rect: [f64; 4],
    rgba: u32,
    fill: u32,
}

struct Rectangles {
    output: *mut Rectangle,
    count: u32,
}

impl Rectangles {
    fn push(&mut self, rect: [f64; 4], rgba: u32, fill: bool) {
        if self.count == 3 {
            trap();
        }
        // The caller reserves three output records disjoint from the input.
        unsafe {
            self.output.add(self.count as usize).write(Rectangle {
                rect,
                rgba,
                fill: u32::from(fill),
            })
        }
        self.count += 1;
    }
}

#[no_mangle]
extern "C" fn draw_layout() -> u32 {
    DRAW_LAYOUT ^ u32::from(cfg!(feature = "layout-id-trial"))
}

#[no_mangle]
unsafe extern "C" fn draw_run(input: *const u8, length: usize, output: *mut Rectangle) -> u32 {
    if length < mem::size_of::<Args>() {
        trap();
    }
    // The carrier supplies aligned, disjoint input and output ranges.
    let data = unsafe { slice::from_raw_parts(input, length) };
    let args = unsafe { &*input.cast::<Args>() };
    #[cfg(feature = "trap-trial")]
    if args.a3 == 1000.0 {
        trap();
    }
    #[cfg(feature = "spin-trial")]
    if args.a3 == 1000.0 {
        loop {
            core::hint::spin_loop();
        }
    }
    let mut sink = Rectangles { output, count: 0 };
    map_body::draw(
        args.a0.get(data).iter().map(|station| station.id.get(data)),
        args.a1.get(data),
        args.a2.get(data).iter().map(|departure| departure.at),
        args.a3,
        args.a4,
        [args.width, args.height],
        |rect, rgba, fill| {
            #[cfg(feature = "stale-output-trial")]
            if args.a3 > 0.0 && sink.count == 2 {
                sink.count += 1;
                return;
            }
            sink.push(rect, rgba, fill);
        },
    );
    sink.count
}
