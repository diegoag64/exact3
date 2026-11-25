use exact_game_core::{
    data::{migrate, Reader, Seq, Shape},
    *,
};
const OLD: Identity = Identity {
    logic: 61,
    content: 1,
};
const NOW: Identity = Identity {
    logic: 62,
    content: 1,
};
struct Build;
impl Game for Build {
    type Args = Seq<(), 4>;
    fn registration() -> Registration {
        Registration::new().continues(NOW, OLD, vec![migrate::<Seq<(), 4>, Seq<(), 4>>(Some)])
    }
    fn setup(_: &mut World, _: &Self::Args) {}
    fn tick(_: &mut World, _: &Input, _: &Self::Args) {}
}
#[test]
fn a_malformed_save_reaches_the_bounded_argument_decoder() {
    let mut save = Sim::new::<Build>(Default::default(), 0, OLD)
        .unwrap()
        .save();
    let mut r = Reader::new(&save);
    r.take(12 + 16 + 12).unwrap();
    Shape::decode(&mut r).unwrap();
    for _ in 0..2 {
        for _ in 0..r.count().unwrap() {
            r.u64().unwrap();
            assert_eq!(r.u8().unwrap(), 0);
            Shape::decode(&mut r).unwrap();
        }
    }
    r.take(16).unwrap();
    let at = r.position() + 4;
    save[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    for error in [
        Sim::load::<Build>(&save).err(),
        Sim::load_reported::<Build>(&save).err(),
    ] {
        assert!(matches!(
            error,
            Some(LoadError::Decode(data::DecodeError::TooLong {
                capacity: 4,
                ..
            }))
        ));
    }
}
