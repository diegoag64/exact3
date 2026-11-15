use exact_engine_cost::*;
use serde_json::json;
use std::hint::black_box;
fn main() {
    let mode = std::env::args()
        .nth(1)
        .expect("use smoke, instrument, or measure");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let plan = contract::compile_path(&root.join("apps/notes/app.contract"))
        .unwrap()
        .encode();
    if mode == "smoke" || mode == "seed" {
        let mut errors = vec![];
        for turn in 1..=7 {
            let a = run(shell(&plan), 10, turn);
            let mut b = run(interim(&plan), 10, turn);
            if mode == "seed" && turn == 2 {
                b.texts.push("wrong title".into());
            }
            if let Err(e) = same(&a, &b) {
                errors.push(format!("turn {turn}: {e}"));
            }
            let has = |text: &str| a.texts.iter().any(|s| s == text);
            assert!(
                has(if [2, 5, 6, 7].contains(&turn) && turn != 6 {
                    "Note 1x"
                } else {
                    "Note 1"
                }),
                "turn {turn}: expected title missing: {:?}",
                a.texts
            );
            println!(
                "turn {turn}: shell {} bytes/{} nodes, interim {} bytes/{} nodes",
                a.bytes, a.changed, b.bytes, b.changed
            );
        }
        assert!(errors.is_empty(), "{}", errors.join("; "));
    } else if mode == "instrument" {
        let empty: Vec<_> = (0..200)
            .map(|_| measured(|| black_box(())).1.instructions)
            .collect();
        let mut checks = vec![];
        for name in ["shell", "interim"] {
            let mut batches = vec![];
            for _ in 0..2 {
                let v: Vec<_> = (0..30)
                    .map(|_| {
                        if name == "shell" {
                            run(shell(&plan), 1000, 5)
                        } else {
                            run(interim(&plan), 1000, 5)
                        }
                    })
                    .collect();
                batches.push(summary(&v)["instructions"].as_u64().unwrap());
            }
            let fraction = (batches[0] as f64 / batches[1] as f64 - 1.).abs();
            checks.push(json!({"engine":name,"n":1000,"turn":5,"batches":batches,
                "difference_fraction":fraction,"within_two_percent":fraction <= 0.02}));
        }
        println!(
            "{}",
            json!({"empty_instructions_median":median(empty.clone()),
            "empty_instructions_min":empty.iter().min(),"checks":checks})
        );
    } else {
        assert_eq!(mode, "measure", "use smoke, seed, instrument, or measure");
        for n in [10, 100, 1000, 10000] {
            for turn in 1..=7 {
                let repetitions = if n == 10000 { 30 } else { 200 };
                let (mut a, mut b) = (vec![], vec![]);
                for i in 0..repetitions + 2 {
                    // Alternate engine order; discard two warm-ups for each cell.
                    let (x, y) = if i % 2 == 0 {
                        (run(shell(&plan), n, turn), run(interim(&plan), n, turn))
                    } else {
                        let y = run(interim(&plan), n, turn);
                        (run(shell(&plan), n, turn), y)
                    };
                    same(&x, &y).unwrap();
                    if i >= 2 {
                        a.push(x);
                        b.push(y);
                    }
                }
                println!(
                    "{}",
                    json!({"n":n,"turn":turn,"shell":summary(&a),"interim":summary(&b)})
                );
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parity_refuses_a_changed_published_title() {
        let a = Sample {
            texts: vec!["Note 1".into()],
            ..Sample::default()
        };
        let b = Sample {
            texts: vec!["wrong title".into()],
            ..Sample::default()
        };
        assert!(same(&a, &a).is_ok());
        assert!(same(&a, &b).is_err());
    }
}
