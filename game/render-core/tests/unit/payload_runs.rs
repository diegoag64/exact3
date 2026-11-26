//! Producer calls hold payload contiguity, zeroed reuse and whole-run release.
use super::*;
use crate::producer::*;
use crate::{Renderer, ViewMath};
use exact_game_core::*;
use std::{cell::RefCell, rc::Rc};

type ResultCell = Rc<RefCell<Result<(), &'static str>>>;
struct Probe(usize, u8, ResultCell);
#[derive(Clone, Debug, PartialEq)]
struct Mark;
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Value;
components! { saved: [Value], looks: [Mark] }
struct Scene;
impl Game for Scene {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn((Value, Transform(math::Pose::IDENTITY)));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Value>(w, |_, _, out| {
            out.look(Mark);
        });
    }
    fn view(_: &Read, _: &mut ViewTick) {}
}
impl Producer for Probe {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("payload run probe");
        r.look::<Mark>();
        r.payload(4);
        r.pipeline(Pipeline::new(Role::DepthOnly, "unused", &[]));
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, _) in c.of::<Mark>() {
            *self.2.borrow_mut() = exercise(out, owner, self.0, self.1);
        }
    }
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}
fn exercise(out: &mut Records<'_>, owner: &Owner, n: usize, seed: u8) -> Result<(), &'static str> {
    let mut holes = Vec::new();
    let mut separators = Vec::new();
    for i in 0..n {
        let run = out.payloads((i % 4 + 1) as u32);
        for at in 0..run.len() {
            out.payload_at(run, at, &[123; 4]);
        }
        holes.push(run);
        separators.push(out.payload(&[222; 4]));
    }
    for run in holes {
        out.free_payload(run);
    }
    #[cfg(debug_assertions)]
    let before = out
        .store
        .payloads
        .runs
        .many
        .as_ref()
        .unwrap()
        .allocator
        .searches;
    #[cfg(all(test, debug_assertions))]
    {
        out.store
            .payloads
            .runs
            .many
            .as_mut()
            .unwrap()
            .allocator
            .split = seed == 1;
        out.store
            .payloads
            .runs
            .many
            .as_mut()
            .unwrap()
            .allocator
            .rescan = seed == 4;
    }
    let high = out.store.payloads.high();
    let large = out.payloads(5);
    if large.index() != high || large.len() != 5 {
        return Err("a run crosses an occupied slot");
    }
    #[cfg(debug_assertions)]
    {
        let searched = out
            .store
            .payloads
            .runs
            .many
            .as_ref()
            .unwrap()
            .allocator
            .searches
            - before;
        eprintln!("payload holes={n}: searches={searched}, bound={n}");
        if searched > n as u64 {
            return Err("allocation searches a hole twice");
        }
    }
    for round in 0..8 {
        let mut reused = Vec::new();
        for i in 0..n {
            let len = ((i + round) % 4 + 1) as u32;
            let run = out.payloads(len);
            if seed == 2 {
                out.update_payload(run, &[123; 4]);
            }
            for at in 0..len {
                if out.store.payloads.mirror.get(run.index() + at) != [0; 4] {
                    return Err("reused payloads are not zeroed");
                }
            }
            for at in 0..len {
                out.payload_at(
                    run,
                    if seed == 3 { 0 } else { at },
                    &at.wrapping_add(1).to_le_bytes(),
                );
            }
            for at in 0..len {
                if out.store.payloads.mirror.get(run.index() + at)
                    != at.wrapping_add(1).to_le_bytes()
                {
                    return Err("a payload offset writes another slot");
                }
            }
            reused.push(run);
        }
        for run in reused {
            out.free_payload(run);
        }
    }
    for separator in &separators {
        if out.store.payloads.mirror.get(separator.index()) != [222; 4] {
            return Err("a live neighbour was overwritten");
        }
    }
    out.set(owner, 0, Draw::new(0).payload(large));
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| out.free_payload(large))).is_ok() {
        return Err("a live reference was freed");
    }
    out.remove(owner, 0);
    out.free_payload(large);
    for run in separators {
        out.free_payload(run);
    }
    if out.store.payloads.high() != 0 {
        return Err("runs were not freed whole");
    }
    let all = out.payloads(high + 5);
    if all.index() != 0 {
        return Err("neighbouring holes did not coalesce");
    }
    out.free_payload(all);
    Ok(())
}
fn law(seed: u8) -> Result<(), &'static str> {
    for n in [16, 128] {
        let result = Rc::new(RefCell::new(Err("producer was not synced")));
        let mut renderer = Renderer::new(exact_gpu_device::Capabilities::default(), 1, 1);
        renderer.add(Probe(n, seed, result.clone()));
        let mut sim = Sim::new::<Scene>((), 1, Identity::default()).unwrap();
        renderer.advance(&mut sim, &mut [], 0, &Settings::default());
        (*result.borrow())?;
    }
    Ok(())
}
#[test]
fn payload_runs_use_the_lowest_contiguous_space_and_free_whole() {
    law(0).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_split_payload_run_is_refused() {
    assert_eq!(law(1), Err("a run crosses an occupied slot"));
}
#[cfg(debug_assertions)]
#[test]
fn seeded_unzeroed_payload_run_is_refused() {
    assert_eq!(law(2), Err("reused payloads are not zeroed"));
}
#[cfg(debug_assertions)]
#[test]
fn seeded_wrong_payload_offset_is_refused() {
    assert_eq!(law(3), Err("a payload offset writes another slot"));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_repeated_hole_search_is_refused() {
    assert_eq!(law(4), Err("allocation searches a hole twice"));
}

#[test]
fn first_run_preserves_single_allocations_and_their_holes() {
    let mut payloads = Payloads::new(4);
    let singles: Vec<_> = (0..5).map(|_| payloads.take(&[7; 4], 0, 1).0).collect();
    payloads.give(singles[1]);
    payloads.give(singles[2]);
    assert!(payloads.runs.many.is_none());
    let run = payloads.allocate(2, 0, 1);
    assert_eq!((run.index, run.len), (1, 2));
    for i in [0, 3, 4] {
        assert!(payloads.named(singles[i]).is_some());
    }
    payloads.give(run);
    for i in [0, 3, 4] {
        payloads.give(singles[i]);
    }
    assert_eq!(payloads.high(), 0);
}

#[cfg(debug_assertions)]
fn conversion(seed: bool) -> Result<(), &'static str> {
    let mut excess = false;
    for n in [128u32, 1_024] {
        let mut slots = crate::poses::Slots::default();
        for _ in 0..3 * n {
            slots.single();
        }
        for i in 0..n {
            slots.give(3 * i, 1);
            slots.give(3 * i + 1, 1);
        }
        slots.repeat_conversion = seed;
        assert_eq!(slots.run(2), 0);
        let bound = 8 * u64::from(2 * n) * u64::from(1 + (2 * n).ilog2()) + 32;
        eprintln!(
            "run activation N={n}: work={}, bound={bound}",
            slots.converted
        );
        assert!(slots.converted >= u64::from(2 * n));
        excess |= slots.converted > bound;
    }
    if excess {
        Err("run activation revisits the free slots")
    } else {
        Ok(())
    }
}
#[cfg(debug_assertions)]
#[test]
fn first_run_counts_its_free_slot_conversion() {
    conversion(false).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_repeated_conversion_is_refused() {
    assert_eq!(
        conversion(true),
        Err("run activation revisits the free slots")
    );
}
