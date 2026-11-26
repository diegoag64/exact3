#![forbid(unsafe_code)]
#[path = "../tests/common/mod.rs"]
mod common;
fn main() {
    println!("digest {:016x}", common::digest());
    for count in [2880, 16384] {
        for _ in 0..10 {
            common::frame(count);
        }
        let start = std::time::Instant::now();
        for _ in 0..100 {
            common::frame(count);
        }
        println!(
            "native {count} {:.3} us/frame {} bytes/frame",
            start.elapsed().as_secs_f64() * 10000.0,
            count * 64
        );
    }
}
