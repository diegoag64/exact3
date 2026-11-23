use exact_game_core::*;
use exact_game_drift::{Args, Drift};
#[test]
fn inspection_uses_the_save_reader_and_reports_its_header() {
    let id = Identity {
        logic: 3,
        content: 7,
    };
    let mut sim = Sim::new::<Drift>(Args::default(), 23, id).unwrap();
    sim.step(3);
    let bytes = sim.save();
    let h = Sim::inspect(&bytes).unwrap();
    assert_eq!(h.identity, id);
    assert_eq!(h.tick, Tick(3));
    assert_eq!(h.seed, 23);
    let d = Sim::describe::<Drift>();
    let packed = |shape: &data::Shape| {
        let mut w = data::Writer::new();
        shape.encode(&mut w);
        w.into_bytes()
    };
    assert_eq!(packed(&h.description.arguments), packed(&d.arguments));
    for (saved, current) in h
        .description
        .columns
        .iter()
        .chain(&h.description.resources)
        .zip(d.columns.iter().chain(&d.resources))
    {
        assert_eq!(saved.0, current.0);
        assert_eq!(packed(&saved.1), packed(&current.1));
    }
    assert_eq!(h.description.tick_rate, d.tick_rate);
    assert_eq!(h.arguments, data::encode(&Args::default()));
    for end in 0..bytes.len() {
        assert!(Sim::inspect(&bytes[..end]).is_err());
    }
    let mut suffix = bytes;
    suffix.push(0);
    assert!(Sim::inspect(&suffix).is_err());
}
