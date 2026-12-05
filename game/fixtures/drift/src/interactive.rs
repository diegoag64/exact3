//! Drift as a person plays it, in a page or on a host's surface: its sprites
//! and props in place, a receipt of the last pointer, and the first body moved
//! by held `left` and `right`, stepped by [`tick_pinned`]. One game for every
//! mount, so their saves and hashes agree.
use super::*;

/// The game's identity (LLP 1183.000 F7), which its saves carry and a load checks:
/// the number of its logic, which changes when a change makes an older save mean
/// something else. It reads no simulation content.
pub const IDENTITY: Identity = Identity {
    logic: 0x6472_6966_7401,
    content: 0,
};

/// What a mount gives the game. `panic_at` is read only by a page's probes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
pub struct Args {
    pub bodies: u32,
    pub rest: bool,
    pub panic_at: u64,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            bodies: 64,
            rest: false,
            panic_at: 0,
        }
    }
}

/// Where the last pointer was.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Receipt {
    pub pointer: [i32; 2],
}

components! { resources: [Receipt], }

fn base(args: &Args) -> super::Args {
    super::Args {
        bodies: args.bodies,
        movers: if args.rest { 0 } else { 2 },
        ..super::Args::default()
    }
}

/// What every mount of the game draws with.
pub fn producers(renderer: &mut exact_game_render_core::Renderer) {
    renderer.add(sprites());
    renderer.add(meshes());
}

pub struct Drift;

impl Game for Drift {
    type Args = Args;

    fn registration() -> Registration {
        super::Drift::registration().list(list())
    }

    fn setup(world: &mut World, args: &Args) {
        super::Drift::setup(world, &base(args));
        world.insert_resource(Receipt { pointer: [0, 0] });
        place_picture(world);
    }

    fn tick(world: &mut World, input: &Input, args: &Args) {
        tick_pinned(world, input, &base(args));
        let player = input.player(Player(0));
        for pointer in player.pointers() {
            world.resource_mut::<Receipt>().pointer = pointer.position;
        }
        let direction = i32::from(player.held("right")) - i32::from(player.held("left"));
        if direction != 0 {
            let first = world.query::<&Body>().iter().next().map(|(e, _)| e);
            if let Some(e) = first {
                let position = {
                    let mut body = world.require_mut::<Body>(e);
                    body.position.x += direction as f32 * 0.25;
                    body.position
                };
                *world.require_mut::<Transform>(e) = Transform(at(position));
            }
        }
    }

    fn present(world: &Read, present: &mut Present, settings: &Settings) {
        super::Drift::present(world, present, settings);
    }

    fn view(world: &Read, view: &mut ViewTick) {
        super::Drift::view(world, view);
    }
}
