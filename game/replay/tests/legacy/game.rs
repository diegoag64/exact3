//! The game the kept legacy capsule (`../fixtures/legacy-input.capsule.hex`) was recorded with.
use exact_game_core::{data, *};

#[derive(Clone, Copy, Data)]
#[data(name = "legacy-input.Seen")]
struct Seen(u64);
components! { resources: [Seen] }
pub struct Legacy;
impl Game for Legacy {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &u32) {
        w.insert_resource(Seen(0));
    }
    fn tick(w: &mut World, input: &Input, args: &u32) {
        let player = input.player(Player(0));
        let mut bytes = data::Writer::new();
        args.encode(&mut bytes);
        player.held("move").encode(&mut bytes);
        player.released("move").encode(&mut bytes);
        player.axis("aim").encode(&mut bytes);
        for pointer in player.pointers() {
            pointer.encode(&mut bytes);
        }
        for message in input.messages() {
            message.encode(&mut bytes);
        }
        let mut hash = data::Hasher::new();
        hash.bytes(bytes.as_bytes());
        let old = w.resource::<Seen>().0;
        w.resource_mut::<Seen>().0 = old.wrapping_add(hash.finish());
    }
}
