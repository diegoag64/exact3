//! The world's side: plain events in, then the world ticked, drawn and presented,
//! serially, on a thread of its own.
use crate::Seed;
use exact_game_core::{InputEvent, Player, Pointer, PointerPhase as Phase, Sim, Tick, ViewId};
use exact_game_input::{Bindings, ConnectionId, Device, Hub, PointerButton, RawEvent};
use exact_game_session::{Reader, Session, Turn, Unread};
use exact_gpu_device::Frame;
use exact_gpu_wgpu::Presented;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

const NANOS_PER_SECOND: u64 = 1_000_000_000;

fn nanos(time: Duration) -> u64 {
    time.as_secs()
        .saturating_mul(NANOS_PER_SECOND)
        .saturating_add(u64::from(time.subsec_nanos()))
}

/// The one view a native host draws.
pub const VIEW: ViewId = ViewId(0);
const KEYS: ConnectionId = ConnectionId(1);
const MOUSE: ConnectionId = ConnectionId(2);

/// What the window's thread forwards to the world: plain values only.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A key by its W3C `code` name (`KeyW`, `Space`), and whether it went down.
    Key(String, bool),
    /// A pointer button, and whether it went down.
    Button(PointerButton, bool),
    /// The cursor at `[x, y]` pixels from the view's top left, inside it or not.
    Pointer([f64; 2], Phase),
    /// The view's `[width, height]` in pixels and its pixels a point; a zero side
    /// is a minimised window, which draws nothing.
    Size([u32; 2], f64),
    Focus(bool),
    /// Whether any of the window can be seen; a covered window draws nothing.
    Visible(bool),
    /// The time between frames of the display the window is on.
    Period(Duration),
    /// The window asks to be drawn: a frame owed is drawn, a shown one is not.
    Redraw,
    /// The app left the foreground (true) or came back: a suspended world does not
    /// tick or draw, and the time away is not played (LLP 1183.000 F8).
    Suspend(bool),
    /// The consumer has news from a thread of its own (an output opened or went
    /// away): it is served at once, at rest or suspended too.
    Serve,
    Close,
}

/// A control held down, in the hub's terms: what a save's resume data keeps so
/// that a load knows it.
#[derive(Clone, Debug, PartialEq)]
pub enum Held {
    Key(String),
    Button(PointerButton),
    /// The pointer's contact as last read: its position and its view's size, in
    /// sixty-fourths of a point, which carry the scale it was read at.
    Contact(Pointer),
}

/// A presented frame of a timing run. Times are since the run began, on its clock.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Timed {
    /// When the turn began, before any wait for the display; when it read input
    /// and the clock; when its present returned.
    pub start: Duration,
    pub read: Duration,
    pub presented: Duration,
    /// The work of advancing and encoding, on the machine's clock.
    pub encode: Duration,
    /// The tick that input read then is stamped with, and the ticks run when the
    /// frame was drawn: the frame shows the input of every tick before the second.
    pub ticks: [u64; 2],
    /// The phase the frame was drawn at.
    pub phase: f32,
}

/// What a live world did, for a timing report. Only a timing run (`--seconds`)
/// keeps each frame's times; the rest are counts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub times: Vec<Timed>,
    /// The display's period when the world ended.
    pub period: Duration,
    pub first: Option<Instant>,
    /// Frames presented, turns, turns that ran no tick and presented nothing,
    /// and turns that ended at rest, waiting on events.
    pub frames: u64,
    pub ticks: u64,
    pub turns: u64,
    pub idle: u64,
    pub resting: u64,
    pub display: String,
}

/// What the world tells the window's thread.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// The world closed when asked, or when nothing could reach it.
    Closed(Summary),
    /// The world stopped on a panic or a refusal, with its message. Sent once.
    Stopped(String),
    /// The window's surface is lost: make one again for the display.
    Renew,
    /// The display gave surfaces back: drop them.
    Retired,
}

/// Where a live world reads the time and waits for events: the machine's clock, or
/// a check's simulated one.
pub trait Time {
    /// The time since any fixed start.
    fn now(&mut self) -> Duration;
    /// The next event, waiting at most `wait`.
    fn wait(&mut self, events: &Receiver<Event>, wait: Duration) -> Got;
}

/// An event, or why none came.
pub type Got = Result<Event, RecvTimeoutError>;

impl Time for Instant {
    fn now(&mut self) -> Duration {
        self.elapsed()
    }
    fn wait(&mut self, events: &Receiver<Event>, wait: Duration) -> Got {
        events.recv_timeout(wait)
    }
}

/// What a frame did on the display.
#[derive(Debug)]
pub enum Shown {
    /// Presented, with the target's pixels when they were asked for.
    Done(Option<Vec<u8>>),
    /// Not presented (covered, outdated, slow, a surface lost, or a recovery to
    /// retry): draw again when the display is ready.
    Again,
    /// The device was lost and recovered into this generation; nothing was shown.
    Lost(u32),
}

/// Where the world presents: a window, an offscreen target, or a test's double.
pub trait Display {
    fn show(&mut self, frame: Frame, read: bool) -> Result<Shown, String>;
    /// Whether a frame may be shown: not while a lost surface is made again.
    /// Refuses when it cannot be.
    fn ready(&mut self) -> Result<bool, String> {
        Ok(true)
    }
    fn resize(&mut self, pixels: [u32; 2]) -> Result<(), String>;
    /// Whether the display's acquire paces the world, handing out at most one
    /// texture a refresh. Otherwise a timer at the display's period does, and
    /// the acquire follows it (an offscreen target's acquires nothing; a
    /// mailbox's may hand out more than one texture a refresh).
    fn paced(&self) -> bool;
    /// Waits until the display can take a frame and holds a texture for it, so
    /// that the turn after reads input as late as the display allows: `Shown`
    /// when one is held or none is to be (no window, or a surface or device being
    /// made again), else what became of the wait.
    fn acquire(&mut self) -> Result<Presented, String> {
        Ok(Presented::Shown)
    }
    /// Discards a texture held and not presented.
    fn release(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// Times the surface was configured or replaced, each discarding a texture
    /// held: an acquire made at another count holds nothing.
    fn configured(&self) -> u64 {
        0
    }
    /// The adapter and the surface, for a report.
    fn describe(&self) -> String;
}

/// Sixty-fourths of a point, a half toward positive infinity as the web host's
/// `Math.round` takes it; `away` rounds a half away from zero instead (a seed).
fn units(points: f64, away: bool) -> i32 {
    let (v, up) = (points * 64.0, |v: f64| v - v.floor() >= 0.5);
    [v.floor() + f64::from(u8::from(up(v))), v.round()][usize::from(away)] as i32
}

/// Runs `f`, turning a panic into its message. A refusal is shown here on standard
/// error; a panic, by the panic hook too.
pub(crate) fn caught<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let text = |p: &dyn std::any::Any| -> Option<String> {
        let text = p.downcast_ref::<String>().cloned();
        text.or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
    };
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Err(refusal)) => {
            eprintln!("the world stopped: {refusal}");
            Err(refusal)
        }
        Ok(done) => done,
        Err(p) => Err(text(&*p).unwrap_or_else(|| "a panic with no message".into())),
    }
}

/// What the world does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Rest: nothing runs until an event arrives.
    Wait,
    /// Another turn, paced by the display.
    Frame,
    /// Another turn after this long, or at an event.
    Sleep(Duration),
    Stop,
}

/// What holds of a world between turns.
#[derive(Default)]
struct On {
    /// A frame was drawn that did not reach the screen.
    owed: bool,
    covered: bool,
    minimised: bool,
    suspended: bool,
    closed: bool,
    /// The display's period, and the last size given, not yet followed.
    period: Duration,
    size: Option<([u32; 2], f64)>,
    /// When the turn began, if before it was given the time; what its wait for
    /// the display came to, and on the surface as configured when.
    start: Option<Duration>,
    acquired: Option<(Presented, u64)>,
}

/// What a window's loop hands what left the world, once a turn, after the ticks
/// it ran are confirmed: a sound device, say. It is made on the world's thread. A
/// closure that reads is one, which neither pauses nor writes anything.
pub trait Consume {
    /// Reads what it has not; returns a note the host reports.
    fn take(&mut self, sim: &Sim, unread: Unread<'_>) -> Option<String>;
    /// The window left the foreground (true) or came back.
    fn suspend(&mut self, on: bool);
    /// What a held run writes with its other outputs, at its end.
    fn finish(&mut self) -> Option<String>;
    /// What wakes the loop when a thread of the consumer's has news; a consumer
    /// with none keeps no `wake`.
    fn wake_by(&mut self, wake: Wake) {
        let _ = wake;
    }
}

/// What wakes a world's loop from another thread: an [`Event::Serve`] on the
/// loop's own channel. It keeps no sender alive, so a loop whose window is gone
/// ends as it would, and waking it then does nothing.
#[derive(Clone, Debug)]
pub struct Wake(Weak<Sender<Event>>);

impl Wake {
    /// Wakes the loop that `events` reaches, while something else holds `events`.
    pub fn new(events: &Arc<Sender<Event>>) -> Wake {
        Wake(Arc::downgrade(events))
    }

    /// Wakes the loop; false when nothing is left to wake.
    pub fn wake(&self) -> bool {
        let events = self.0.upgrade();
        events.is_some_and(|e| e.send(Event::Serve).is_ok())
    }
}

impl<F: FnMut(&Sim, Unread<'_>)> Consume for F {
    fn take(&mut self, sim: &Sim, unread: Unread<'_>) -> Option<String> {
        self(sim, unread);
        None
    }
    fn suspend(&mut self, _: bool) {}
    fn finish(&mut self) -> Option<String> {
        None
    }
}

pub type Consumer = Box<dyn Consume>;

/// A world: the session, player zero's devices under the game's bindings, and
/// where it presents. A repaint is owed from a frame that was not presented until
/// one is.
pub struct World {
    pub session: Session,
    pub display: Box<dyn Display>,
    /// Keep each frame's times (a bounded timing run).
    pub timing: bool,
    hub: Hub,
    held: Vec<Held>,
    on: On,
    summary: Summary,
    consumer: Option<(Reader, Consumer)>,
    turned: Option<Turn>,
    #[doc(hidden)]
    pub seed: Option<Seed>,
}

impl World {
    /// The world `session` holds, with a view attached, under `bindings`, shown on
    /// `display`.
    pub fn new(
        session: Session,
        bindings: Bindings,
        display: Box<dyn Display>,
    ) -> Result<Self, String> {
        let on = On {
            period: Duration::from_nanos(16_666_667),
            ..On::default()
        };
        let (hub, held, summary) = (Hub::new(bindings), vec![], Summary::default());
        let mut world = World {
            session,
            display,
            timing: false,
            hub,
            held,
            on,
            summary,
            consumer: None,
            turned: None,
            seed: None,
        };
        world.summary.display = world.display.describe();
        world.join(world.sim().tick())?;
        Ok(world)
    }

    #[doc(hidden)]
    pub fn seeded(self, seed: Option<Seed>) -> Self {
        World { seed, ..self }
    }

    pub(crate) fn is(&self, seed: Seed) -> bool {
        cfg!(debug_assertions) && self.seed == Some(seed)
    }

    /// The world the session holds.
    ///
    /// # Panics
    /// Once a panic poisoned the session.
    pub fn sim(&self) -> &Sim {
        self.session.sim().expect("a world, not poisoned")
    }

    /// Makes a reader of what leaves the world (LLP 1183.000 F2): each confirmed
    /// message and cue, once, as the browser's shell gives it.
    pub fn reader(&mut self) -> Reader {
        self.session.reader()
    }

    /// Installs what the loop hands each turn's deliveries to, as `reader`, which
    /// is its alone. A world given none makes no reader and keeps nothing.
    pub fn consume(&mut self, reader: Reader, consumer: Consumer) {
        self.consumer = Some((reader, consumer));
    }

    /// Hands the consumer, if there is one, what it has not read, and reports its note.
    pub(crate) fn serve(&mut self) -> Result<(), String> {
        if self.is(Seed::QueueAlways) && self.consumer.is_none() {
            self.session.reader();
        }
        if let Some((reader, consumer)) = &mut self.consumer {
            let mut note = None;
            self.session
                .take(reader, &mut |s, u| note = consumer.take(s, u))?;
            if let Some(note) = note {
                eprintln!("{note}");
            }
        }
        Ok(())
    }

    /// What the consumer writes at the end of a held run.
    pub fn finish(&mut self) -> Option<String> {
        self.consumer.as_mut().and_then(|(_, c)| c.finish())
    }

    /// What the last turn's reading of the live clock did; none if it read none.
    pub fn turned(&self) -> Option<Turn> {
        self.turned
    }

    /// Hands `reader` what it has not read, in order.
    pub fn read(
        &mut self,
        reader: &Reader,
        f: &mut dyn FnMut(&Sim, Unread<'_>),
    ) -> Result<(), String> {
        Ok(self.session.take(reader, f)?)
    }

    fn join(&mut self, at: Tick) -> Result<(), String> {
        for (id, device) in [
            (KEYS, Device::keyboard("keys")),
            (MOUSE, Device::pointer("mouse")),
        ] {
            let joined = self.hub.join(id, device, Some(Player(0)), at);
            joined.map_err(|e| format!("{e:?}"))?;
        }
        Ok(())
    }

    /// The controls held down, each as the hub last read it.
    pub fn held(&self) -> &[Held] {
        &self.held
    }

    /// Keeps what a raw event leaves held, as the hub keeps it: a contact from its
    /// first down, at its latest position, until it ends.
    fn keep(&mut self, raw: &RawEvent) {
        let (held, down) = match raw {
            RawEvent::Key { code, down } => (Held::Key(code.clone()), *down),
            RawEvent::PointerButton { button, down } => (Held::Button(*button), *down),
            RawEvent::Pointer(pointer) => {
                let at = self.held.iter().position(|h| matches!(h, Held::Contact(_)));
                let moves = !self.is(Seed::ContactKeepsPress);
                match (at, pointer.phase) {
                    (None, Phase::Down) => self.held.push(Held::Contact(*pointer)),
                    (Some(at), Phase::Up | Phase::Cancel) => drop(self.held.remove(at)),
                    (Some(at), _) if moves => self.held[at] = Held::Contact(*pointer),
                    _ => {}
                }
                return;
            }
            _ => return,
        };
        self.held.retain(|h| *h != held);
        self.held.extend(down.then_some(held));
    }

    /// Translates a device event through the bindings, stamped with the next tick,
    /// and keeps what is held.
    fn admit(&mut self, event: Event) -> Result<Vec<InputEvent>, String> {
        let at = Tick(self.sim().tick().0 + u64::from(self.is(Seed::StampLate)));
        let away = self.is(Seed::PointerRoundsAway);
        let seat = self.session.seat(VIEW)?;
        let scale = [seat.scale as f64, 1.0][usize::from(self.is(Seed::PointerInPixels))];
        let view_size = [seat.size.width, seat.size.height].map(|v| units(v as f64, away) as u32);
        let (id, raw) = match event {
            Event::Key(code, down) => (KEYS, RawEvent::Key { code, down }),
            Event::Button(button, down) => (MOUSE, RawEvent::PointerButton { button, down }),
            Event::Pointer(at_pixels, phase) => {
                let position = at_pixels.map(|v| units(v / scale, away));
                let pointer = Pointer {
                    position,
                    view_size,
                    view: VIEW.0,
                    phase,
                    ray: None,
                };
                (MOUSE, RawEvent::Pointer(pointer))
            }
            Event::Focus(false) if !self.is(Seed::FocusKeepsHeld) => {
                self.held.clear();
                let mut released = self.hub.lost(KEYS, at);
                released.extend(self.hub.lost(MOUSE, at));
                self.join(at)?;
                return Ok(released);
            }
            _ => return Ok(vec![]),
        };
        self.keep(&raw);
        Ok(self.hub.raw(id, raw, at))
    }

    /// Takes one event. Sizes are coalesced: the last before a turn or a pointer
    /// event applies, so a pointer is read at the scale that came before it.
    pub fn apply(&mut self, event: Event) -> Result<(), String> {
        match event {
            Event::Size(pixels, scale) => {
                self.on.minimised = pixels.contains(&0);
                if !self.on.minimised {
                    self.on.size = Some((pixels, scale));
                }
            }
            Event::Visible(visible) => self.on.covered = !visible,
            Event::Period(period) => self.on.period = period,
            Event::Redraw => {}
            Event::Serve => self.serve()?,
            Event::Close => self.on.closed = true,
            Event::Suspend(on) => {
                self.on.suspended = on;
                if let Some((_, consumer)) = &mut self.consumer {
                    consumer.suspend(on);
                }
                self.session.stop();
                self.session.wake();
                if on {
                    self.apply(Event::Focus(false))?;
                }
            }
            event => {
                let pointer = matches!(event, Event::Pointer(..));
                if pointer && !self.is(Seed::PointerBeforeSize) {
                    self.follow()?;
                }
                let dropped = self.is(Seed::InputDropped);
                for event in self.admit(event)?.into_iter().filter(|_| !dropped) {
                    self.session.input(event)?;
                }
            }
        }
        Ok(())
    }

    /// Tells a fresh hub what a save's resume data says was held, as the hub of
    /// the run that saved last read it; the world already holds what they pressed,
    /// so what the hub translates is not admitted.
    pub fn resume(&mut self, held: Vec<Held>) {
        for held in held {
            let (id, raw) = match held {
                Held::Key(code) => (KEYS, RawEvent::Key { code, down: true }),
                Held::Button(button) => (MOUSE, RawEvent::PointerButton { button, down: true }),
                Held::Contact(pointer) => (MOUSE, RawEvent::Pointer(pointer)),
            };
            self.keep(&raw);
            self.hub.raw(id, raw, self.sim().tick());
        }
    }

    /// Follows the last size given: the view, then the surface.
    pub fn follow(&mut self) -> Result<(), String> {
        if let Some((pixels, scale)) = self.on.size.take() {
            let points = pixels.map(|v| (v as f64 / scale) as f32);
            let pixels = self.session.resize(VIEW, points, scale as f32)?;
            self.display.resize(pixels)?;
            self.on.owed = true;
        }
        Ok(())
    }

    /// Draws the view at `phase`: what the host made or retired, then the frame,
    /// in one submission. `inspect` sees the frame first, without what was made. A
    /// loss rebuilds the host and shows nothing. A refused frame takes nothing from
    /// the host.
    pub fn draw(
        &mut self,
        phase: f32,
        read: bool,
        inspect: &mut dyn FnMut(&Frame),
    ) -> Result<Shown, String> {
        if self.is(Seed::TakeBeforeCheck) {
            self.session.made();
        }
        let (mut frame, made) = self.session.frame(VIEW, phase)?;
        if made == 0 {
            inspect(&frame);
        } else {
            let commands = frame.commands.split_off(made);
            let bytes = std::mem::take(&mut frame.bytes);
            let drawn = Frame { commands, bytes };
            inspect(&drawn);
            frame.commands.extend(drawn.commands);
            frame.bytes = drawn.bytes;
        }
        let shown = self.display.show(frame, read)?;
        if let (Shown::Lost(generation), false) = (&shown, self.is(Seed::RebuildSkipped)) {
            self.session.rebuild(*generation)?;
        }
        Ok(shown)
    }

    /// One turn: follow the size, run the ticks due at `now`, and draw if the view
    /// changed or a frame is owed, when the window can be seen. A world with nothing
    /// changing, no input and nothing owed that can be shown waits on events; a
    /// covered world that moves ticks at the game's rate and draws nothing.
    pub fn turn(&mut self, now: Duration) -> Result<Next, String> {
        if self.on.closed {
            return Ok(Next::Stop);
        }
        self.follow()?;
        self.turned = None;
        self.summary.turns += 1;
        if self.on.suspended {
            self.summary.idle += 1;
            return Ok(Next::Wait);
        }
        let always = self.is(Seed::AlwaysDraws);
        let seen = self.is(Seed::CoveredDraws);
        // A wait for the display that held nothing, or whose texture a configure
        // since discarded, owes the frame, drawn at the next; ticks run anyway. A
        // device lost there owes it too, and the draw recovers the device.
        let ready = self.display.ready()?;
        let stale = !self.is(Seed::StaleAcquire);
        let stale =
            stale && matches!(self.on.acquired, Some((_, at)) if at != self.display.configured());
        let acquired = self.on.acquired.take().map_or(Presented::Shown, |a| a.0);
        let failed = matches!(acquired, Presented::Again | Presented::Lost) || stale;
        self.on.owed |= failed || acquired == Presented::Device;
        let shows = seen || !(self.on.covered || self.on.minimised || !ready);
        let owed = always || (self.on.owed && shows);
        // A view that cannot be shown keeps the stamp of its last frame, so what it
        // wants says nothing of motion: a world at rest stays at rest until it can.
        let wants = shows && self.session.wants_frame(VIEW)?;
        let resting = self.session.clock().resting();
        if resting && !self.session.nudged() && !owed && !wants {
            self.summary.idle += 1;
            return Ok(Next::Wait);
        }
        let start = self.on.start.take().unwrap_or(now);
        let read = self.sim().tick().0;
        let started = Instant::now();
        if failed && self.is(Seed::TicksSkipped) {
            self.session.stop();
        }
        let turn = self.session.live(nanos(now))?;
        if failed && self.is(Seed::TicksTwice) {
            self.session.advance(turn.ticks)?;
        }
        self.turned = Some(turn);
        self.serve()?;
        let (due, phase, wants) = (turn.ticks, turn.phase, turn.draw);
        let (mut shown, mut encoded) = (None, Duration::ZERO);
        if shows && !failed && (owed || wants) {
            shown = Some(self.draw(phase, false, &mut |_| encoded = started.elapsed())?);
        }
        let done = matches!(shown, Some(Shown::Done(_)));
        let assumed = self.is(Seed::PresentAssumed);
        self.on.owed = (self.on.owed || shown.is_some()) && !done && !assumed;
        if done && self.timing {
            let (ticks, encode) = ([read, self.sim().tick().0], encoded);
            let (read, presented) = (now, now);
            self.summary.times.push(Timed {
                start,
                read,
                presented,
                encode,
                ticks,
                phase,
            });
        }
        self.summary.frames += u64::from(done);
        self.summary.first = self.summary.first.or(done.then(Instant::now));
        self.summary.idle += u64::from(due == 0 && !done);
        let again = acquired == Presented::Again || matches!(shown, Some(Shown::Again));
        let owed = self.on.owed && shows && !self.is(Seed::RestsOwed);
        Ok(match shown {
            Some(Shown::Done(_) | Shown::Lost(_)) => Next::Frame,
            _ if again => Next::Sleep(self.on.period),
            _ if owed => Next::Frame,
            _ if always || !self.session.rest(wants) => {
                Next::Sleep(self.session.clock().until_next())
            }
            _ => {
                self.summary.resting += 1;
                Next::Wait
            }
        })
    }

    /// Runs turns on the machine's clock until a close, or until no sender is
    /// left; at rest it blocks on events. A panic or a refusal stops the world and
    /// is returned once, as its message.
    pub fn run(mut self, events: Receiver<Event>) -> Note {
        self.run_by(events, Instant::now())
    }

    /// Runs turns as `run` does, reading the time and waiting for events by `time`.
    /// Before each turn it waits: at rest for an event, after a frame for the
    /// display, else as the last turn asked. It takes the events that came, and
    /// the acquire's outcome for the turn to use once; then the turn ticks,
    /// encodes and presents. A texture the turn did not present is given back
    /// before the next wait.
    ///
    /// The wait for the display paces when a frame is submitted, not when it is
    /// seen: the compositor shows a submitted frame at a refresh of its own. A
    /// first-in-first-out window's wait is its acquire, which returns when a
    /// texture leaves the screen at a refresh. A mailbox window's acquire does
    /// not wait, so a timer at the display's period comes first, and then the
    /// acquire. That costs latency: an input that arrives just after the timer
    /// starts is applied at once, but starts no turn until the deadline, nearly
    /// a period later than a mailbox submitted to at once would show it.
    ///
    /// An acquisition is the surface's as it was configured then. A size that
    /// came during the wait discards the texture held, so it is followed and
    /// the texture acquired again before input is read. A surface replaced
    /// after the acquire (a renewal the turn takes) is not drawn to by that
    /// turn: it ticks, owes the repaint, and the next turn acquires on the new
    /// surface before it reads input.
    pub fn run_by(&mut self, events: Receiver<Event>, mut time: impl Time) -> Note {
        let (mut timer, mut next) = (None::<Duration>, Next::Sleep(Duration::ZERO));
        loop {
            let turn = caught(|| {
                let by_ticks = self.is(Seed::PacedByTicks);
                let period = [self.on.period, self.session.clock().period()][usize::from(by_ticks)];
                let unpaced = self.is(Seed::MailboxUnpaced);
                let paced = !by_ticks && (self.display.paced() || unpaced);
                let now = time.now();
                let until = match next {
                    Next::Stop => return Ok(false),
                    Next::Wait => None,
                    Next::Frame if paced => Some(now),
                    Next::Frame => {
                        Some(*timer.insert(timer.map_or(now + period, |at| (at + period).max(now))))
                    }
                    Next::Sleep(wait) => Some(now.saturating_add(wait)),
                };
                let until = [until, Some(now)][usize::from(self.is(Seed::PollsAtRest))];
                let kept = self.is(Seed::IgnoresDisconnect);
                if !self.take(&events, &mut time, until, next == Next::Frame)? && !kept {
                    return Ok(false);
                }
                let hidden = |on: &On| on.covered || on.minimised;
                let late = self.is(Seed::WaitsAfterEncode);
                let draws = next != Next::Wait || self.session.nudged() || self.on.owed;
                // A size that came during the wait discards the texture held: it is
                // followed, and the texture acquired again, before input is read.
                let mut acquires = draws && !(hidden(&self.on) || late || by_ticks);
                while std::mem::take(&mut acquires) {
                    self.follow()?;
                    let acquired = Some((self.display.acquire()?, self.display.configured()));
                    self.on.acquired = acquired.filter(|_| !self.is(Seed::OutcomeDropped));
                    if !self.take(&events, &mut time, Some(Duration::ZERO), false)? && !kept {
                        return Ok(false);
                    }
                    let stale = self.is(Seed::StaleAcquire);
                    acquires = self.on.size.is_some() && !hidden(&self.on) && !stale;
                }
                let frames = self.summary.times.len();
                next = self.turn(time.now())?;
                if let Some(timed) = self.summary.times.get_mut(frames) {
                    timed.presented = time.now();
                }
                self.on.start = (next == Next::Frame).then(|| time.now());
                if !self.is(Seed::HoldKept) {
                    self.display.release()?;
                }
                Ok(true)
            });
            match turn {
                Ok(true) => {}
                Ok(false) => {
                    self.summary.ticks = self.session.next_tick().map_or(0, |t| t.0);
                    self.summary.period = self.on.period;
                    return Note::Closed(std::mem::take(&mut self.summary));
                }
                Err(message) if !self.is(Seed::PanicKeepsTicking) => return Note::Stopped(message),
                Err(_) => {}
            }
        }
    }

    /// Applies the events that come until `until` (none: until the first), then
    /// those already come; `keep` waits out `until` whatever comes. False when no
    /// sender is left; a close ends the wait.
    fn take(
        &mut self,
        events: &Receiver<Event>,
        time: &mut impl Time,
        until: Option<Duration>,
        keep: bool,
    ) -> Result<bool, String> {
        let left =
            |time: &mut _| until.map_or(Duration::MAX, |at| at.saturating_sub(Time::now(time)));
        let mut wait = left(time);
        while !self.on.closed {
            match time.wait(events, wait) {
                Ok(event) => self.apply(event)?,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return Ok(false),
            }
            wait = [Duration::ZERO, left(time)][usize::from(keep)];
        }
        Ok(true)
    }
}
