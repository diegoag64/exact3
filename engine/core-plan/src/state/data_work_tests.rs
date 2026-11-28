use super::*;

/// One indexed admission and at most the changed value's reader. No settled
/// value change means zero binding runs and zero publications.
#[test]
fn landing_one_source_visits_its_value_reader_only() {
    for n in [8, 64] {
        for http in [false, true] {
            let mut source = String::new();
            if http {
                for i in 0..n {
                    source.push_str(&format!(
                        "source read{i}() as shape number\n  url \"https://source.example/{i}\"\n"
                    ));
                }
            }
            source.push_str("component App\n");
            for i in 0..n {
                source.push_str(&format!(
                    "  resource answer{i} = read{i}() as shape number\n"
                ));
            }
            source.push_str("  view\n    column\n");
            for i in 0..n {
                source.push_str(&format!("      text answer{i}.toString()\n"));
            }
            let p = contract::compile(&source).unwrap();
            let mut links = crate::DYNAMIC;
            links.fetches = http.then_some(exact_core_fetch::FETCHES);
            for (answer, expected) in [(7., 1), (0., 0)] {
                for seed in [false, true] {
                    let mut s =
                        boot_selected(&p, 7, Constraints::new(20_480, 40_960), "/", 0., links)
                            .unwrap();
                    let first = s.take_revision().unwrap();
                    s.acknowledge(first.epoch).unwrap();
                    let (cap, value) = if http {
                        let work = s.take_http();
                        assert_eq!(work.len(), n);
                        let cap = work[0].capability;
                        let bytes = if answer == 0. { b"0" } else { b"7" };
                        (cap, s.decode_http(cap, bytes).expect("decoded number"))
                    } else {
                        let calls = s.take_calls();
                        assert_eq!(calls.len(), n);
                        (calls[0].capability, Value::Number(answer))
                    };
                    let count = s.state.as_ref().unwrap().evaluations;
                    let reads = s.core.door().admission_record_reads();
                    if seed {
                        // Subscribe every value reader to the one pending flag.
                        // Its settlement then evaluates unrelated values, even
                        // when the delivered value equals its stand-in.
                        let state = s.state.as_mut().unwrap();
                        let pending =
                            exact_core_data::cell(&p, 0, exact_core_eval::ResourcePart::Pending);
                        let text: Vec<_> = state
                            .graph
                            .bindings
                            .iter()
                            .enumerate()
                            .filter_map(|(index, binding)| {
                                matches!(binding.target, Destination::Property(_, Field::Text))
                                    .then_some(index)
                            })
                            .collect();
                        assert_eq!(text.len(), n);
                        for index in text {
                            state.graph.readers[pending].insert(index);
                        }
                    }
                    let start = std::time::Instant::now();
                    s.settle_work(cap, Some(value)).unwrap();
                    let publication = s.take_revision();
                    let elapsed = start.elapsed();
                    let runs = s.state.as_ref().unwrap().evaluations - count;
                    let admissions = s.core.door().admission_record_reads() - reads;
                    assert_eq!(publication.is_some(), answer != 0.);
                    assert_eq!(s.resource_value(0), Some(&Value::Number(answer)));
                    for i in 1..n {
                        assert_eq!(s.resource_value(i), Some(&Value::Number(0.)));
                    }
                    assert_eq!(admissions, 1);
                    println!("{n} resources, http={http}, answer={answer}, seed={seed}: {admissions} indexed admission, {runs} binding runs, publication={}, {elapsed:?}", publication.is_some());
                    let bound = |runs| (runs == expected).then_some(()).ok_or((runs, expected));
                    assert_eq!(bound(runs), if seed { Err((n, expected)) } else { Ok(()) });
                }
            }
        }
    }
}
