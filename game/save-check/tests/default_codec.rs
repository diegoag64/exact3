use exact_game_core::*;

#[derive(Clone, Copy, Data)]
struct NegativeNan(f32);
impl Default for NegativeNan {
    fn default() -> Self {
        Self(f32::from_bits(0xffc0_0000))
    }
}
#[derive(Clone, Copy, Default, Data)]
#[data(name = "default-codec.Args")]
struct Old {
    index: u8,
}
#[derive(Clone, Copy, Default, Data)]
#[data(name = "default-codec.Args")]
struct Current {
    index: u8,
    #[data(default)]
    value: NegativeNan,
}
#[derive(Clone, Copy, Data)]
struct Seen(bool);
components! { resources: [Seen] }
struct Earlier;
impl Game for Earlier {
    type Args = Old;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &Old) {
        w.insert_resource(Seen(false));
    }
    fn tick(_: &mut World, _: &Input, _: &Old) {}
}
struct Build;
impl Game for Build {
    type Args = Current;
    fn registration() -> Registration {
        Earlier::registration()
    }
    fn setup(_: &mut World, _: &Current) {}
    fn tick(w: &mut World, _: &Input, args: &Current) {
        w.resource_mut::<Seen>().0 = args.value.0.is_sign_negative();
    }
}

#[test]
fn synthesized_defaults_agree_on_load_queue_and_resave() {
    let mut old = Sim::new::<Earlier>(Old { index: 1 }, 0, Identity::default()).unwrap();
    old.input(InputEvent {
        at: Tick(2),
        player: Player(0),
        kind: InputKind::Arguments(data::encode(&Old { index: 9 })),
    })
    .unwrap();
    let mut ordinary = Sim::load::<Build>(&old.save()).unwrap();
    let mut reported = Sim::load_reported::<Build>(&old.save()).unwrap().0;
    assert_eq!(ordinary.save(), reported.save());
    let mut resaved = Sim::load::<Build>(&ordinary.save()).unwrap();
    for tick in 0..3 {
        for sim in [&mut ordinary, &mut reported, &mut resaved] {
            sim.step(1);
            assert!(
                !sim.world().resource::<Seen>().0,
                "raw default at tick {tick}"
            );
        }
        assert_eq!(ordinary.hash(), reported.hash());
        assert_eq!(ordinary.hash(), resaved.hash());
    }
}

#[test]
fn a_synthesized_field_default_passes_its_codec() {
    field_default(data::CodecFault::None);
}

fn field_default(fault: data::CodecFault) {
    let mut wire = data::Wire::default();
    Old::shape()
        .evolved(&Current::shape(), 0, &mut wire)
        .unwrap();
    let bytes = data::encode(&Old { index: 1 });
    let mut reader = data::Reader::evolving(&bytes, &wire);
    reader.set_fault(fault);
    let value = Current::decode(&mut reader).unwrap();
    assert!(
        !value.value.0.is_sign_negative(),
        "raw default bypassed its codec"
    );
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "raw default bypassed its codec")]
fn seeded_raw_default_is_refused() {
    field_default(data::CodecFault::RawDefault);
}
