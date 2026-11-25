use exact_game_core::{data::migrate, *};
const OLD: Identity = Identity {
    logic: 90,
    content: 1,
};
const NOW: Identity = Identity {
    logic: 91,
    content: 1,
};
#[derive(Clone, Copy, Default, Data)]
struct ContentValue(u32);
#[derive(Clone, Copy, Default, Data)]
struct Row(u32);
components! { saved: [Row], resources: [ContentValue] }
mod old {
    use super::*;
    #[derive(Clone, Copy, Default, Data)]
    #[data(name = "migration.Args")]
    pub struct Args {
        #[data(tag = 1)]
        pub rate: u8,
    }
    pub struct Old;
    impl Game for Old {
        type Args = Args;
        fn registration() -> Registration {
            Registration::new()
                .list(list())
                .computed::<ContentValue, Args>(|a| ContentValue(a.rate as u32))
        }
        fn setup(w: &mut World, _: &Args) {
            w.spawn(Row(4));
        }
        fn tick(w: &mut World, _: &Input, a: &Args) {
            for (_, mut r) in w.query::<&mut Row>().iter() {
                r.0 = a.rate as u32;
            }
        }
        fn present(_: &Read, _: &mut Present, _: &Settings) {}
        fn view(_: &Read, _: &mut ViewTick) {}
    }
}
#[derive(Clone, Copy, Default, Data)]
#[data(name = "migration.Args")]
struct Args {
    #[data(tag = 1)]
    rate: u32,
}
struct Current<const FAULT: u8>;
impl<const F: u8> Game for Current<F> {
    type Args = Args;
    fn registration() -> Registration {
        let r = Registration::new()
            .list(list())
            .computed::<ContentValue, Args>(|a| ContentValue(a.rate * 2))
            .continues(
                NOW,
                OLD,
                vec![
                    migrate::<old::Args, Args>(|a| {
                        Some(Args {
                            rate: a.rate as u32 + 10,
                        })
                    }),
                    migrate::<Row, Row>(|Row(v)| Some(Row(v + 100))),
                ],
            );
        #[cfg(debug_assertions)]
        let r = match F {
            1 => r.migration_seeded(data::MigrationFault::SkipSealed),
            2 => r.migration_seeded(data::MigrationFault::SkipQueued),
            _ => r,
        };
        r
    }
    fn setup(_: &mut World, _: &Args) {}
    fn tick(w: &mut World, _: &Input, a: &Args) {
        for (_, mut r) in w.query::<&mut Row>().iter() {
            r.0 = a.rate;
        }
    }
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
    fn view(_: &Read, _: &mut ViewTick) {}
}
fn saved() -> Vec<u8> {
    let mut s = Sim::new::<old::Old>(old::Args { rate: 3 }, 0, OLD).unwrap();
    s.set_args(old::Args { rate: 4 });
    s.step(1);
    s.input(InputEvent {
        at: Tick(3),
        player: Player(0),
        kind: InputKind::Arguments(data::encode(&old::Args { rate: 5 })),
    })
    .unwrap();
    s.save()
}
fn accept<const F: u8>() -> Result<(), String> {
    let (mut s, report) = Sim::load_reported::<Current<F>>(&saved()).map_err(|e| e.to_string())?;
    assert_eq!(s.world().resource::<ContentValue>().0, 26);
    let args = &report.records[0];
    assert_eq!(args.id, data::record_id(&Args::shape()));
    assert_eq!(args.migrated, 3);
    assert_eq!(
        report
            .records
            .iter()
            .find(|r| r.id == Row::ID)
            .unwrap()
            .migrated,
        1
    );
    assert_eq!(
        data::decode::<Args>(&Sim::inspect(&s.save()).unwrap().arguments)
            .unwrap()
            .rate,
        14
    );
    s.step(4);
    assert_eq!(s.world().query::<&Row>().iter().next().unwrap().1 .0, 15);
    let (again, report) = Sim::load_reported::<Current<F>>(&s.save()).map_err(|e| e.to_string())?;
    assert_eq!(s.hash(), again.hash());
    assert!(report.records.iter().all(|r| r.migrated == 0));
    Ok(())
}
#[test]
fn arguments_sealed_and_queued_migrate_before_rows_and_content() {
    accept::<0>().unwrap();
}
#[test]
#[cfg(debug_assertions)]
fn seeded_sealed_arguments_are_refused() {
    assert!(accept::<1>().is_err());
}
#[test]
#[cfg(debug_assertions)]
fn seeded_queued_arguments_are_refused() {
    assert!(accept::<2>().is_err());
}
/// A move a host holds for the next tick is in the save's input section after the queue;
/// a save that is migrated keeps it, as a load of its own identity does.
#[test]
fn a_held_move_survives_a_migrated_load() {
    let mut s = Sim::new::<old::Old>(old::Args { rate: 3 }, 0, OLD).unwrap();
    s.step(1);
    let held = InputEvent {
        at: Tick(1),
        player: Player(0),
        kind: InputKind::Pointer(Pointer {
            position: [9, 0],
            view_size: [64, 64],
            view: 0,
            phase: PointerPhase::Move,
            ray: None,
        }),
    };
    s.held_moves().push(held.clone());
    let mut now = Sim::load::<Current<0>>(&s.save()).unwrap();
    assert_eq!(now.held_moves(), &vec![held.clone()]);
    let mut again = Sim::load::<Current<0>>(&now.save()).unwrap();
    assert_eq!(again.held_moves(), &vec![held]);
    assert_eq!(now.hash(), again.hash());
}
