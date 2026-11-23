//! The development order test (LLP 1183.001 A10).
use crate::{first_difference, Difference, Fault, InputEvent, Section, Sim, Tick};

/// Events to queue and the number of ticks to compare from the simulations' state.
#[derive(Clone, Debug, Default)]
pub struct Script {
    pub events: Vec<InputEvent>,
    pub ticks: u64,
}

/// The first saved difference and the tick that produced it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderDependence {
    pub tick: Tick,
    pub difference: Difference,
}

impl Sim {
    /// A twin whose queries, `for_each` and reductions walk in the order `seed`
    /// selects. Indexes, handles and saved values stay unchanged. Hierarchy walks
    /// (`children`, `descendants`) keep their contracted attachment order;
    /// page reads keep index order, and input and emissions keep arrival order.
    pub fn permuted(&mut self, seed: u64) -> Sim {
        let twin = self.checkpoint().open();
        twin.world.store.work().permute(Some(seed));
        twin
    }
}

/// Steps private copies by the same script and compares everything saved,
/// including messages, cues and the emitted digest. Leaves both inputs unchanged.
/// Refuses events in the past and simulations at different starting ticks.
pub fn first_order_dependence(a: &Sim, b: &Sim, script: &Script) -> Option<OrderDependence> {
    assert_eq!(
        a.tick(),
        b.tick(),
        "order test needs simulations at the same tick"
    );
    let (mut a, mut b) = (a.order_copy(), b.order_copy());
    for sim in [&mut a, &mut b] {
        for event in &script.events {
            sim.input(event.clone())
                .unwrap_or_else(|e| panic!("order test script: {e}"));
        }
    }
    for _ in 0..script.ticks {
        let tick = a.tick();
        a.step(1);
        b.step(1);
        if let Some(difference) =
            first_difference(&a.save(), &b.save()).expect("the simulations' own saves are read")
        {
            if a.world.store.work().fault(Fault::OrderSkipsEmitted)
                && matches!(
                    difference.section,
                    Section::Messages | Section::Cues | Section::Emitted
                )
            {
                continue;
            }
            return Some(OrderDependence { tick, difference });
        }
    }
    None
}
