//! A native session with the page's facts, look part, art arrival and attachment.
use exact_game_core::{data, Component, LookPart, ViewId};
use exact_game_plant_life::{art, host, Args, Drawn, IDENTITY, SEED};
use exact_game_session::{Arrives, Origin, Session};

pub fn start(read: impl Fn(&str) -> Vec<u8>, looks: Option<&[u8]>, size: [f32; 3]) -> Session {
    // A page makes the world from its facts, then its arguments and seed (`web/assets.mjs`).
    let mut content = data::Writer::new();
    content.u32(1);
    content.u64(<exact_game_asset::Facts as Component>::ID);
    content.bytes(&read("facts"));
    content.raw(&data::encode(&Args::default()));
    let mut s = Session::new(1, 1);
    if let Some(bytes) = looks {
        let look_part = LookPart::decode(bytes).expect("a look part");
        s.install_look_part::<exact_game_plant_life::tuning::Tuning>(
            exact_game_core::authoring::describe::<Drawn, exact_game_plant_life::tuning::Tuning>()
                .expect("the finalized description")
                .digest(),
            &look_part,
        )
        .expect("the look rows are installed before the garden");
    }
    s.make(|| {
        Ok(Origin::supplied::<Drawn>(
            IDENTITY,
            content.into_bytes(),
            SEED,
            host::producers,
        ))
    })
    .expect("the garden is made");
    s.shelve_with(read("catalogue"), art::add_to)
        .expect("the art is shelved");
    let wanted = s.arrives(|m: &mut art::Models| m.wanted()).unwrap();
    for digest in wanted {
        let record = read(&format!("records/{digest:016x}"));
        s.arrives(|m: &mut art::Models| m.record(digest, record))
            .unwrap()
            .expect("a baked record is taken");
    }
    s.attach(ViewId(0), [size[0], size[1]], size[2])
        .expect("the view is attached");
    while !s.arrived() {
        s.advance(0).expect("a step of arrival");
        s.upload().expect("its upload");
    }
    s
}
