//! Pictures from files arriving (LLP 1183.006 B7, B8). A session given a catalogue
//! ([`Session::shelve`]) runs no tick, presents nothing and refuses a frame until
//! every record of `start` has arrived and the device holds its rows: each
//! `advance` or `live` meanwhile writes one bounded step of rows into the
//! producers, and the host submits [`Session::upload`] after it, which writes rows
//! to the device and draws nothing. Then the world presents at the tick it was made
//! at, with every picture there, and its clock starts. A rebuilt device is written
//! the same way: the session arrives again until the device that will present
//! holds every row. Shelving installs [`step`] as a plain function: a session
//! given no catalogue links none of it.

#[cfg(not(target_arch = "wasm32"))]
use crate::panicked;
use crate::{refusal, Refusal, Session};
use exact_game_asset::{Arrival, Missed, Shelf};
use exact_game_core::View;
use exact_game_render_core::Renderer;
use exact_gpu_device::Frame;
use std::any::Any;
#[cfg(not(target_arch = "wasm32"))]
use std::panic::{catch_unwind, AssertUnwindSafe};

/// The bytes a step writes unless the session is given another bound: the
/// renderer's own bound a frame.
pub const BOUND: u32 = 1 << 20;

/// One step of an arrival into the producers that draw it (`exact_game_2d::arrive`).
pub type Arrive = fn(&mut Renderer, &mut Arrival) -> Result<bool, Missed>;

struct Arriving {
    arrival: Arrival,
    arrive: Arrive,
    /// Every row of `start` is in the producers.
    written: bool,
}

fn missed((why, handle): Missed) -> Refusal {
    refusal::asset(handle, why.code(), why.fix())
}

fn arriving(s: &mut Session) -> Result<&mut Arriving, Refusal> {
    let a = s
        .arrive
        .as_mut()
        .and_then(|a| a.1.downcast_mut::<Arriving>());
    a.ok_or_else(refusal::unshelved)
}

/// A step of arrival, which stops the clock: rows into the producers until every
/// one is there, then nothing until the device holds them; then the world
/// presents and the clock starts.
pub(crate) fn step(s: &mut Session) -> Result<(), Refusal> {
    let copied = s.seeded(crate::Seed::OpensAtCopy);
    let renderer = s.renderer.as_mut().expect("shelved with a world");
    let a = s
        .arrive
        .as_mut()
        .and_then(|a| a.1.downcast_mut::<Arriving>());
    let a = a.expect("arriving while shelved");
    if !a.written {
        a.written = (a.arrive)(renderer, &mut a.arrival).map_err(missed)?;
        stated(renderer, &s.views, s.seed)?;
    }
    s.clock.stop();
    if a.written && (!renderer.writing() || copied) {
        (s.arriving, s.nudged) = (false, true);
        s.sync(0);
    }
    Ok(())
}

impl Session {
    /// Shelves the catalogue of a world's pictures (`make` first): `add` adds the
    /// producers that draw them from the shelf, and `arrive` writes a step of
    /// records into them. Refused: a catalogue the reader refuses, by its code.
    #[inline]
    pub fn shelve(
        &mut self,
        catalogue: Vec<u8>,
        add: fn(&mut Renderer, &Shelf),
        arrive: Arrive,
    ) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            let shelf = Shelf::default();
            let arrival = Arrival::begin(&shelf, catalogue, BOUND);
            #[cfg_attr(not(debug_assertions), allow(unused_mut))]
            let mut arrival = arrival.map_err(|why| refusal::catalogue(why.code(), why.fix()))?;
            let renderer = s.renderer.as_mut().expect("checked ready");
            #[cfg(debug_assertions)]
            {
                use exact_game_asset::record::ReadSeed;
                use exact_game_render_core::RenderFault;
                if s.seed == Some(crate::Seed::DigestUnchecked) {
                    arrival.seed(ReadSeed::DigestUnchecked);
                }
                if s.seed == Some(crate::Seed::ChecksEachStep) {
                    arrival.seed(ReadSeed::CheckedEachStep);
                }
                if s.seed == Some(crate::Seed::LayersNotReplayed) {
                    renderer.inject(RenderFault::RebuildAsksNobody);
                }
            }
            add(renderer, &shelf);
            stated(renderer, &s.views, s.seed)?;
            let written = false;
            let arriving = Arriving {
                arrival,
                arrive,
                written,
            };
            s.arrive = Some((step, Box::new(arriving) as Box<dyn Any>));
            s.arriving = true;
            Ok(())
        })
    }

    /// The digests of the records `start` still waits for, in the order they are
    /// written; none once it has arrived.
    pub fn wanted(&mut self) -> Vec<u64> {
        let a = arriving(self).ok();
        a.map_or(vec![], |a| a.arrival.wanted().collect())
    }

    /// Gives the record fetched by `digest`, and wakes the session. Refused: bytes
    /// that do not hash to it, that the reader refuses, or that are not the picture
    /// its catalogue row places, naming the handle and the code.
    #[inline]
    pub fn record(&mut self, digest: u64, bytes: Vec<u8>) -> Result<(), Refusal> {
        call!(self, |s| {
            arriving(s)?.arrival.record(digest, bytes).map_err(missed)?;
            s.nudged = true;
            Ok(())
        })
    }

    /// The refusal of a host that could not fetch a record: it names the first
    /// handle whose record has not come.
    pub fn absent(&mut self) -> Refusal {
        match arriving(self).map(|a| a.arrival.missing()) {
            Ok(Some(handle)) => missed((exact_game_asset::Refused::Absent, handle)),
            _ => refusal::unshelved(),
        }
    }

    /// Whether every record of `start` has arrived and the device holds it, or
    /// none was asked for ([`shelved`](Self::shelved) tells which).
    pub fn arrived(&self) -> bool {
        !self.arriving
    }

    /// Whether a catalogue was shelved: the session keeps its arrival once
    /// `start` has arrived.
    pub fn shelved(&self) -> bool {
        self.arrive.is_some()
    }

    /// The frame that writes the rows a step of arrival gave the producers to the
    /// device, at most the bound, and draws nothing: a host submits it after each
    /// step while `start` arrives (`Renderer::upload`). Empty when no row waits.
    #[inline]
    pub fn upload(&mut self) -> Result<Frame, Refusal> {
        call!(self, |s| {
            s.ready()?;
            let renderer = s.renderer.as_mut().expect("checked ready");
            #[cfg(debug_assertions)]
            if s.seed == Some(crate::Seed::OpensAtCopy) {
                return Ok(Frame {
                    commands: vec![],
                    bytes: vec![],
                });
            }
            Ok(renderer.upload())
        })
    }

    /// The rows arrival decoded, the indices and rectangles its checks of
    /// records' data visited, and the room of the renderer's queue of layer
    /// writes: for a check that arrival's work is bounded.
    #[doc(hidden)]
    pub fn arrival_work(&mut self) -> Option<(u64, u64, usize)> {
        let queue = self.renderer.as_ref()?.layer_queue_capacity();
        let a = arriving(self).ok()?;
        Some((a.arrival.rows, a.arrival.visits, queue))
    }

    /// The bytes a step of arrival and a frame write into layers, at most
    /// (`Renderer::layer_bound`).
    pub fn layer_bound(&mut self, bytes: u32) -> Result<(), Refusal> {
        call!(self, |s| {
            s.ready()?;
            s.renderer
                .as_mut()
                .expect("checked ready")
                .layer_bound(bytes);
            if let Ok(a) = arriving(s) {
                a.arrival.bound(bytes);
            }
            Ok(())
        })
    }
}

/// Refuses a lit view's statement a game's producers made while they were handed
/// the renderer: one the renderer refuses, or one of a view attached unlit.
fn stated(
    renderer: &mut Renderer,
    views: &[View],
    _seed: Option<crate::Seed>,
) -> Result<(), Refusal> {
    renderer.unlit().map_err(refusal::content_error)?;
    #[cfg(debug_assertions)]
    if _seed == Some(crate::Seed::LateLitUnchecked) {
        return Ok(());
    }
    let late = views
        .iter()
        .find(|v| !v.linear_scene() && renderer.lit(v.id()));
    let late = late.map(View::id);
    late.map_or(Ok(()), |id| {
        renderer.unlight(id);
        Err(refusal::lit_late(id.0))
    })
}
