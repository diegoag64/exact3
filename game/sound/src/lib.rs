//! What a reader takes becomes a batch for either host's player (LLP 1183.000 F2,
//! F8). The session is the host and delivers; this is one reader of its deliveries,
//! which takes each play once, by key, and drops (counting them) the plays of a
//! history a load replaced before it read them, and counts the deliveries it lost.
//! What `present` declares as continuing starts when its key appears and stops when
//! it goes. Until the output opens a play is dropped, and counted. Opening, a load and
//! an opened checkpoint each begin a new history of the stream, which restates every
//! voice declared then; a load resumes no cue, since a delivered cue is not in a save.
#![forbid(unsafe_code)]
mod encoder;

pub use encoder::Sound;
