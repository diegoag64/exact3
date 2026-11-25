//! What a game gives the window's host to start a world: its identity, its args,
//! its seed and the producers that draw it.
use crate::Seed;
use crate::{Consumer, Reader};
use exact_game_asset::Shelf;
use exact_game_core::{Game, Identity};
use exact_game_render_core::Renderer;
use exact_game_session::{NativeProducers, Origin, Session};
use std::path::PathBuf;
use std::sync::Arc;

/// Where a consumer is made: a window's live loop, or a held run, which opens no
/// device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run {
    Live,
    Held,
}

/// What adds the producers that draw pictures from a shelf.
type Add = fn(&mut Renderer, &Shelf);

/// A world of game `G` to start: the game's identity, its args, its seed and the
/// producers that draw it.
pub struct Start<G: Game> {
    identity: Identity,
    args: G::Args,
    seed: u64,
    producers: NativeProducers,
    consumer: Option<fn(Run, Reader) -> Consumer>,
    pictures: Option<(PathBuf, Add)>,
}

impl<G: Game> Clone for Start<G> {
    fn clone(&self) -> Self {
        Start {
            identity: self.identity,
            args: self.args.clone(),
            seed: self.seed,
            producers: self.producers.clone(),
            consumer: self.consumer,
            pictures: self.pictures.clone(),
        }
    }
}

impl<G: Game> Start<G> {
    /// A world of `args` for the game of `identity`: the digests of its logic and
    /// its simulation content (LLP 1183.000 F7), which its saves carry and a load
    /// checks. Its seed is zero and it draws nothing until given producers.
    pub fn new(identity: Identity, args: G::Args) -> Self {
        Start {
            identity,
            args,
            seed: 0,
            producers: Arc::new(|_| {}),
            consumer: None,
            pictures: None,
        }
    }

    /// Draws pictures from files (LLP 1183.006): `baked` is the directory the bake
    /// wrote (`facts`, `catalogue`, `records/<digest>`), and `add` adds the
    /// producers that draw from the shelf, after those `producers` adds. The world
    /// starts from the facts, and shows nothing until every record of `start` has
    /// arrived.
    pub fn pictures(self, baked: impl Into<PathBuf>, add: fn(&mut Renderer, &Shelf)) -> Self {
        let pictures = Some((baked.into(), add));
        Start { pictures, ..self }
    }

    pub fn seed(self, seed: u64) -> Self {
        Start { seed, ..self }
    }

    pub fn producers(self, producers: impl Fn(&mut Renderer) + Send + Sync + 'static) -> Self {
        Start {
            producers: Arc::new(producers),
            ..self
        }
    }

    /// What the world's loop hands what leaves the world each turn, made on the
    /// world's thread by `make`, with its reader. A start with none keeps no
    /// deliveries.
    pub fn consumer(self, make: fn(Run, Reader) -> Consumer) -> Self {
        let consumer = Some(make);
        Start { consumer, ..self }
    }

    pub fn args(&self) -> &G::Args {
        &self.args
    }

    pub(crate) fn parts(&self) -> (Identity, u64, &NativeProducers) {
        (self.identity, self.seed, &self.producers)
    }

    /// Whether the world starts from content it was supplied (its pictures'
    /// facts), which a save it loads names by digest.
    pub(crate) fn supplies(&self) -> bool {
        self.pictures.is_some()
    }

    pub(crate) fn consumes(&self) -> Option<fn(Run, Reader) -> Consumer> {
        self.consumer
    }

    /// A session holding the world; refuses a registration the core refuses, and
    /// with pictures, a file it cannot read or a record the session refuses.
    pub fn session(&self, seed: Option<Seed>) -> Result<Session, String> {
        let mut session = sized(seed);
        if let Some((baked, add)) = &self.pictures {
            crate::shelf::make::<G>(&mut session, self, baked, *add, seed)?;
            return Ok(session);
        }
        session.make(|| {
            Ok(Origin::native::<G>(
                self.identity,
                self.args.clone(),
                self.seed,
                self.producers.clone(),
            ))
        })?;
        Ok(session)
    }
}

/// A session with no world, which knows sizes as a seeded session does.
pub(crate) fn sized(seed: Option<Seed>) -> Session {
    #[cfg_attr(not(debug_assertions), allow(unused_mut))]
    let mut session = Session::new(1, 0);
    #[cfg(debug_assertions)]
    {
        session.seed = seed.and_then(Seed::shared);
    }
    let _ = seed;
    session
}
