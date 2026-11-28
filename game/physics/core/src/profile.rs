//! Counts and timers linked only by the pile profile (`--cfg physics_profile`).
#[cfg(physics_profile)]
mod readings {
    use std::{collections::BTreeMap, time::Instant};

    type Phase = (&'static str, u32, u32);

    #[derive(Clone, Copy, Debug, Default)]
    struct Reading {
        ns: u128,
        work: u64,
        calls: u64,
    }

    #[derive(Default)]
    pub struct Profile {
        stages: BTreeMap<Phase, Reading>,
        pairs: [[Reading; 5]; 5],
        patches: [u64; 5],
        solved: [u64; 5],
        supported: [u64; 5],
    }

    impl Profile {
        pub fn record(
            &mut self,
            start: Instant,
            name: &'static str,
            substep: u32,
            iteration: u32,
            work: u64,
        ) {
            self.add((name, substep, iteration), start.elapsed().as_nanos(), work);
        }

        /// The first relaxation sweep, split into its refreshes and its solve, each
        /// with the coordinates it visited.
        pub fn relax(
            &mut self,
            start: Instant,
            refresh_ns: u128,
            sub: u32,
            [refreshed, relaxed]: [u64; 2],
            solve: bool,
        ) {
            let elapsed = start.elapsed().as_nanos();
            self.add(("refresh", sub, 0), refresh_ns, refreshed);
            if solve {
                self.add(("relax", sub, 0), elapsed - refresh_ns, relaxed);
            }
        }

        fn add(&mut self, phase: Phase, ns: u128, work: u64) {
            let reading = self.stages.entry(phase).or_default();
            reading.ns += ns;
            reading.work += work;
            reading.calls += 1;
        }

        pub fn narrow(&mut self, start: Instant, a: usize, b: usize, count: usize) {
            let elapsed = start.elapsed().as_nanos();
            let reading = &mut self.pairs[a.min(b)][a.max(b)];
            reading.ns += elapsed;
            reading.calls += 1;
            reading.work += count as u64;
            self.patches[count] += 1;
        }

        pub fn contact(&mut self, points: usize, supporting: usize) {
            self.solved[points] += 1;
            self.supported[supporting] += 1;
        }

        /// The pile has four substeps with one velocity and one relaxation sweep each.
        pub fn check_pile(&self, manifolds: u64, points: u64, coordinates: u64) {
            assert_eq!(self.solved.iter().sum::<u64>(), manifolds);
            let solved_points = self
                .solved
                .iter()
                .enumerate()
                .map(|(i, n)| i as u64 * n)
                .sum::<u64>();
            assert_eq!(solved_points, points);
            for sub in 0..4 {
                for name in ["velocity", "refresh", "relax"] {
                    let phase = self
                        .stages
                        .get(&(name, sub, 0))
                        .copied()
                        .unwrap_or_default();
                    assert_eq!(
                        (phase.calls, phase.work),
                        (1, coordinates),
                        "{name} pass {sub} must account for every coordinate"
                    );
                }
            }
        }

        /// Print the partition for one measured tick, including the exact row counts.
        pub fn print(&self, names: &[&str], tick_ns: u128) {
            let mut measured = 0;
            for (&(name, substep, iteration), reading) in &self.stages {
                measured += reading.ns;
                println!(
                    "{name} sub={substep} iter={iteration} ns={} work={} calls={}",
                    reading.ns, reading.work, reading.calls
                );
            }
            for (a, row) in self.pairs.iter().enumerate() {
                for (b, reading) in row.iter().enumerate().filter(|(_, r)| r.calls != 0) {
                    measured += reading.ns;
                    println!(
                        "narrow {}-{} ns={} pairs={} points={}",
                        names[a], names[b], reading.ns, reading.calls, reading.work
                    );
                }
            }
            println!(
                "points per patch {:?}, per solved manifold {:?}, supporting per manifold {:?}",
                self.patches, self.solved, self.supported
            );
            println!("profile tick ns={tick_ns} accounted={measured}");
        }
    }
}

#[cfg(physics_profile)]
pub use readings::Profile;

#[cfg(physics_profile)]
#[macro_export]
macro_rules! profile_start {
    ($start:ident) => {
        let $start = std::time::Instant::now();
    };
}
#[cfg(not(physics_profile))]
#[macro_export]
macro_rules! profile_start {
    ($start:ident) => {};
}

#[cfg(physics_profile)]
#[macro_export]
macro_rules! profile_end {
    ($start:ident, $profile:expr, $name:expr, $work:expr) => {
        $crate::profile_end!($start, $profile, $name, 0, 0, $work)
    };
    ($start:ident, $profile:expr, $name:expr, $sub:expr, $iteration:expr, $work:expr) => {
        $profile.record($start, $name, $sub, $iteration, $work as u64)
    };
}
#[cfg(not(physics_profile))]
#[macro_export]
macro_rules! profile_end {
    ($($arg:tt)*) => {};
}
