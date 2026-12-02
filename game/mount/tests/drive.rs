//! Drive the native interim world and its surface replies on the frame thread.
#![cfg(not(target_arch = "wasm32"))]
#[allow(dead_code)]
#[path = "../../host/tests/interim/mod.rs"]
mod interim;

use exact_game_host::{Handle, *};
use exact_game_mount::Handle as Sender;
use exact_game_mount::*;
use exact_gpu_device::{Capabilities, Recorder};
use std::time::Duration;

fn facts() -> ViewFacts {
    ViewFacts {
        points: [64., 40.],
        scale: 2.,
        safe: [1., 2., 3., 4.],
    }
}

#[test]
fn a_forecast_submits_a_picture_without_inventing_a_shown_time() {
    let (_handle, notices) = channel();
    let now = std::rc::Rc::new(std::cell::Cell::new(0));
    let elapsed = now.clone();
    let mut mount = Mount::open(
        Forecast::with_clock(
            1_000_000.try_into().unwrap(),
            WallTime(0),
            move || elapsed.get(),
            move |d| now.set(now.get() + d.unwrap().as_nanos() as u64),
        ),
        Recorder::new(7, Capabilities(0)),
        notices,
        Launch {
            at: WallTime(0),
            make: interim::ROW.make,
            args: "{}",
            kept: None,
            window: (),
            facts: facts(),
        },
    )
    .unwrap()
    .expect("live mount");
    assert!(matches!(
        mount.turn(Duration::from_secs(1)).unwrap(),
        Turn::Frame(_)
    ));
    assert_eq!(mount.counts().not_reported, 1);
    assert_eq!(mount.counts().presented, 0);
    assert!(matches!(
        mount.host().last_picture,
        Some(Reading::Picture {
            update: FrameTiming {
                kind: TargetKind::Forecast,
                ..
            },
            outcome: Presentation::NotReported,
            ..
        })
    ));
}

use exact_gpu_device::{Command, Presentation, ReplyBody, SubmissionId, SurfaceId};
use interim::DeviceEvent as E;
use script::{Driver, TraceRef};
mod script;

const SURFACE: SurfaceId = SurfaceId(47);
const P: u64 = interim::PERIOD;
const BOUND: Duration = Duration::from_secs(1);
fn clock(began: u64, target: u64, period: u64) -> FrameClock {
    FrameClock {
        began: HostTime(began),
        target: HostTime(target),
        period,
    }
}
fn quad(f: &Frame) -> (u32, u32, u32, u32) {
    f.commands
        .iter()
        .find_map(|c| match c {
            Command::CopyTexture { x, y, region, .. } => {
                Some((*x, *y, region.width, region.height))
            }
            _ => None,
        })
        .unwrap()
}
fn value(v: i32) -> String {
    format!(r#"{{"value":{v},"contact":null,"origin":"App"}}"#)
}
fn text(h: &mut Host) -> String {
    if h.trace.borrow().frames.is_empty() {
        h.frame(clock(0, 0, P)).unwrap();
    }
    if let Some(s) = h.handle.take_record() {
        h.trace.borrow_mut().slot = Some(s.text);
    }
    h.trace.borrow().slot.clone().unwrap()
}
#[derive(Clone, Copy)]
struct Drawable {
    submission: SubmissionId,
    generation: u32,
}
#[derive(PartialEq)]
enum Fault {
    LoseQuarantine,
    ForgetSkipped,
}
struct Retained(usize);
impl Retained {
    fn is_empty(&self) -> bool {
        self.0 == 0
    }
}
struct Stamps {
    accepted: Retained,
}

// The shared laws read this facade. Frames, records, stamps and replies all
// pass through the mount and its normal endpoints.
struct Host {
    mount: Driver,
    handle: Sender<E, script::Window>,
    trace: TraceRef,
    drawable: Option<Drawable>,
    measurements: Vec<(HostTime, HostTime)>,
    aside: Option<Vec<u8>>,
    stamps: Stamps,
    fault: Option<Fault>,
}
impl Host {
    fn mount(args: &str, kept: Option<&[u8]>, f: Format) -> Result<Self, Refusal> {
        let (mount, handle, trace) = script::open(args, kept, f)?;
        Ok(Self::from_parts(mount, handle, trace))
    }
    fn from_parts(mount: Driver, handle: Sender<E, script::Window>, trace: TraceRef) -> Self {
        let aside = trace.borrow().aside.clone();
        Self {
            mount,
            handle,
            trace,
            drawable: None,
            measurements: vec![],
            aside,
            stamps: Stamps {
                accepted: Retained(0),
            },
            fault: None,
        }
    }
    fn new() -> Self {
        Self::mount("{}", None, Format::Rgba8Unorm).unwrap()
    }
    fn frame(&mut self, c: FrameClock) -> Result<(FrameAnswer, Frame), Failed> {
        self.trace.borrow_mut().now = c.target.0;
        self.trace.borrow_mut().update = Some(c);
        let Turn::Frame(a) = self.mount.turn(BOUND)? else {
            panic!("expected frame at {c:?}")
        };
        let t = self.trace.borrow();
        let (id, g, f) = t.frames.last().unwrap();
        if a.picture.is_some() {
            self.drawable = Some(Drawable {
                submission: *id,
                generation: *g,
            });
        }
        Ok((a, f.clone()))
    }
    fn admit(&mut self, i: Input<'_, E>) -> Result<(), Refusal> {
        self.handle
            .input(match i {
                Input::Device { at, event } => Posted::Device { at, event },
                Input::Focus { at, focused } => Posted::Focus {
                    at,
                    wall: WallTime(at.0),
                    focused,
                },
                Input::Post { at, text } => Posted::Post {
                    at,
                    text: text.into(),
                },
            })
            .map_err(|e| e.why)
    }
    fn post(&mut self, s: u64, text: &str) -> Result<(), Refusal> {
        self.admit(Input::Post {
            at: HostTime(s),
            text,
        })
    }
    fn presented(&mut self, d: Drawable, time: HostTime) {
        self.replies(&[Reply {
            submission: d.submission,
            generation: d.generation,
            body: ReplyBody::Presentation(Presentation::Presented { at: time.0 }),
        }])
    }
    fn replies(&mut self, r: &[Reply]) {
        {
            let mut t = self.trace.borrow_mut();
            for mut reply in r.iter().cloned() {
                if self.fault == Some(Fault::ForgetSkipped)
                    && matches!(reply.body, ReplyBody::PresentSkipped { .. })
                {
                    reply.body = ReplyBody::Presentation(Presentation::NotReported);
                }
                t.replies.push(reply);
            }
            t.wake.as_ref().unwrap().replies_ready();
        }
        assert!(matches!(self.mount.turn(BOUND).unwrap(), Turn::Wait(_)));
        self.measurements
            .extend(
                self.trace
                    .borrow_mut()
                    .readings
                    .drain(..)
                    .filter_map(|r| match r {
                        Reading::Input { stamp, shown } => Some((stamp, shown)),
                        _ => None,
                    }),
            );
        self.stamps.accepted = Retained(self.mount.retained_stamps());
    }
    fn checkpoint(&mut self, at: WallTime) -> Vec<u8> {
        self.trace.borrow_mut().overwrite_aside = self.fault == Some(Fault::LoseQuarantine);
        self.handle.stop(at).unwrap();
        assert!(matches!(
            self.mount.turn(BOUND).unwrap(),
            Turn::Wait(Next::Rest | Next::Sleep(_))
        ));
        self.handle.start(at).unwrap();
        let now = self.trace.borrow().now;
        self.frame(clock(now, now, P)).unwrap();
        let t = self.trace.borrow();
        self.aside = t.aside.clone();
        t.saved.clone().unwrap()
    }
}
macro_rules! row {
    ($name:ident,$seed:ident,$why:literal,|$bad:ident|$body:block) => {
        #[test]
        fn $name() {
            let $bad = false;
            $body
        }
        #[cfg(debug_assertions)]
        #[test]
        #[should_panic(expected=$why)]
        fn $seed() {
            let $bad = true;
            $body
        }
    };
}
#[path = "../../host/tests/laws/mod.rs"]
mod laws;
mod scheduling;
