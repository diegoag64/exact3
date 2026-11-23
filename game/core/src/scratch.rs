//! Storage whose capacity survives ticks and whose contents cannot determine one.
use crate::World;
use std::any::{type_name, Any, TypeId};

/// Unsaved tick storage. `clear` must remove everything an answer could depend on,
/// or retain only fields each use overwrites before reading. Keep allocations.
///
/// Give each buffer a named wrapper; vectors deliberately have no blanket implementation.
/// ```compile_fail,E0277
/// use exact_game_core::World;
/// fn tick(w: &mut World) { w.with_scratch::<Vec<u32>, _>(|_, _| ()); }
/// ```
pub trait Scratch: Default + 'static {
    fn clear(&mut self);
}
struct Slot {
    id: TypeId,
    value: Option<Box<dyn Any>>,
    epoch: u64,
    #[cfg(debug_assertions)]
    name: &'static str,
}
#[derive(Default)]
pub(crate) struct Scratches {
    slots: Vec<Slot>,
    epoch: u64,
}
impl Scratches {
    pub fn begin(&mut self) {
        self.epoch = self.epoch.checked_add(1).expect("scratch epochs exhausted");
    }
    #[cfg(debug_assertions)]
    fn used(&self) -> Vec<&'static str> {
        self.slots
            .iter()
            .filter(|s| s.epoch == self.epoch)
            .map(|s| s.name)
            .collect()
    }
}
impl World {
    /// Uses this world's storage for `S`, clearing it before its first use this tick.
    /// It is absent from saves, hashes and checkpoints, and unavailable to `Read`.
    /// A nested use of the same type is refused; use distinct wrapper types.
    pub fn with_scratch<S: Scratch, R>(
        &mut self,
        use_it: impl FnOnce(&mut World, &mut S) -> R,
    ) -> R {
        let at = self
            .scratch
            .slots
            .iter()
            .position(|s| s.id == TypeId::of::<S>())
            .unwrap_or_else(|| {
                self.scratch.slots.push(Slot {
                    id: TypeId::of::<S>(),
                    value: Some(Box::new(S::default())),
                    epoch: self.scratch.epoch.wrapping_sub(1),
                    #[cfg(debug_assertions)]
                    name: type_name::<S>(),
                });
                self.scratch.slots.len() - 1
            });
        let clear = self.scratch.slots[at].epoch != self.scratch.epoch
            || self.store.work().fault(crate::Fault::RepeatedScratchClear);
        let value = self.scratch.slots[at]
            .value
            .take()
            .unwrap_or_else(|| scratch_in_use(crate::data::shown(type_name::<S>())));
        self.scratch.slots[at].epoch = self.scratch.epoch.wrapping_sub(1);
        let mut loan = Loan {
            world: self,
            at,
            value: Some(value),
        };
        let typed = loan
            .value
            .as_mut()
            .unwrap()
            .downcast_mut::<S>()
            .expect("scratch found by type");
        if clear {
            if loan.world.store.work().fault(crate::Fault::FreshScratch) {
                *typed = S::default();
            }
            loan.world
                .store
                .work()
                .add(exact_game_store::Count::ScratchClears, 1);
            typed.clear();
        }
        let result = use_it(loan.world, typed);
        loan.world.scratch.slots[at].epoch = loan.world.scratch.epoch;
        result
    }
}

struct Loan<'a> {
    world: &'a mut World,
    at: usize,
    value: Option<Box<dyn Any>>,
}
impl Drop for Loan<'_> {
    fn drop(&mut self) {
        self.world.scratch.slots[self.at].value = self.value.take();
    }
}

#[cfg(debug_assertions)]
mod proof {
    use crate::{Sim, Tick};
    /// The first divergent tick and the scratch types it used. No type is omitted
    /// when several cooperate in the divergence.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ScratchMismatch {
        pub tick: Tick,
        pub types: Vec<&'static str>,
    }
    impl std::fmt::Display for ScratchMismatch {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "scratch {:?} changes the hash at tick {}; clear every value a tick reads, or overwrite it before reading", self.types, self.tick.0)
        }
    }
    impl std::error::Error for ScratchMismatch {}
    impl Sim {
        /// Runs each tick beside two references with default scratch: one opened
        /// from a checkpoint, one saved and loaded with rebuilt derived state.
        /// Each proved tick costs three ticks, a checkpoint/open, a save/load,
        /// and three hashes. Refuses the first divergent hash. The diagnostic
        /// lists every scratch type used in the tick, not the cause.
        pub fn prove_scratch(&mut self, ticks: u64) -> Result<(), ScratchMismatch> {
            for _ in 0..ticks {
                let tick = self.tick();
                let mut checkpoint = self.checkpoint().open();
                checkpoint.world.scratch = Default::default();
                let mut fresh = self.order_copy();
                fresh.world.scratch = Default::default();
                fresh.step(1);
                checkpoint.step(1);
                self.step(1);
                let (kept, loaded, opened) = (self.hash(), fresh.hash(), checkpoint.hash());
                if kept != loaded || kept != opened {
                    return Err(ScratchMismatch {
                        tick,
                        types: self.world.scratch.used(),
                    });
                }
            }
            Ok(())
        }
    }
}
#[cfg(debug_assertions)]
pub use proof::ScratchMismatch;

macro_rules! refusals {
    ($name:ident($arg:ident: $ty:ty) = $code:literal: $message:literal;) => {
        #[cold]
        fn $name($arg: $ty) -> ! {
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            panic!($message);
            #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
            crate::data::refusal::raise_refusal(crate::data::refusal::Refusal {
                code: $code,
                arguments: vec![$arg.into()],
            });
        }
    };
}
refusals! {
    scratch_in_use(name: &'static str) = "E0460": "scratch `{name}` is already in use; use a distinct wrapper type";
}
