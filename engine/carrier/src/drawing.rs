//! The drawer runs on a worker selected by the plan's registered surfaces.
use exact_engine_api::{DrawCause, DrawFailure, DrawList, DrawRequest, Reply};
use exact_logic_abi::draw::{draw_request, read_draw_reply, Recorders};
use exact_logic_abi::Session;
use exact_runner::exact_canvas::{Causes, Frame, Rgba};
use exact_runner::{DataSource, Value};
use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{
    mpsc::{self, SyncSender, TrySendError},
    Arc,
};

/// Ordered work for one session's drawing carrier.
#[derive(Debug)]
pub enum DrawWork<C> {
    Draw(DrawRequest<C>),
    Retire(u64),
}

/// A posting proxy for a data crate's Canvas 2D drawer.
pub struct DrawCarrier<C> {
    send: SyncSender<DrawWork<C>>,
    stopped: Arc<AtomicBool>,
}

impl<C> Drop for DrawCarrier<C> {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
    }
}

impl<C: Send + 'static> DrawCarrier<C> {
    /// Start a drawer for one engine incarnation. The worker owns the data source.
    /// `reply` must post back without blocking or panicking, even after the engine closes.
    /// An unwinding panic stops the executor and fails the current and queued draws.
    /// A panic under the release profile aborts the host. Use a separate process, as
    /// for queries, if the carrier must survive a panic.
    ///
    /// Dropping the proxy does not join the worker. It stops new draws and fails queued
    /// ones when the active call returns. The queue holds at most sixteen items. An
    /// active call has no in-process time limit and cannot be interrupted. A deadline
    /// requires a supervised process. The engine rejects late replies after retirement.
    pub fn start<D: DataSource>(
        data: impl FnOnce() -> D + Send + 'static,
        mut reply: impl FnMut(C, Reply) + Send + 'static,
    ) -> Result<Self, String> {
        let (send, receive) = mpsc::sync_channel(16);
        let stopped = Arc::new(AtomicBool::new(false));
        let worker = Arc::clone(&stopped);
        std::thread::Builder::new()
            .name("exact.draw".into())
            .spawn(move || {
                let mut executor = catch_unwind(AssertUnwindSafe(|| {
                    let data = data();
                    let roster = data.canvas_surfaces().into_iter().collect();
                    (Session::new(data), roster)
                }))
                .ok();
                if executor.is_none() {
                    worker.store(true, Ordering::Release);
                }
                let mut recorders = BTreeMap::new();
                for work in receive {
                    match work {
                        DrawWork::Draw(request) => {
                            let failure = |why| {
                                Err(DrawFailure::Unavailable(format!(
                                    "{}: {why}",
                                    request.surface
                                )))
                            };
                            let result = match executor.as_mut() {
                                Some((session, roster)) if !worker.load(Ordering::Acquire) => {
                                    catch_unwind(AssertUnwindSafe(|| {
                                        record(session, &mut recorders, roster, &request)
                                    }))
                                    .unwrap_or_else(|_| {
                                        worker.store(true, Ordering::Release);
                                        failure("drawer panicked")
                                    })
                                }
                                _ => failure("drawing executor stopped"),
                            };
                            reply(request.capability, Reply::Drawn(result));
                        }
                        DrawWork::Retire(recorder) => {
                            recorders.remove(&recorder);
                        }
                    }
                }
            })
            .map_err(|e| format!("the drawing worker did not start: {e}"))?;
        Ok(Self { send, stopped })
    }

    /// Post without waiting. A full queue returns the work to retry in order.
    /// A disconnected queue returns it so the host can report `DrawFailure::Unavailable`.
    pub fn post(&self, work: DrawWork<C>) -> Result<(), TrySendError<DrawWork<C>>> {
        if self.stopped.load(Ordering::Acquire) {
            return Err(TrySendError::Disconnected(work));
        }
        self.send.try_send(work)
    }
}

fn record<D: DataSource, C>(
    session: &mut Session<D>,
    recorders: &mut BTreeMap<u64, Recorders>,
    roster: &BTreeMap<String, usize>,
    request: &DrawRequest<C>,
) -> Result<DrawList, DrawFailure> {
    let arity = roster
        .get(&request.surface)
        .ok_or_else(|| DrawFailure::UnknownSurface(request.surface.clone()))?;
    let Ok(Value::List(args)) = Value::from_bytes(&request.args) else {
        return Err(DrawFailure::Unavailable(
            "draw arguments are not a list".into(),
        ));
    };
    if args.len() != *arity || (!request.names.is_empty() && request.names.len() != args.len()) {
        return Err(DrawFailure::Drawer(format!(
            "{} expects {arity} arguments, received {}",
            request.surface,
            args.len()
        )));
    }
    let (width, height, scale) = (
        f64::from(request.content.width),
        f64::from(request.content.height),
        request.scale,
    );
    let frame = Frame {
        time: request.time_ms,
        mounted: request.mounted_ms,
        cause: match request.cause {
            DrawCause::Mount => Causes::MOUNT,
            DrawCause::Arguments => Causes::ARGS,
            DrawCause::Geometry => Causes::SIZE,
            DrawCause::Style => Causes::STYLE,
        },
        width,
        height,
        scale,
        pixel_width: (width * scale).round() as u32,
        pixel_height: (height * scale).round() as u32,
    };
    let bytes = draw_request(&exact_runner::DrawRequest {
        canvas: request.recorder,
        generation: request.identity.generation,
        seq: request.identity.version,
        surface: &request.surface,
        args: &args,
        names: &request.names,
        frame,
        current_color: request.environment.current_color.map(|[r, g, b, a]| Rgba {
            r,
            g,
            b,
            a: f64::from(a) / 255.,
        }),
        rtl: request.environment.rtl,
        p3: request.environment.p3,
    })
    .map_err(DrawFailure::Unavailable)?;
    session
        .draw(recorders.entry(request.recorder).or_default(), &bytes)
        .map_err(DrawFailure::Unavailable)?;
    let reply = read_draw_reply(session.output()).map_err(DrawFailure::Unavailable)?;
    if let Some(error) = reply.error {
        recorders.remove(&request.recorder);
        return Err(DrawFailure::Drawer(error));
    }
    Ok(DrawList {
        lists: reply.lists,
        wants_frame: reply.wants_frame,
    })
}
