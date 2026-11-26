use exact_game_core::*;

const OLD: Identity = Identity {
    logic: 11,
    content: 0,
};
const NOW: Identity = Identity {
    logic: 12,
    content: 0,
};
#[derive(Clone, Copy, Default, Data)]
#[data(name = "settled.Args")]
struct Fields {
    paused: bool,
    allow: bool,
}
#[derive(Clone, Copy, Default, Data)]
#[data(name = "settled.Args")]
struct Added {
    #[data(tag = 1)]
    allow: bool,
    #[data(tag = 0)]
    paused: bool,
    #[data(tag = 2, default)]
    marker: u8,
}
#[derive(Clone, Default)]
struct Arguments<const EVOLVED: bool, const NORMAL: bool>(Fields);
impl<const E: bool, const N: bool> data::Data for Arguments<E, N> {
    fn encode(&self, w: &mut data::Writer) {
        if E {
            Added {
                allow: self.0.allow,
                paused: self.0.paused,
                marker: 0,
            }
            .encode(w);
        } else {
            self.0.encode(w);
        }
    }
    fn decode(r: &mut data::Reader) -> Result<Self, data::DecodeError> {
        let mut fields = if E {
            let a = Added::decode(r)?;
            Fields {
                paused: a.paused,
                allow: a.allow,
            }
        } else {
            Fields::decode(r)?
        };
        if N {
            fields.paused &= fields.allow;
        }
        Ok(Self(fields))
    }
    fn shape() -> data::Shape {
        if E {
            Added::shape()
        } else {
            Fields::shape()
        }
    }
}
#[derive(Clone, Default)]
struct Legacy<const RENAMED: bool>(Fields);
impl<const R: bool> data::Data for Legacy<R> {
    fn encode(&self, w: &mut data::Writer) {
        self.0.encode(w);
    }
    fn decode(r: &mut data::Reader) -> Result<Self, data::DecodeError> {
        Ok(Self(Fields::decode(r)?))
    }
    fn shape() -> data::Shape {
        let mut shape = Fields::shape();
        if R {
            let data::Shape::Record(record) = &mut shape else {
                unreachable!()
            };
            record.id = data::fnv1a(b"settled.Legacy");
            record.name = "settled.Legacy";
        }
        shape
    }
}
#[derive(Clone, Copy, Data)]
struct Sealed(bool);
#[derive(Clone, Copy, Data)]
struct Seen(bool);
components! { resources: [Sealed, Seen] }
struct Earlier<const R: bool>;
impl<const R: bool> Game for Earlier<R> {
    type Args = Legacy<R>;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .computed::<Sealed, Legacy<R>>(|a| Sealed(a.0.paused))
    }
    fn setup(w: &mut World, _: &Legacy<R>) {
        w.insert_resource(Seen(false));
    }
    fn tick(_: &mut World, _: &Input, _: &Legacy<R>) {}
}
struct Build<const E: bool, const N: bool, const R: bool, const SEED: bool = false>;
impl<const E: bool, const N: bool, const R: bool, const S: bool> Game for Build<E, N, R, S> {
    type Args = Arguments<E, N>;
    fn registration() -> Registration {
        let steps = if R {
            vec![data::renamed(
                data::record_id(&Legacy::<R>::shape()),
                data::record_id(&Fields::shape()),
            )]
        } else {
            vec![]
        };
        let r = Registration::new()
            .list(list())
            .computed::<Sealed, Self::Args>(|a| Sealed(a.0.paused))
            .continues(NOW, OLD, steps);
        #[cfg(debug_assertions)]
        let r = if S {
            r.migration_seeded(data::MigrationFault::ShapeOnlyQueued)
        } else {
            r
        };
        r
    }
    fn setup(_: &mut World, _: &Self::Args) {}
    fn tick(w: &mut World, _: &Input, a: &Self::Args) {
        w.resource_mut::<Seen>().0 = a.0.paused;
    }
}
fn case<const E: bool, const N: bool, const R: bool, const S: bool>() {
    let mut old = Sim::new::<Earlier<R>>(
        Legacy(Fields {
            paused: true,
            allow: false,
        }),
        0,
        OLD,
    )
    .unwrap();
    old.input(InputEvent {
        at: Tick(1),
        player: Player(0),
        kind: InputKind::Arguments(vec![1, 0]),
    })
    .unwrap();
    let mut ordinary = Sim::load::<Build<E, N, R, S>>(&old.save()).unwrap();
    let mut reported = Sim::load_reported::<Build<E, N, R, S>>(&old.save())
        .unwrap()
        .0;
    let queued = if E {
        vec![0, u8::from(!N), 0]
    } else {
        vec![1, 0]
    };
    eprintln!(
        "evolved={E} normalizing={N} step={R}: queued={:?}; sealed={}",
        ordinary.holding()[0].kind,
        ordinary.world().resource::<Sealed>().0
    );
    assert_eq!(ordinary.holding()[0].kind, InputKind::Arguments(queued));
    assert_eq!(
        ordinary.save(),
        reported.save(),
        "route disagreement E={E} N={N} R={R}"
    );
    assert_eq!(ordinary.hash(), reported.hash());
    assert_eq!(ordinary.world().resource::<Sealed>().0, !N);
    let mut resaved = Sim::load::<Build<E, N, R, S>>(&ordinary.save()).unwrap();
    for sim in [&mut ordinary, &mut reported, &mut resaved] {
        sim.step(2);
        assert_eq!(sim.world().resource::<Seen>().0, !N);
    }
    assert_eq!(ordinary.hash(), reported.hash());
    assert_eq!(ordinary.hash(), resaved.hash());
}
#[test]
fn sealed_and_queued_arguments_agree_across_layouts_and_steps() {
    case::<false, false, false, false>();
    case::<false, true, false, false>();
    case::<true, false, false, false>();
    case::<true, true, false, false>();
    case::<false, false, true, false>();
    case::<false, true, true, false>();
    case::<true, false, true, false>();
    case::<true, true, true, false>();
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "route disagreement")]
fn seeded_shape_only_step_output_is_refused_by_the_loaders() {
    case::<true, true, true, true>();
}
