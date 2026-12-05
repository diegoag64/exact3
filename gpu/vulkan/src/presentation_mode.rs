/// Only a paced device schedules polls while an idle compile worker warms.
pub trait Warmth: Default + Send + Sync + 'static {
    const TRACKED: bool;
    fn began(&self);
    fn ended(&self);
}

#[derive(Default)]
pub struct Untracked;

impl Warmth for Untracked {
    const TRACKED: bool = false;

    fn began(&self) {}

    fn ended(&self) {}
}

/// Selects presentation state at compile time, including in builds that link both devices.
pub trait Mode: Default {
    type Warmth: Warmth;
    type PoolCache: crate::ffi::PoolCache;
    const PACED: bool;

    fn shown(&self) -> bool;

    #[cfg(any(target_os = "android", feature = "frame-pacing", test))]
    fn pacing(&mut self) -> &mut Paced;
}

#[derive(Default)]
pub struct Plain;

impl Mode for Plain {
    type Warmth = Untracked;
    type PoolCache = ();
    const PACED: bool = false;

    #[inline]
    fn shown(&self) -> bool {
        true
    }

    #[cfg(any(target_os = "android", feature = "frame-pacing", test))]
    fn pacing(&mut self) -> &mut Paced {
        unreachable!("plain presentation has no pacing state")
    }
}

#[cfg(any(target_os = "android", feature = "frame-pacing", test))]
mod paced {
    use super::{Mode, Warmth};
    use crate::timing::TimingQueue;
    use std::{
        cell::{Cell, RefCell},
        collections::{BTreeMap, BTreeSet},
        rc::Weak,
        sync::atomic::{AtomicUsize, Ordering},
        time::Instant,
    };

    impl Warmth for AtomicUsize {
        const TRACKED: bool = true;

        fn began(&self) {
            self.fetch_add(1, Ordering::Relaxed);
        }

        fn ended(&self) {
            self.fetch_sub(1, Ordering::AcqRel);
        }
    }

    pub struct Paced {
        pub(crate) visible: bool,
        pub(crate) drop_deadline: Option<Instant>,
        pub(crate) native_timing: Option<ash::google::display_timing::Device>,
        pub(crate) deadlines: RefCell<Weak<Cell<Option<u64>>>>,
        pub(crate) queues: BTreeMap<u32, TimingQueue>,
        pub(crate) pending: BTreeSet<u32>,
    }

    impl Default for Paced {
        fn default() -> Self {
            Self {
                visible: true,
                drop_deadline: None,
                native_timing: None,
                deadlines: RefCell::default(),
                queues: BTreeMap::new(),
                pending: BTreeSet::new(),
            }
        }
    }

    impl Mode for Paced {
        type Warmth = AtomicUsize;
        type PoolCache = crate::ffi::DedicatedPools;
        const PACED: bool = true;

        fn shown(&self) -> bool {
            self.visible
        }

        fn pacing(&mut self) -> &mut Paced {
            self
        }
    }
}

#[cfg(any(target_os = "android", feature = "frame-pacing", test))]
pub use paced::Paced;
