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
