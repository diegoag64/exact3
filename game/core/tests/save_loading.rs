use exact_game_core::{
    data::{Reader, Shape},
    *,
};
use std::{any::Any, ops::Range};

#[derive(Clone, Copy, Data)]
struct Saved(u8);
#[derive(Clone, Copy, Data)]
struct ContentRow(u8);
components! { resources: [Saved, ContentRow] }

#[derive(Clone)]
struct Counter(&'static str, u64);
impl Capability for Counter {
    fn name(&self) -> &'static str {
        self.0
    }
    fn checkpoint(&self) -> Box<dyn Any> {
        Box::new(self.1)
    }
    fn restore(&mut self, value: &dyn Any) {
        self.1 = *value.downcast_ref().unwrap();
    }
    fn save(&self, w: &mut data::Writer) {
        w.u64(self.1);
    }
    fn load(&mut self, r: &mut Reader) -> Result<(), data::DecodeError> {
        self.1 = r.u64()?;
        Ok(())
    }
    fn checkpoint_cost(&self) -> Cost {
        Cost::Bytes(8)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
struct Build<const REVERSE: bool>;
impl<const R: bool> Game for Build<R> {
    type Args = ();
    fn registration() -> Registration {
        let a: fn(engine::EngineKey) -> Box<dyn Capability> = |_| Box::new(Counter("a", 1));
        let b: fn(engine::EngineKey) -> Box<dyn Capability> = |_| Box::new(Counter("b", 2));
        let [first, second] = if R { [b, a] } else { [a, b] };
        Registration::new()
            .list(list())
            .computed::<ContentRow, ()>(|_| ContentRow(7))
            .capability(None, first)
            .capability(None, second)
    }
    fn setup(world: &mut World, _: &()) {
        world.insert_resource(Saved(3));
        world.spawn(Transform(math::Pose::IDENTITY));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
fn made() -> Sim {
    Sim::new::<Build<false>>((), 0, Identity::default()).unwrap()
}

// Returns every length-prefixed state section, including each named capability.
fn sections(bytes: &[u8]) -> Vec<Range<usize>> {
    let r = &mut Reader::new(bytes);
    r.take(40).unwrap();
    Shape::decode(r).unwrap();
    let mut entries = 0;
    let mut content = false;
    for _ in 0..2 {
        let count = r.count().unwrap();
        entries += count;
        for _ in 0..count {
            r.u64().unwrap();
            if r.u8().unwrap() == 0 {
                Shape::decode(r).unwrap();
            } else {
                content = true;
                r.u64().unwrap();
            }
        }
    }
    r.take(16).unwrap();
    let mut out = vec![];
    for _ in 0..entries + 5 + usize::from(content) {
        let at = r.position();
        r.bytes().unwrap();
        out.push(at..r.position());
    }
    r.u64().unwrap();
    for _ in 0..r.count().unwrap() {
        r.str().unwrap();
        let at = r.position();
        r.bytes().unwrap();
        out.push(at..r.position());
    }
    r.finish().unwrap();
    out
}
fn replace_section(save: &[u8], section: Range<usize>, value: &[u8]) -> Vec<u8> {
    let mut out = save.to_vec();
    out.splice(
        section,
        [(value.len() as u32).to_le_bytes().as_slice(), value].concat(),
    );
    out
}
fn both_refuse(bytes: &[u8]) {
    for error in [
        Sim::load::<Build<false>>(bytes).err(),
        Sim::load_reported::<Build<false>>(bytes).err(),
    ] {
        assert!(error.is_some(), "malformed save was installed");
    }
}
#[test]
fn capability_state_is_ordered_by_name() {
    let sim = made();
    let reversed = Sim::new::<Build<true>>((), 0, Identity::default()).unwrap();
    assert_eq!(sim.hash(), reversed.hash());
    assert_eq!(sim.save(), reversed.save());
    for loaded in [
        Sim::load::<Build<true>>(&sim.save()).unwrap(),
        Sim::load_reported::<Build<true>>(&sim.save()).unwrap().0,
    ] {
        assert_eq!(loaded.hash(), sim.hash());
    }
}
#[test]
fn every_section_refuses_a_suffix() {
    let save = made().save();
    for (index, section) in sections(&save).into_iter().enumerate() {
        let mut value = save[section.start + 4..section.end].to_vec();
        value.push(0xff);
        let changed = replace_section(&save, section, &value);
        assert!(
            Sim::load::<Build<false>>(&changed).is_err(),
            "ordinary section {index}"
        );
        assert!(
            Sim::load_reported::<Build<false>>(&changed).is_err(),
            "reported section {index}"
        );
    }
}
fn with_queue(save: &[u8], events: Vec<InputEvent>) -> Vec<u8> {
    let mut w = data::Writer::new();
    w.u32(0); // held players
    events.encode(&mut w);
    w.u32(0); // buffered presses
    w.u32(0); // contacts
    let ss = sections(save);
    let input = ss[ss.len() - 5].clone();
    replace_section(save, input, w.as_bytes())
}
fn press(at: u64, name: String) -> InputEvent {
    InputEvent {
        at: Tick(at),
        player: Player(0),
        kind: InputKind::Pressed(name),
    }
}
#[test]
fn pending_events_cannot_name_already_run_ticks() {
    let mut sim = made();
    sim.step(1);
    both_refuse(&with_queue(&sim.save(), vec![press(0, "tap".into())]));
}
#[test]
fn pending_events_cannot_run_out_of_order() {
    both_refuse(&with_queue(
        &made().save(),
        vec![press(2, "tap".into()), press(1, "tap".into())],
    ));
}
#[test]
fn pending_events_cannot_exceed_the_live_door_limit() {
    both_refuse(&with_queue(
        &made().save(),
        (0..257).map(|i| press(0, i.to_string())).collect(),
    ));
}

struct Continued;
impl Game for Continued {
    type Args = ();
    fn registration() -> Registration {
        Build::<false>::registration().continues(
            Identity {
                logic: 1,
                content: 0,
            },
            Identity::default(),
            vec![],
        )
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
#[test]
fn migrated_and_inspected_pending_input_passes_the_same_gate() {
    let mut sim = made();
    sim.step(1);
    for queue in [
        vec![press(0, "tap".into())],
        vec![press(2, "tap".into()), press(1, "tap".into())],
        (0..257).map(|i| press(1, i.to_string())).collect(),
    ] {
        let save = with_queue(&sim.save(), queue);
        assert!(matches!(
            Sim::load::<Continued>(&save),
            Err(LoadError::Decode(data::DecodeError::Invalid { .. }))
        ));
        assert!(matches!(
            Sim::load_reported::<Continued>(&save),
            Err(LoadError::Decode(data::DecodeError::Invalid { .. }))
        ));
        assert!(Sim::inspect(&save).is_err());
    }
}
#[derive(Clone, Copy, Default, Data)]
struct Arg {
    value: u8,
}
struct Shaped;
impl Game for Shaped {
    type Args = Arg;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .computed::<ContentRow, Arg>(|args| ContentRow(args.value))
    }
    fn setup(_: &mut World, _: &Arg) {}
    fn tick(_: &mut World, _: &Input, _: &Arg) {}
}
#[test]
fn duplicate_saved_argument_tags_are_refused_by_both_loads() {
    let mut sim = Sim::new::<Shaped>(Arg { value: 1 }, 0, Identity::default()).unwrap();
    sim.set_args(Arg { value: 2 });
    let save = sim.save();
    let mut shape = Arg::shape();
    let Shape::Record(record) = &mut shape else {
        unreachable!()
    };
    record.fields.push(record.fields[0].clone());
    let mut w = data::Writer::new();
    shape.encode(&mut w);
    let mut r = Reader::new(&save);
    r.take(40).unwrap();
    Shape::decode(&mut r).unwrap();
    let shape_end = r.position();
    let argument = sections(&save)[0].clone();
    let save = replace_section(&save, argument, &[1, 2]);
    let mut changed = save;
    changed.splice(40..shape_end, w.into_bytes());
    for error in [
        Sim::load::<Shaped>(&changed).err(),
        Sim::load_reported::<Shaped>(&changed).err(),
    ] {
        assert!(matches!(
            error,
            Some(LoadError::Decode(data::DecodeError::Invalid { .. }))
        ));
    }
}
#[test]
fn an_earlier_capability_registration_order_still_loads() {
    let sim = made();
    let save = sim.save();
    let ss = sections(&save);
    let split = ss[ss.len() - 1].start - 5; // the name's length and one-byte name
    let start = ss[ss.len() - 2].start - 5;
    let mut old = save[..start].to_vec();
    old.extend_from_slice(&save[split..]);
    old.extend_from_slice(&save[start..split]);
    for loaded in [
        Sim::load::<Build<false>>(&old).unwrap(),
        Sim::load_reported::<Build<true>>(&old).unwrap().0,
    ] {
        assert_eq!(loaded.hash(), sim.hash());
        assert_eq!(loaded.save(), save);
    }
}

#[test]
fn repeated_capability_sections_are_refused() {
    let mut save = made().save();
    let ss = sections(&save);
    let start = ss[ss.len() - 2].start - 5;
    let end = ss[ss.len() - 1].start - 5;
    let duplicate = save[start..end].to_vec();
    save[start - 4..start].copy_from_slice(&3u32.to_le_bytes());
    save.extend_from_slice(&duplicate);
    for error in [
        Sim::load::<Build<false>>(&save).err(),
        Sim::load_reported::<Build<false>>(&save).err(),
    ] {
        assert!(matches!(error, Some(LoadError::DuplicateCapability { name }) if name == "a"));
    }
}

#[test]
fn held_moves_refuse_past_ticks_and_other_input_kinds() {
    let mut sim = made();
    sim.step(1);
    let moved = |at, phase| InputEvent {
        at: Tick(at),
        player: Player(0),
        kind: InputKind::Pointer(Pointer {
            position: [0, 0],
            view_size: [64, 64],
            view: 0,
            phase,
            ray: None,
        }),
    };
    for held in [
        moved(0, PointerPhase::Move),
        moved(1, PointerPhase::Down),
        press(1, "tap".into()),
    ] {
        *sim.held_moves() = vec![held];
        let save = sim.save();
        both_refuse(&save);
        assert!(Sim::load::<Continued>(&save).is_err());
        assert!(Sim::load_reported::<Continued>(&save).is_err());
        assert!(Sim::inspect(&save).is_err());
    }
    *sim.held_moves() = vec![moved(1, PointerPhase::Move)];
    assert_eq!(
        Sim::load::<Build<false>>(&sim.save()).unwrap().save(),
        sim.save()
    );
}
