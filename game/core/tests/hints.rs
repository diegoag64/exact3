//! A change reads its own row in its own store (LLP 1183.000 F1). The interface
//! offers no other reading: the compile-fail cases are `LookChange`'s doc tests.
//! These are the cases a run can still reach: a row a later present removed, and
//! a slot freed and reused between two presents.
use exact_game_core::*;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Value(u32);
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct Order(u32);
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seen(u32);
components! { saved: [Value], resources: [Order], looks: [Seen], }

/// Two entities, and the world's instances the resource names: 0 declares `a`
/// and `b`, 1 only `b`, 2 `b` and `c`.
struct Hinted;
impl Game for Hinted {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, order: &u32) {
        w.insert_resource(Order(*order));
        w.spawn(Value(1));
        w.spawn(Value(2));
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        let order = w.resource::<Order>().0;
        p.each::<Value>(w, |_, value, out| {
            out.look(Seen(value.0));
        });
        p.global(|out| {
            let names: &[&str] = match order {
                0 => &["a", "b"],
                1 => &["b"],
                _ => &["b", "c"],
            };
            for name in names {
                out.instance(*name)
                    .look(Seen(100 * name.len() as u32 + name.as_bytes()[0] as u32));
            }
        });
    }
}

fn sim(order: u32) -> Sim {
    Sim::new::<Hinted>(order, 1, Identity::default()).unwrap()
}

/// Presents with the instances `order` names, then reads every change since
/// `since`: its owner, its kind, the value it reads and the value the search
/// finds.
fn present(sim: &mut Sim, order: u32, since: u64) -> Vec<Reading> {
    sim.edit(|w| w.resource_mut::<Order>().0 = order);
    sim.present(&Settings::default());
    let looks = sim.looks();
    let read = |c: LookChange| Reading {
        instance: matches!(c.owner(), Owner::Instance { .. }),
        change: c.change(),
        value: c.value::<Seen>().map(|(seen, _)| *seen),
        searched: looks.row::<Seen>(c.owner()).map(|(seen, _)| *seen),
    };
    looks.changes(since).map(read).collect()
}

#[derive(Debug, PartialEq)]
struct Reading {
    instance: bool,
    change: Change,
    value: Option<Seen>,
    searched: Option<Seen>,
}

fn instances(reads: &[Reading]) -> Vec<(Change, Option<Seen>)> {
    let of = reads.iter().filter(|r| r.instance);
    of.map(|r| (r.change, r.value)).collect()
}

#[test]
fn each_change_reads_the_row_the_search_finds() {
    let mut sim = sim(0);
    let since = sim.looks().serial();
    let reads = present(&mut sim, 0, since);
    assert!(!reads.is_empty());
    for read in &reads {
        assert_eq!(read.value, read.searched, "{read:?}");
    }
}

#[test]
fn a_change_whose_row_a_later_present_removed_reads_nothing() {
    let mut sim = sim(0);
    let since = sim.looks().serial();
    present(&mut sim, 0, since);
    // `a` goes; the changes of both presents are read.
    let reads = present(&mut sim, 1, since);
    let (b, gone) = (Some(Seen(198)), None);
    let want = [
        (Change::Added, gone),
        (Change::Added, b),
        (Change::Removed, gone),
    ];
    assert_eq!(instances(&reads), want);
}

#[test]
fn a_slot_freed_and_reused_between_presents_reads_its_new_row() {
    let mut sim = sim(0);
    let since = sim.looks().serial();
    present(&mut sim, 0, since);
    let since = sim.looks().serial();
    present(&mut sim, 1, since);
    // `c` takes the slot `a` left.
    let since = sim.looks().serial();
    let reads = present(&mut sim, 2, since);
    assert_eq!(instances(&reads), [(Change::Added, Some(Seen(199)))]);
    assert_eq!(
        reads.iter().find(|r| r.instance).unwrap().searched,
        Some(Seen(199))
    );
}
