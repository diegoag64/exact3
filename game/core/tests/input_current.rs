use exact_game_core::*;
use std::panic::{catch_unwind, AssertUnwindSafe};

#[derive(Clone, Copy, Default, Data)]
struct Fields {
    paused: bool,
    allow: bool,
}
#[derive(Clone, Default)]
struct Canonical(Fields);
impl data::Data for Canonical {
    fn encode(&self, w: &mut data::Writer) {
        self.0.encode(w);
    }
    fn decode(r: &mut data::Reader) -> Result<Self, data::DecodeError> {
        let mut fields = Fields::decode(r)?;
        fields.paused &= fields.allow;
        Ok(Self(fields))
    }
    fn shape() -> data::Shape {
        Fields::shape()
    }
}
struct Normalized;
impl Game for Normalized {
    type Args = Canonical;
    fn registration() -> Registration {
        Registration::new().pause("paused")
    }
    fn setup(_: &mut World, _: &Canonical) {}
    fn tick(_: &mut World, _: &Input, args: &Canonical) {
        assert!(
            args.0.allow || !args.0.paused,
            "tick read unnormalized arguments"
        );
    }
}
fn check_decoded_pause(seed: bool) {
    let mut s = Sim::new::<Normalized>(Canonical::default(), 0, Identity::default()).unwrap();
    #[cfg(debug_assertions)]
    if seed {
        s.inject(Fault::KeepGivenArguments);
    }
    #[cfg(not(debug_assertions))]
    let _ = seed;
    let _recording = s.record_inputs();
    s.set_args(Canonical(Fields {
        paused: true,
        allow: false,
    }));
    assert!(
        !s.is_paused(),
        "pause read the encoded value instead of the decoded arguments"
    );
    let queued = s.inputs_queued(0).unwrap();
    assert_eq!(queued.len(), 1, "arguments bypassed the input trace");
    assert_eq!(queued[0].1.kind, InputKind::Arguments(vec![1, 0]));
    s.step(1);
    assert_eq!(s.tick(), Tick(1));
    s.set_args(Canonical(Fields {
        paused: true,
        allow: true,
    }));
    assert!(s.is_paused());
    let hash = s.hash();
    for _ in 0..300 {
        s.advance(8, &Settings::default());
    }
    assert_eq!((s.tick(), s.hash()), (Tick(1), hash));
    let mut loaded = Sim::load::<Normalized>(&s.save()).unwrap();
    let mut opened = s.checkpoint().open();
    for sim in [&mut loaded, &mut opened] {
        assert!(sim.is_paused());
        sim.set_args(Canonical(Fields {
            paused: true,
            allow: false,
        }));
        assert!(!sim.is_paused());
        sim.step(1);
    }
    assert_eq!(loaded.hash(), opened.hash());
}
#[test]
fn declared_pause_reads_decoded_arguments_and_preserves_queued_bytes() {
    check_decoded_pause(false);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_given_arguments_bypass_is_refused() {
    assert!(catch_unwind(AssertUnwindSafe(|| check_decoded_pause(true))).is_err());
}

#[test]
fn new_input_calls_refuse_a_poisoned_simulation() {
    let mut s = Sim::new::<Normalized>(Canonical::default(), 0, Identity::default()).unwrap();
    assert!(catch_unwind(AssertUnwindSafe(|| s.edit(|_| panic!("edit stopped")))).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| s.is_paused())).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| s.send("inbound", 1u8))).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| s.set_args(Canonical::default()))).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| s.inputs_queued(0))).is_err());
    #[cfg(debug_assertions)]
    {
        assert!(catch_unwind(AssertUnwindSafe(|| s.input_work())).is_err());
        assert!(catch_unwind(AssertUnwindSafe(
            || s.inject_input_fault(InputFault::DuplicatePresent)
        ))
        .is_err());
    }
}

#[test]
fn initial_arguments_are_decoded_before_setup_and_tick() {
    for supplied in [false, true] {
        let args = Canonical(Fields {
            paused: true,
            allow: false,
        });
        let mut sim = if supplied {
            Sim::new_with::<Normalized>(args, 0, Identity::default(), &Content::default(), &[])
        } else {
            Sim::new::<Normalized>(args, 0, Identity::default())
        }
        .unwrap();
        assert!(!sim.is_paused());
        let mut loaded = Sim::load::<Normalized>(&sim.save()).unwrap();
        sim.step(1);
        loaded.step(1);
        assert_eq!(sim.hash(), loaded.hash());
    }
}

#[test]
fn queued_argument_bytes_survive_load_report_checkpoint_and_fork() {
    let mut sim = Sim::new::<Normalized>(Canonical::default(), 0, Identity::default()).unwrap();
    sim.set_args(Canonical(Fields {
        paused: true,
        allow: false,
    }));
    let saved = sim.save();
    let hash = sim.hash();
    let mut siblings = [
        Sim::load::<Normalized>(&saved).unwrap(),
        Sim::load_reported::<Normalized>(&saved).unwrap().0,
        sim.checkpoint().open(),
        sim.fork(ForkBudget {
            ticks: 1,
            bytes: u64::MAX,
        })
        .unwrap(),
    ];
    for sibling in &mut siblings {
        assert_eq!(sibling.save(), saved);
        assert_eq!(sibling.hash(), hash);
        sibling.step(1);
    }
    sim.step(1);
    for sibling in &siblings {
        assert_eq!(sibling.hash(), sim.hash());
    }
}

#[derive(Clone, Copy, Default, Data)]
#[data(name = "Fields")]
struct Added {
    #[data(tag = 1)]
    allow: bool,
    #[data(tag = 0)]
    paused: bool,
    #[data(tag = 2, default)]
    marker: u8,
}
#[derive(Clone, Default)]
struct AddedCanonical(Added);
impl data::Data for AddedCanonical {
    fn encode(&self, w: &mut data::Writer) {
        self.0.encode(w);
    }
    fn decode(r: &mut data::Reader) -> Result<Self, data::DecodeError> {
        let mut value = Added::decode(r)?;
        value.paused &= value.allow;
        Ok(Self(value))
    }
    fn shape() -> data::Shape {
        Added::shape()
    }
}
struct Evolved;
impl Game for Evolved {
    type Args = AddedCanonical;
    fn registration() -> Registration {
        Registration::new().pause("paused")
    }
    fn setup(_: &mut World, _: &AddedCanonical) {}
    fn tick(_: &mut World, _: &Input, _: &AddedCanonical) {}
}
#[test]
fn evolving_queued_arguments_uses_the_arguments_codec() {
    let mut old = Sim::new::<Normalized>(Canonical::default(), 0, Identity::default()).unwrap();
    old.set_args(Canonical(Fields {
        paused: true,
        allow: false,
    }));
    let plain = Sim::load::<Evolved>(&old.save()).unwrap();
    let reported = Sim::load_reported::<Evolved>(&old.save()).unwrap().0;
    assert_eq!(plain.hash(), reported.hash());
    assert_eq!(plain.save(), reported.save());
    let mut wire = data::Wire::default();
    Canonical::shape()
        .evolved(&AddedCanonical::shape(), 0, &mut wire)
        .unwrap();
    let decoded = AddedCanonical::decode(&mut data::Reader::evolving(&[1, 0], &wire)).unwrap();
    assert_eq!(data::encode(&decoded), vec![0, 0, 0]);
    check_evolved_bytes(&plain.holding()[0].kind, &decoded);
    assert_eq!(
        Sim::load::<Evolved>(&plain.save()).unwrap().save(),
        plain.save()
    );
}

fn check_evolved_bytes(actual: &InputKind, decoded: &AddedCanonical) {
    assert_eq!(*actual, InputKind::Arguments(data::encode(decoded)));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_shape_only_queued_conversion_is_refused() {
    let mut bytes = data::Writer::new();
    Canonical::shape()
        .convert(
            &AddedCanonical::shape(),
            &mut data::Reader::new(&[1, 0]),
            &[],
            &mut data::Bytes::Write(&mut bytes),
            &mut Vec::new(),
        )
        .unwrap();
    assert!(catch_unwind(AssertUnwindSafe(|| {
        check_evolved_bytes(
            &InputKind::Arguments(bytes.into_bytes()),
            &AddedCanonical::default(),
        );
    }))
    .is_err());
}

struct Continued;
impl Game for Continued {
    type Args = Canonical;
    fn registration() -> Registration {
        Registration::new().continues(
            Identity {
                logic: 1,
                content: 0,
            },
            Identity::default(),
            vec![data::migrate::<Fields, Fields>(|_| {
                Some(Fields {
                    paused: true,
                    allow: false,
                })
            })],
        )
    }
    fn setup(_: &mut World, _: &Canonical) {}
    fn tick(_: &mut World, _: &Input, _: &Canonical) {}
}

#[test]
fn a_named_argument_step_keeps_its_output_bytes() {
    let mut old = Sim::new::<Normalized>(Canonical::default(), 0, Identity::default()).unwrap();
    old.set_args(Canonical::default());
    let plain = Sim::load::<Continued>(&old.save()).unwrap();
    let reported = Sim::load_reported::<Continued>(&old.save()).unwrap().0;
    assert_eq!(plain.holding()[0].kind, InputKind::Arguments(vec![1, 0]));
    assert_eq!(plain.hash(), reported.hash());
    assert_eq!(plain.save(), reported.save());
}
