//! Counters for tests of the selection and pricing work bounds.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

macro_rules! selection_counters {
    ($($counter:ident),+) => {
        #[derive(Default)]
        pub(crate) struct SelectionWork {
            $($counter: AtomicU64,)+
        }
        impl SelectionWork {
            $(pub(crate) fn $counter(&self, count: u64) {
                self.$counter.fetch_add(count, Relaxed);
            })+

            pub(crate) fn counts(&self) -> SelectionCounts {
                SelectionCounts { $($counter: self.$counter.load(Relaxed),)+ }
            }
        }

        #[derive(Debug, Default)]
        pub struct SelectionCounts { $(pub $counter: u64,)+ }
    }
}

selection_counters!(
    closures,
    dependency_edges,
    path_checks,
    steps,
    cargo_input_probes,
    projection_builds
);
