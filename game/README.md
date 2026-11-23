# The game engine

An optional engine for games, in its own workspace: a deterministic fixed tick over
storage that makes a rollback, a fork and a save cheap (LLP 1183). An app without a
game links none of it.

A game is components in a list, and four functions called in the order written:

```rust
use exact_game_core::math::Vec2;
use exact_game_core::*;

/// Saved: written by `tick`, in every save and every hash.
#[derive(Clone, Copy, PartialEq, Data)]
pub struct Body {
    pub position: Vec2,
    pub velocity: Vec2,
}

/// A look: written only by `present`, never saved and never seen by a tick.
#[derive(Clone, PartialEq)]
pub struct Tint(pub [f32; 3]);

components! {
    saved: [Body],
    looks: [Tint],
}

pub struct Fall;

impl Game for Fall {
    type Args = ();

    fn registration() -> Registration {
        Registration::new().list(list())
    }

    fn setup(w: &mut World, _: &()) {
        w.spawn(Body { position: Vec2::new(0.0, 10.0), velocity: Vec2::ZERO });
    }

    fn tick(w: &mut World, input: &Input, _: &()) {
        let lift = if input.player(Player(0)).held("lift") { 20.0 } else { 0.0 };
        for (_, mut body) in w.query::<&mut Body>().iter() {
            let velocity = body.velocity + Vec2::new(0.0, lift - 9.8) * w.dt();
            *body = Body { position: body.position + velocity * w.dt(), velocity };
        }
    }

    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Body>(w, |_, body, out| {
            out.look(Tint([1.0, body.position.y / 10.0, 0.0]));
        });
    }
}

// A simulation runs it with no host: stepped, presented, saved and loaded.
let mut sim = Sim::new::<Fall>((), 7, Identity::default()).unwrap();
sim.step(30);
assert_eq!(sim.present(&Settings::default()).scopes_rerun, 1);

let mut loaded = Sim::load::<Fall>(&sim.save()).unwrap();
sim.step(30);
loaded.step(30);
assert_eq!(sim.hash(), loaded.hash());
```

`fixtures/drift` is the game the acceptance check runs (`core/tests/slice.rs`).
`AGENTS.md` lists the crates, the commands and the determinism rules.
