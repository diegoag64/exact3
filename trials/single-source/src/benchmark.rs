use crate::support::V;
use serde_json::{Value, json};
use std::{hint::black_box, time::Instant};
pub(crate) fn run(iterations: u64, eval: impl Fn() -> V) -> Value {
    assert!(iterations > 0, "choose at least one benchmark iteration");
    for _ in 0..100 {
        black_box(eval());
    }
    let mut samples = Vec::new();
    for _ in 0..7 {
        let start = Instant::now();
        for _ in 0..iterations {
            black_box(eval());
        }
        samples.push(start.elapsed().as_nanos() as f64 / iterations as f64);
    }
    let mut sorted = samples.clone();
    sorted.sort_by(f64::total_cmp);
    json!({"unit":"ns/op","iterations":iterations,"min":sorted[0],"median":sorted[3],"max":sorted[6],"samples":samples})
}
