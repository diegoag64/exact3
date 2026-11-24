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

#[test]
fn a_saves_identity_is_read_alone_and_refused_as_the_reader_refuses() {
    let id = Identity {
        logic: 0x1d,
        content: 0x2e,
    };
    let mut sim = Sim::new::<Drift>(Args::default(), 23, id).unwrap();
    sim.step(3);
    let bytes = sim.save();
    assert_eq!(Sim::identity_of(&bytes).unwrap(), id);
    // The identity is the magic, the version and two digests: past them nothing is read.
    let head = 8 + 4 + 16;
    for end in 0..head {
        assert!(Sim::identity_of(&bytes[..end]).is_err(), "{end} bytes");
    }
    assert_eq!(Sim::identity_of(&bytes[..head]).unwrap(), id);
    let mut other = bytes.clone();
    other[0] ^= 1;
    assert!(matches!(Sim::identity_of(&other), Err(LoadError::NotASave)));
    let mut version = bytes;
    version[8..12].copy_from_slice(&99u32.to_le_bytes());
    assert!(matches!(
        Sim::identity_of(&version),
        Err(LoadError::Version { saved: 99 })
    ));
}
