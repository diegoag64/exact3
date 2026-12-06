//! A development launch's readings (LLP 1183.014 N14): what each frame cost,
//! and with the `readings` feature each tick's cost and the state hash at each
//! tick the launch was asked for. The hashes are kept apart from the ticks'
//! costs, so a named tick's hash outlives the ring of costs that overwrites
//! its tick. A release build compiles none of it.
//!
//! The ticks to hash are asked for in `<files>/<game>.ticks`, indices apart by
//! white space; the readings kept are written to `<files>/<game>.readings`
//! when the product's loop returns, one line a reading.

use crate::hosted::{FrameReading, Readings};
use exact_game_host::Refusal;
use exact_game_hosted::HostedWorld;
use std::path::Path;

/// How many frames' and ticks' readings a launch keeps.
pub const KEPT: usize = 256;

/// How many ticks a launch may ask to hash.
pub const NAMED: usize = 64;

/// How many hashes a launch keeps: one for each tick it may name.
pub const MAX_HASHES: usize = NAMED;

/// The readings of one launch, each kept in a ring allocated once.
pub struct DevelopmentReadings {
    frames: Readings,
    #[cfg(any(feature = "readings", all(test, target_os = "linux")))]
    named: Vec<u64>,
    #[cfg(any(feature = "readings", all(test, target_os = "linux")))]
    ticks: Readings<exact_game_hosted::TickSample>,
    #[cfg(any(feature = "readings", all(test, target_os = "linux")))]
    hashes: Readings<exact_game_hosted::TickSample>,
}

/// What a launch read, oldest first, and how many readings its rings no
/// longer held.
pub struct Report {
    pub frames: Vec<FrameReading>,
    pub frames_overwritten: u64,
    #[cfg(any(feature = "readings", all(test, target_os = "linux")))]
    pub ticks: Vec<exact_game_hosted::TickSample>,
    #[cfg(any(feature = "readings", all(test, target_os = "linux")))]
    pub ticks_overwritten: u64,
    /// The named ticks' samples, oldest first, kept apart from `ticks`.
    #[cfg(any(feature = "readings", all(test, target_os = "linux")))]
    pub hashes: Vec<exact_game_hosted::TickSample>,
    #[cfg(any(feature = "readings", all(test, target_os = "linux")))]
    pub hashes_overwritten: u64,
}

impl DevelopmentReadings {
    /// Readings that hash the state at the `named` ticks. More than [`NAMED`],
    /// or any in a build without the tick observer, is refused.
    pub fn new(named: Vec<u64>) -> Result<Self, Refusal> {
        if named.len() > NAMED {
            return Err(Refusal(format!(
                "{} ticks named; fix: name at most {NAMED}",
                named.len()
            )));
        }
        #[cfg(not(any(feature = "readings", all(test, target_os = "linux"))))]
        if !named.is_empty() {
            return Err(Refusal(
                "ticks named in a build without tick readings; fix: build with the `readings` feature"
                    .into(),
            ));
        }
        Ok(Self {
            frames: Readings::new(KEPT),
            #[cfg(any(feature = "readings", all(test, target_os = "linux")))]
            named,
            #[cfg(any(feature = "readings", all(test, target_os = "linux")))]
            ticks: Readings::new(KEPT),
            #[cfg(any(feature = "readings", all(test, target_os = "linux")))]
            hashes: Readings::new(MAX_HASHES),
        })
    }

    /// The readings `<dir>/<game>.ticks` asks for; with no such file, none named.
    pub fn requested(dir: &Path, game: &str) -> Result<Self, Refusal> {
        let path = dir.join(format!("{game}.ticks"));
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(Refusal(format!("read {} failed: {e}", path.display()))),
        };
        let named = text
            .split_whitespace()
            .map(|index| {
                index.parse().map_err(|_| {
                    Refusal(format!(
                        "{} names the tick {index:?}; fix: write tick indices",
                        path.display()
                    ))
                })
            })
            .collect::<Result<_, _>>()?;
        Self::new(named)
    }

    /// The ring each frame's cost is read into (`Registered::make`).
    pub fn frames(&self) -> Readings {
        self.frames.clone()
    }

    /// Installs the tick observer on a fresh world (`Registered::make`).
    pub fn prepare(&self) -> impl FnOnce(&mut HostedWorld) + 'static {
        #[cfg(any(feature = "readings", all(test, target_os = "linux")))]
        let (ticks, hashes, named) = (self.ticks.clone(), self.hashes.clone(), self.named.clone());
        move |_world| {
            #[cfg(any(feature = "readings", all(test, target_os = "linux")))]
            _world.observe(named, move |sample| {
                if sample.hash.is_some() {
                    hashes.push(sample);
                }
                ticks.push(sample);
            });
        }
    }

    /// What the rings hold now.
    pub fn report(&self) -> Report {
        Report {
            frames: self.frames.kept(),
            frames_overwritten: self.frames.counts().1,
            #[cfg(any(feature = "readings", all(test, target_os = "linux")))]
            ticks: self.ticks.kept(),
            #[cfg(any(feature = "readings", all(test, target_os = "linux")))]
            ticks_overwritten: self.ticks.counts().1,
            #[cfg(any(feature = "readings", all(test, target_os = "linux")))]
            hashes: self.hashes.kept(),
            #[cfg(any(feature = "readings", all(test, target_os = "linux")))]
            hashes_overwritten: self.hashes.counts().1,
        }
    }

    /// Writes the report to `<dir>/<game>.readings`.
    pub fn write(&self, dir: &Path, game: &str) -> Result<(), Refusal> {
        let path = dir.join(format!("{game}.readings"));
        std::fs::write(&path, self.report().text())
            .map_err(|e| Refusal(format!("write {} failed: {e}", path.display())))
    }
}

impl Report {
    /// One line a reading: `frame <index> <frame ns> <through submit ns>
    /// <picture>`, then `tick <index> <ns> <hash or ->`, then `hash <index>
    /// <hash>` for each named tick kept, then a line of what each ring no
    /// longer held.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for f in &self.frames {
            let line = format!(
                "frame {} {} {} {}\n",
                f.index, f.frame_ns, f.through_submit_ns, f.picture
            );
            text.push_str(&line);
        }
        #[allow(unused_mut)]
        let mut overwritten = format!("overwritten frames {}", self.frames_overwritten);
        #[cfg(any(feature = "readings", all(test, target_os = "linux")))]
        {
            for t in &self.ticks {
                let hash = t.hash.map_or("-".into(), |h| format!("{h:016x}"));
                text.push_str(&format!("tick {} {} {hash}\n", t.tick_index, t.duration_ns));
            }
            for t in &self.hashes {
                if let Some(hash) = t.hash {
                    text.push_str(&format!("hash {} {hash:016x}\n", t.tick_index));
                }
            }
            overwritten.push_str(&format!(
                " ticks {} hashes {}",
                self.ticks_overwritten, self.hashes_overwritten
            ));
        }
        text.push_str(&overwritten);
        text.push('\n');
        text
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "readings_tests.rs"]
mod tests;
