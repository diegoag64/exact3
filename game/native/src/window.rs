//! The main thread's side: a window whose events are forwarded to the world as
//! plain values. It keeps no world state and answers a close whatever the world did.
use crate::display::{lock, shared, Renewal, Shared};
use crate::world::{Event, Note, Wake};
use crate::{report, spawn, Command, Display, Gpu, Options, Seed};
use exact_game_core::{Game, PointerPhase as Phase};
use exact_game_input::PointerButton;
use exact_gpu_wgpu::{WindowSurface, Windows};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent as On};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

/// What the main thread holds of a world: where to send events, the world's
/// thread, the surfaces it hands the world's display, the window, and the
/// pointer's buttons. It drops each surface the display retires when told. However
/// it is dropped (a close, an error, a panic), it asks the world to stop, joins
/// it, drops every surface left (retired, or made and never taken), and only then
/// the window.
pub struct Side<W, B = WindowSurface> {
    events: Arc<Sender<Event>>,
    world: Option<JoinHandle<()>>,
    surfaces: Shared<B>,
    window: Option<W>,
    /// The world stopped; a close was asked for; the buttons down.
    state: (bool, bool, u32),
    #[doc(hidden)]
    pub seed: Option<Seed>,
}

impl<W, B> Side<W, B> {
    /// The side of a world that `events` reaches; a [`Wake`] made of the same
    /// sender reaches it only while the side holds it.
    pub fn new(
        events: impl Into<Arc<Sender<Event>>>,
        world: Option<JoinHandle<()>>,
        surfaces: Shared<B>,
        window: W,
    ) -> Self {
        let (window, state, seed) = (Some(window), (false, false, 0), None);
        Side {
            events: events.into(),
            world,
            surfaces,
            window,
            state,
            seed,
        }
    }

    fn seeded(&self, seed: Seed) -> bool {
        cfg!(debug_assertions) && self.seed == Some(seed)
    }

    pub fn window(&self) -> &W {
        self.window
            .as_ref()
            .expect("a window until the side is dropped")
    }

    /// Sends an event; a stopped world takes none.
    pub fn forward(&mut self, event: Event) {
        if !self.state.0 {
            let _ = self.events.send(event);
        }
    }

    /// The cursor moved, with a button down or none: the world's input decides
    /// what a move means.
    pub fn moved(&mut self, at: [f64; 2]) {
        if self.state.2 > 0 || !self.seeded(Seed::HoverDropped) {
            self.forward(Event::Pointer(at, Phase::Move));
        }
    }

    /// A button at the cursor's last position: the first down starts the pointer's
    /// contact and the last up ends it, as a browser's pointer events do. The window
    /// library keeps the pointer while a button is down (macOS reports a drag
    /// outside the view, and Windows captures the mouse), so nothing grabs it here.
    pub fn button(&mut self, button: PointerButton, down: bool, at: [f64; 2]) {
        let before = self.state.2;
        self.state.2 = if down {
            before + 1
        } else {
            before.saturating_sub(1)
        };
        if (before == 0) != (self.state.2 == 0) {
            self.forward(Event::Pointer(
                at,
                [Phase::Up, Phase::Down][usize::from(down)],
            ));
        }
        self.forward(Event::Button(button, down));
    }

    /// Focus; a loss forgets the buttons down, whose releases go elsewhere, and
    /// the world releases what its devices held.
    pub fn focus(&mut self, focused: bool) {
        if !focused && !self.seeded(Seed::FocusKeepsButtons) {
            self.state.2 = 0;
        }
        self.forward(Event::Focus(focused));
    }

    /// Asks the world to close. True when the loop may exit now, because the world
    /// has already stopped; otherwise it exits on the world's note.
    pub fn close(&mut self) -> bool {
        self.state.1 = true;
        self.state.0 || self.events.send(Event::Close).is_err()
    }

    /// Hands the display the surface made again from the window, or why none could
    /// be, and wakes the world to take it.
    pub fn renewed(&mut self, made: Result<B, String>) {
        if made.is_ok() || !self.seeded(Seed::RenewalFailureKept) {
            lock(&self.surfaces).made = Some(made);
        }
        self.forward(Event::Redraw);
    }

    /// Takes the world's note, first dropping the surfaces its display retired:
    /// the title to show, if any, and whether to exit.
    pub fn note(&mut self, note: &Note) -> (Option<String>, bool) {
        if !self.seeded(Seed::RetiredKept) {
            drop(std::mem::take(&mut lock(&self.surfaces).retired));
        }
        match note {
            Note::Stopped(message) if !std::mem::replace(&mut self.state.0, true) => {
                (Some(format!("stopped: {message}")), self.state.1)
            }
            Note::Stopped(_) => (None, self.state.1),
            Note::Closed(_) => (None, true),
            // Only the world's summary ends a close: these come before it.
            Note::Renew | Note::Retired => (None, self.seeded(Seed::ClosesEarly) && self.state.1),
        }
    }
}

impl<W, B> Drop for Side<W, B> {
    fn drop(&mut self) {
        let _ = self.events.send(Event::Close);
        if let Some(world) = self.world.take().filter(|_| !self.seeded(Seed::NoJoin)) {
            let _ = world.join();
        }
        let mut left = lock(&self.surfaces);
        let made = left.made.take().filter(|_| !self.seeded(Seed::QueuedKept));
        drop((std::mem::take(&mut left.retired), made));
        drop(left);
        drop(self.window.take());
    }
}

/// A key's W3C `code` name, the names `Bindings` use.
fn code(key: KeyCode) -> String {
    match key {
        KeyCode::SuperLeft => "MetaLeft".into(),
        KeyCode::SuperRight => "MetaRight".into(),
        key => format!("{key:?}"),
    }
}

/// The time between frames of the display the window is on.
fn period(window: &Window) -> Option<Duration> {
    let millihertz = window.current_monitor()?.refresh_rate_millihertz()?;
    Some(Duration::from_nanos(
        1_000_000_000_000 / u64::from(millihertz.max(1)),
    ))
}

struct App<G: Game> {
    options: Option<Options<G>>,
    command: Command,
    proxy: EventLoopProxy<Note>,
    windows: Windows,
    side: Option<Side<Arc<Window>>>,
    /// The cursor, the scale and the display's period.
    at: ([f64; 2], f64, Option<Duration>),
    ended: Option<Result<Note, String>>,
}

impl<G: Game<Args: Send>> App<G> {
    fn open(&mut self, el: &ActiveEventLoop, options: Options<G>) -> Result<(), String> {
        let [width, height] = self.command.size.unwrap_or(options.size);
        let inner = winit::dpi::LogicalSize::new(width, height);
        let attributes = Window::default_attributes()
            .with_title(options.title)
            .with_inner_size(inner);
        let fix = "fix: run where a display is reachable, or use --held";
        let window = Arc::new(
            el.create_window(attributes)
                .map_err(|e| format!("no window: {e}; {fix}"))?,
        );
        let surface = self.windows.surface(window.clone())?;
        let (pixels, scale) = (window.inner_size(), window.scale_factor());
        let points = [pixels.width, pixels.height].map(|v| (v as f64 / scale) as f32);
        // A held run draws at the size and scale it was given, in a window or not.
        let mut command = self.command.clone();
        if !command.held {
            (command.size, command.scale) = (Some(points), Some(scale as f32));
        }
        let ((events, rx), surfaces) = (mpsc::channel(), shared());
        let events = Arc::new(events);
        let (proxy, tell) = (self.proxy.clone(), self.proxy.clone());
        let renewal = Renewal {
            ask: Box::new(move |note| drop(proxy.send_event(note))),
            surfaces: surfaces.clone(),
            seed: self.command.seed,
        };
        let transposed = cfg!(debug_assertions) && command.seed == Some(Seed::BlitTransposed);
        let display = move |pixels| {
            let mut made = Gpu::for_window(surface, pixels)?;
            if let (Ok(device), true) = (&mut made, transposed) {
                device.seed_transposed_blit();
            }
            Ok(Box::new(Gpu::window(made, renewal)?) as Box<dyn Display>)
        };
        let tell = move |note| drop(tell.send_event(note));
        let wake = Some(Wake::new(&events));
        let world = spawn(options, &command, display, rx, wake, tell)?;
        self.side = Some(Side::new(events, Some(world), surfaces, window));
        self.at.1 = scale;
        self.follow_monitor();
        if let Some(seconds) = self.command.seconds {
            let deadline = Instant::now() + Duration::from_secs_f64(seconds);
            el.set_control_flow(ControlFlow::WaitUntil(deadline));
        }
        Ok(())
    }

    /// Tells the world the display's period, when the window is on a new display.
    fn follow_monitor(&mut self) {
        let Some(side) = &mut self.side else {
            return;
        };
        let now = period(side.window());
        if let Some(period) = now.filter(|_| now != self.at.2) {
            self.at.2 = now;
            side.forward(Event::Period(period));
        }
    }

    fn close(&mut self, el: &ActiveEventLoop) {
        if self.side.as_mut().is_none_or(|side| side.close()) {
            el.exit();
        }
    }
}

impl<G: Game<Args: Send>> ApplicationHandler<Note> for App<G> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        let Some(options) = self.options.take() else {
            if let Some(side) = &mut self.side {
                side.forward(Event::Suspend(false));
            }
            return;
        };
        if let Err(error) = self.open(el, options) {
            self.ended = Some(Err(error));
            el.exit();
        }
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        if let Some(side) = &mut self.side {
            side.forward(Event::Suspend(true));
        }
    }

    fn new_events(&mut self, el: &ActiveEventLoop, cause: StartCause) {
        if let StartCause::ResumeTimeReached { .. } = cause {
            el.set_control_flow(ControlFlow::Wait);
            self.close(el);
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: On) {
        if let On::CloseRequested = event {
            return self.close(el);
        }
        let Some(side) = &mut self.side else {
            return;
        };
        let (cursor, scale) = (&mut self.at.0, &mut self.at.1);
        let moved = matches!(event, On::Moved(_) | On::ScaleFactorChanged { .. });
        let size = |window: &Window| [window.inner_size().width, window.inner_size().height];
        match event {
            On::ScaleFactorChanged { scale_factor, .. } => {
                *scale = scale_factor;
                side.forward(Event::Size(size(side.window()), scale_factor));
            }
            On::Resized(_) => side.forward(Event::Size(size(side.window()), *scale)),
            On::Focused(focused) => side.focus(focused),
            On::Occluded(covered) => side.forward(Event::Visible(!covered)),
            On::KeyboardInput { event, .. } => {
                if let (PhysicalKey::Code(key), false) = (event.physical_key, event.repeat) {
                    side.forward(Event::Key(code(key), event.state.is_pressed()));
                }
            }
            On::CursorMoved { position, .. } => {
                *cursor = [position.x, position.y];
                side.moved(*cursor);
            }
            On::MouseInput { state, button, .. } => {
                if let Some(button) = PointerButton::parse(&format!("Mouse{button:?}")) {
                    side.button(button, state.is_pressed(), *cursor);
                }
            }
            On::RedrawRequested => side.forward(Event::Redraw),
            _ => {}
        }
        if moved {
            self.follow_monitor();
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, note: Note) {
        let Some(side) = &mut self.side else {
            return;
        };
        let (title, exit) = side.note(&note);
        // A held run's window ends with its world, stopped or not.
        let exit = exit || (self.command.held && matches!(note, Note::Stopped(_)));
        match note {
            // A surface is made from the window on this thread, as the platform requires.
            Note::Renew => side.renewed(self.windows.surface(side.window().clone())),
            Note::Retired => {}
            note => self.ended = Some(Ok(note)),
        }
        if let Some(title) = title {
            side.window().set_title(&title);
        }
        if exit {
            el.exit();
        }
    }
}

/// Opens the window, runs until it is closed (or `--seconds` pass), and reports.
pub(crate) fn main<G: Game<Args: Send>>(
    options: Options<G>,
    command: Command,
    started: Instant,
) -> Result<(), String> {
    let fix = "fix: run where a display is reachable, or use --held";
    let event_loop = EventLoop::<Note>::with_user_event().build();
    let event_loop = event_loop.map_err(|e| format!("no event loop: {e}; {fix}"))?;
    let mut app = App {
        options: Some(options),
        command,
        proxy: event_loop.create_proxy(),
        windows: Windows::new(),
        side: None,
        at: ([0.0; 2], 1.0, None),
        ended: None,
    };
    let run = event_loop.run_app(&mut app);
    drop(app.side.take());
    run.map_err(|e| format!("event loop: {e}"))?;
    let unstarted = "the window closed before the world started";
    report(app.ended.unwrap_or(Err(unstarted.into()))?, started)
}
