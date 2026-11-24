//! The system's default output: a thread of its own opens, pauses and closes its
//! streams, on a [`Platform`]: the operating system's through `cpal`, the one
//! dependency, with a safe interface, that opens the default output on macOS,
//! Windows and Linux; or a check's.
//!
//! Finding the default output can take a second (CoreAudio's first use on macOS),
//! and the world's thread does not wait for it. Nor does it wait for an open that
//! has not returned when it closes or ends: it cancels the open's generation, and
//! the output's thread closes whatever that open gets.
use crate::{Format, Make, Output, Seed, Told};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, OutputCallbackInfo, SampleFormat, SizedSample};
use exact_game_native::Wake;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;

/// What opens streams on an output.
pub trait Platform: Send + 'static {
    /// A stream, which stops when dropped.
    type Stream;
    /// Finds the default output, makes its callback by `make` and starts its
    /// stream; `lost` is called when the stream goes away.
    fn start(&mut self, make: Make, lost: Lost) -> Result<(Self::Stream, Format), String>;
    /// Stops the stream (true) or starts it again; refused where it cannot.
    fn pause(&mut self, stream: &Self::Stream, on: bool) -> Result<(), String>;
}

/// What a stream calls when it goes away.
pub type Lost = Box<dyn FnMut() + Send>;

/// What the world's thread asks of the output's.
enum Asked {
    Open(u64, Make),
    Pause(bool),
    Close,
}

/// How the output's thread tells the world's side, and wakes its loop.
#[derive(Clone)]
struct Tell(Sender<(u64, Told)>, Option<Wake>);

impl Tell {
    fn tell(&self, generation: u64, told: Told) {
        let _ = self.0.send((generation, told));
        if let Some(wake) = &self.1 {
            wake.wake();
        }
    }
}

/// The system's default output, and the thread that holds it, once opened.
pub struct System<P: Platform = Cpal> {
    platform: Option<P>,
    thread: Option<(Sender<Asked>, JoinHandle<()>)>,
    tell: Tell,
    told: Receiver<(u64, Told)>,
    /// The open that counts, none (zero) once closed; and whether the output's
    /// thread is inside the platform's open.
    current: Arc<AtomicU64>,
    opening: Arc<AtomicBool>,
    /// Teardowns that waited for an open that had not returned.
    waits: Arc<AtomicU64>,
    #[doc(hidden)]
    pub seed: Option<Seed>,
}

const FIX: &str = "fix: choose another output in the system's sound settings";

impl<P: Platform> System<P> {
    /// The output `platform` opens.
    pub fn new(platform: P) -> System<P> {
        let (tell, told) = channel();
        System {
            platform: Some(platform),
            thread: None,
            tell: Tell(tell, None),
            told,
            current: Arc::default(),
            opening: Arc::default(),
            waits: Arc::default(),
            seed: None,
        }
    }

    /// Teardowns that waited for an open that had not returned.
    #[doc(hidden)]
    pub fn waits(&self) -> Arc<AtomicU64> {
        self.waits.clone()
    }

    fn ask(&mut self, asked: Asked) {
        if let Some((ask, _)) = &self.thread {
            let _ = ask.send(asked);
        }
    }
}

impl<P: Platform> Output for System<P> {
    fn open(&mut self, generation: u64, make: Make) {
        self.current.store(generation, SeqCst);
        if let Some(platform) = self.platform.take() {
            let (ask, asked) = channel();
            let (tell, current, opening) = (
                self.tell.clone(),
                self.current.clone(),
                self.opening.clone(),
            );
            let kept = cfg!(debug_assertions) && self.seed == Some(Seed::PauseKept);
            let run = move || serve(platform, asked, tell, current, opening, kept);
            let thread = std::thread::Builder::new().name("sound output".into());
            self.thread = thread.spawn(run).ok().map(|t| (ask, t));
        }
        match self.thread {
            Some(_) => self.ask(Asked::Open(generation, make)),
            None => {
                let why = format!("no thread for the sound output; {FIX}");
                self.tell.tell(generation, Told::Opened(Err(why)));
            }
        }
    }

    fn told(&mut self) -> Option<(u64, Told)> {
        self.told.try_recv().ok()
    }

    fn pause(&mut self, on: bool) {
        self.ask(Asked::Pause(on));
    }

    fn close(&mut self) {
        self.current.store(0, SeqCst);
        self.ask(Asked::Close);
    }

    fn wake_by(&mut self, wake: Wake) {
        self.tell.1 = Some(wake);
    }
}

impl<P: Platform> Drop for System<P> {
    /// Cancels the open in progress and ends the output's thread, which drops the
    /// stream; it waits for the thread only when no open is in progress there.
    fn drop(&mut self) {
        self.current.store(0, SeqCst);
        if let Some((ask, thread)) = self.thread.take() {
            drop(ask);
            let opening = self.opening.load(SeqCst);
            if opening && cfg!(debug_assertions) && self.seed == Some(Seed::Joins) {
                self.waits.fetch_add(1, SeqCst);
            } else if opening {
                return;
            }
            let _ = thread.join();
        }
    }
}

/// The output's thread: it opens, pauses and closes the stream as asked, and ends
/// with the world's side. An open whose generation is no longer current is not
/// begun, or what it got is closed.
fn serve<P: Platform>(
    mut platform: P,
    asked: Receiver<Asked>,
    tell: Tell,
    current: Arc<AtomicU64>,
    opening: Arc<AtomicBool>,
    kept: bool,
) {
    let mut stream = None;
    for asked in asked {
        match asked {
            Asked::Open(generation, make) => {
                stream = None;
                // Marked before the generation is read, as teardown cancels it
                // before it reads the mark: one of the two sees the other.
                opening.store(true, SeqCst);
                if current.load(SeqCst) != generation {
                    opening.store(false, SeqCst);
                    continue;
                }
                let lost = Box::new({
                    let (tell, mut once) = (tell.clone(), true);
                    move || {
                        if std::mem::take(&mut once) {
                            tell.tell(generation, Told::Lost);
                        }
                    }
                });
                let started = platform.start(make, lost);
                opening.store(false, SeqCst);
                let opened = match started {
                    Ok(_) if current.load(SeqCst) != generation => continue,
                    Ok((s, format)) => (stream = Some((generation, s)), Ok(format)).1,
                    Err(why) => Err(why),
                };
                tell.tell(generation, Told::Opened(opened));
            }
            Asked::Pause(on) => {
                let paused = stream.as_ref().map(|(g, s)| (*g, platform.pause(s, on)));
                if let (Some((generation, Err(_))), false) = (paused, kept) {
                    stream = None;
                    tell.tell(generation, Told::Lost);
                }
            }
            Asked::Close => stream = None,
        }
    }
}

/// The operating system's default output, through `cpal`.
pub struct Cpal;

/// The most frames a block asked of the callback is reserved for; a larger block
/// grows its buffers once.
pub const BLOCK: usize = 4096;

impl Platform for Cpal {
    type Stream = cpal::Stream;

    fn start(&mut self, make: Make, mut lost: Lost) -> Result<(cpal::Stream, Format), String> {
        let device = cpal::default_host().default_output_device();
        let device = device.ok_or_else(crate::none)?;
        let config = device.default_output_config();
        let config = config.map_err(|e| {
            format!("the default sound output's format cannot be read ({e}); {FIX}")
        })?;
        let (rate, channels) = (config.sample_rate(), config.channels());
        let format = Format { rate, channels };
        let callback = make(format)?;
        // An underrun or a refused priority is heard and passes; anything else ends
        // the stream, which is opened again.
        let error = move |e: cpal::Error| {
            if !matches!(e.kind(), ErrorKind::Xrun | ErrorKind::RealtimeDenied) {
                lost();
            }
        };
        let stream = match config.sample_format() {
            SampleFormat::F32 => build::<f32>(&device, &config, callback, error),
            SampleFormat::I16 => build::<i16>(&device, &config, callback, error),
            other => return Err(format!("the default sound output takes {other} samples, and the window writes f32 or i16; {FIX}")),
        };
        let stream =
            stream.map_err(|e| format!("the default sound output did not open ({e}); {FIX}"))?;
        stream
            .play()
            .map_err(|e| format!("the default sound output did not start ({e}); {FIX}"))?;
        Ok((stream, format))
    }

    fn pause(&mut self, stream: &cpal::Stream, on: bool) -> Result<(), String> {
        let done = if on { stream.pause() } else { stream.play() };
        done.map_err(|e| e.to_string())
    }
}

/// A stream of samples of `T`, converted from the callback's, which it renders into
/// a buffer reserved for [`BLOCK`] frames.
fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::SupportedStreamConfig,
    mut callback: crate::Callback,
    error: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<cpal::Stream, cpal::Error> {
    let mut frames = Vec::with_capacity(BLOCK * usize::from(config.channels()));
    let data = move |out: &mut [T], info: &OutputCallbackInfo| {
        let at = info.timestamp();
        let ahead = at.playback.duration_since(at.callback).as_nanos();
        callback
            .counts
            .predicted(u64::try_from(ahead).unwrap_or(u64::MAX));
        frames.resize(out.len(), 0.0);
        callback.fill(&mut frames);
        for (o, f) in out.iter_mut().zip(&frames) {
            *o = T::from_sample(*f);
        }
    };
    device.build_output_stream(config.config(), data, error, None)
}
