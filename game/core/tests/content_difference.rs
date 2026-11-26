//! Sealed content arguments remain visible even when live arguments agree.
use exact_game_core::data::encode;
use exact_game_core::*;

#[derive(Clone, Copy, Default, Data)]
struct Args {
    start: u32,
}
#[derive(Clone, Copy, Data)]
struct ContentValue(u32);
components! { resources: [ContentValue] }
struct Scene<const MODE: u8>;
impl<const MODE: u8> Game for Scene<MODE> {
    type Args = Args;
    fn registration() -> Registration {
        let r = Registration::new().list(list());
        match MODE {
            1 => r.computed::<ContentValue, Args>(|_| ContentValue(7)),
            2 => r.supplied::<ContentValue>(|value, _| Ok(value)),
            _ => r,
        }
    }
    fn setup(w: &mut World, _: &Args) {
        if MODE == 0 {
            w.insert_resource(ContentValue(7));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Args) {}
}
fn start<const MODE: u8>(value: u32) -> Sim {
    let source = Content::default();
    let digest = source.add(encode(&ContentValue(7)));
    let starting = if MODE == 2 {
        vec![(ContentValue::ID, digest)]
    } else {
        vec![]
    };
    let mut sim = Sim::new_with::<Scene<MODE>>(
        Args { start: value },
        1,
        Identity::default(),
        &source,
        &starting,
    )
    .unwrap();
    sim.set_args(Args { start: 0 });
    sim.step(1);
    sim
}
fn receipt(found: Option<Difference>) -> Result<(), String> {
    let found = found.ok_or("sealed arguments compare equal")?;
    if found.section != Section::ContentArguments
        || found.field != [0]
        || found.a != "1"
        || found.b != "2"
    {
        return Err(format!("wrong sealed argument field or values: {found:?}"));
    }
    Ok(())
}
fn comparisons<const MODE: u8>() -> Result<(), String> {
    let (mut a, mut b) = (start::<MODE>(1), start::<MODE>(2));
    assert_eq!(
        a.hash(),
        b.hash(),
        "sealed arguments are outside the world hash"
    );
    assert_ne!(a.save(), b.save());
    receipt(first_difference(&a.save(), &b.save()).unwrap())?;
    let shallow = first_difference_shallow(&a.save(), &b.save())
        .unwrap()
        .unwrap();
    assert_eq!(shallow.section, Section::ContentArguments);
    receipt(a.first_difference(&b).unwrap())?;
    receipt(a.first_difference_except(&b, &[]).unwrap())?;
    let (opened_a, opened_b) = (a.checkpoint().open(), b.checkpoint().open());
    receipt(opened_a.first_difference(&opened_b).unwrap())?;
    let budget = ForkBudget { ticks: 1, bytes: 0 };
    receipt(
        a.fork(budget)
            .unwrap()
            .first_difference(&b.fork(budget).unwrap())
            .unwrap(),
    )?;
    let (loaded_a, loaded_b) = if MODE == 2 {
        let source = Content::default();
        source.add(encode(&ContentValue(7)));
        (
            Sim::load_with::<Scene<MODE>>(&a.save(), &source).unwrap(),
            Sim::load_with::<Scene<MODE>>(&b.save(), &source).unwrap(),
        )
    } else {
        (
            Sim::load::<Scene<MODE>>(&a.save()).unwrap(),
            Sim::load::<Scene<MODE>>(&b.save()).unwrap(),
        )
    };
    receipt(loaded_a.first_difference(&loaded_b).unwrap())?;
    assert_eq!(a.first_difference(&loaded_a).unwrap(), None);
    assert_eq!(b.first_difference(&loaded_b).unwrap(), None);
    Ok(())
}
#[test]
fn computed_content_keeps_its_starting_argument_difference() {
    comparisons::<1>().unwrap();
}
#[test]
fn supplied_content_keeps_its_starting_argument_difference() {
    comparisons::<2>().unwrap();
}
#[test]
fn ordinary_resources_have_no_sealed_argument_section() {
    let (a, b) = (start::<0>(1), start::<0>(2));
    assert_eq!(a.save(), b.save());
    assert_eq!(a.first_difference(&b).unwrap(), None);
}

#[test]
fn live_arguments_precede_sealed_arguments() {
    let (mut a, mut b) = (start::<1>(1), start::<1>(2));
    a.set_args(Args { start: 3 });
    b.set_args(Args { start: 4 });
    a.step(1);
    b.step(1);
    let found = a.first_difference(&b).unwrap().unwrap();
    assert_eq!(found.section, Section::Arguments);
    assert_eq!((found.a.as_str(), found.b.as_str()), ("3", "4"));
}
