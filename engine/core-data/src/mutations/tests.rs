use super::*;
use exact_plan::builder::PlanBuilder;

/// Checking one declared refresh reads one count, independent of the number
/// of retained writers. The seed searches all counts before the same check.
#[test]
fn failed_reply_reads_only_its_refresh_targets() {
    for n in [8, 64] {
        let mut builder = PlanBuilder::default();
        let ids: Vec<_> = (0..n)
            .map(|i| builder.resource(&format!("r{i}"), "read", &[], TypesId(0), None))
            .collect();
        let mutation = builder.mutation("save", SlotsId(0), TypesId(0));
        builder.mutation_refreshes(mutation, &ids[..1]);
        let data = Data {
            refresh_writers: vec![1; n],
            ..Data::default()
        };
        for seed in [false, true] {
            data.refresh_reads.set(0);
            let mut changes = MutationChanges::default();
            let start = std::time::Instant::now();
            if seed {
                for id in &ids[1..] {
                    assert_eq!(data.refresh_count(id.0 as usize), 1);
                }
            }
            changes
                .adjust_refreshes(&data, builder.plan(), 0, -1, Some(false))
                .unwrap();
            let elapsed = start.elapsed();
            let reads = data.refresh_reads.get();
            let bound = |reads| (reads == 1).then_some(()).ok_or(reads);
            assert_eq!(changes.refresh, [0]);
            assert_eq!(bound(reads), if seed { Err(n) } else { Ok(()) });
            println!("{n} retained writers, seed={seed}: {reads} refresh reads in {elapsed:?}");
        }
    }
}
