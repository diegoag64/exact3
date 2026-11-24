#![forbid(unsafe_code)]
use exact_game_store::PagedVec;
use std::hint::black_box;
use std::time::Instant;
fn time(mut run: impl FnMut(), operations: u32) -> f64 {
    let mut readings = Vec::new();
    for _ in 0..11 {
        let start = Instant::now();
        run();
        readings.push(start.elapsed().as_nanos() as f64 / f64::from(operations));
    }
    readings.sort_by(f64::total_cmp);
    readings[5]
}
fn main() {
    let n = 262144u32;
    let mut paged: PagedVec<u32> = (0..n).collect();
    let mut flat: Vec<u32> = (0..n).collect();
    // Bars fixed before running: sequential reads <= 2x Vec; guarded writes <= 3x Vec.
    let cursor_read = time(
        || {
            for start in (0..n).step_by(512) {
                for value in paged.read_page(start).unwrap() {
                    black_box(value);
                }
            }
        },
        n,
    );
    let vec_read = time(
        || {
            for value in &flat {
                black_box(value);
            }
        },
        n,
    );
    let cursor_write = time(
        || {
            for start in (0..n).step_by(512) {
                for value in &mut *paged.write_page(start).unwrap() {
                    *value = black_box(7);
                }
            }
        },
        n,
    );
    let vec_write = time(
        || {
            for value in &mut flat {
                *value = black_box(7);
            }
        },
        n,
    );
    println!("cursor read={cursor_read:.3}ns Vec={vec_read:.3}ns ratio={:.3} bar=2; cursor write={cursor_write:.3}ns Vec={vec_write:.3}ns ratio={:.3} bar=3", cursor_read/vec_read, cursor_write/vec_write);
    let checkpoint = time(
        || {
            for _ in 0..1000 {
                let before = paged.clone();
                *paged.get_mut(n / 2).unwrap() = black_box(7);
                paged = before;
            }
        },
        1000,
    );
    println!("262144 elements: checkpoint/write/restore={checkpoint:.3}ns");
}
