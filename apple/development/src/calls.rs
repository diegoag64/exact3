use super::{c_void, json, slice, Engine, Session, Ticket, Verdict};
use crate::calls_wire::{
    AppCallExchange, AppCallInspection, AppCallRecord, AppCallRequest,
    AppCalls as AppCallRequestWire,
};
#[cfg(exact_apple_canvas)]
use exact_apple_session::canvas::Interim as CallEngine;
use exact_engine_api::{Call, Calls as _, Reply};
use exact_engine_interim::Calling;
#[cfg(exact_apple_canvas)]
type Source = exact_apple_session::canvas::InputSource;
#[cfg(not(exact_apple_canvas))]
type Source = super::ResidentSource;
#[cfg(not(exact_apple_canvas))]
type CallEngine = Calling<Source>;
type Capability = <CallEngine as Engine>::Capability;

fn calling(engine: &CallEngine) -> &Calling<Source> {
    #[cfg(exact_apple_canvas)]
    return engine.calling();
    #[cfg(not(exact_apple_canvas))]
    engine
}
use std::collections::BTreeMap;

#[derive(Default)]
struct AppCalls {
    output: String,
    last: Option<(AppCallRequestWire, String)>,
    held: BTreeMap<Ticket, Held>,
    next_turn: u64,
    seed_scan: bool,
}

struct Held {
    capability: Capability,
    target: String,
    source: String,
    settled: Option<Settlement>,
}

enum Settlement {
    Accepted(String),
    Refused,
    Cancelled,
}

impl Settlement {
    fn message(&self) -> &str {
        match self {
            Self::Accepted(status) => status,
            Self::Refused => "delivery refused; inspect the turn",
            Self::Cancelled => "cancelled",
        }
    }
}

impl AppCalls {
    fn new() -> Self {
        let mut args = std::env::args();
        let seed_scan = args.find(|arg| arg == "--host-seed").is_some()
            && args.next().as_deref() == Some("app-calls-scan-history");
        Self {
            seed_scan,
            ..Self::default()
        }
    }

    fn exchange(
        &mut self,
        s: &mut Session,
        request: &AppCallRequest,
    ) -> Result<AppCallExchange, String> {
        let engine = &mut s.engine()?.engine;
        let mut result = AppCallExchange::default();
        match request {
            AppCallRequest::Inspect => {
                result.inspection = Some(AppCallInspection {
                    calls: self.records(),
                    turns: engine.turns(0),
                });
                return Ok(result);
            }
            AppCallRequest::Take => {}
            AppCallRequest::Deliver { capability, reply } => {
                result.work.keys += 1;
                let held = self
                    .held
                    .get_mut(&capability.ticket)
                    .filter(|held| CallEngine::info(&held.capability) == *capability);
                let verdict = held.map_or(Verdict::UnknownCapability, |held| {
                    held.deliver(engine, reply.clone())
                });
                result.verdict = Some(verdict);
                if !matches!(verdict, Verdict::Accepted | Verdict::CommitRefused) {
                    return Ok(result);
                }
            }
        }
        let released = engine
            .take_calls()
            .into_iter()
            .map(
                |Call {
                     capability,
                     target,
                     source,
                     args,
                 }| {
                    let info = CallEngine::info(&capability);
                    self.held.insert(
                        info.ticket,
                        Held {
                            capability,
                            target: target.clone(),
                            source: source.clone(),
                            settled: None,
                        },
                    );
                    result.work.keys += 1;
                    Call {
                        capability: info,
                        target,
                        source,
                        args,
                    }
                },
            )
            .collect::<Vec<_>>();
        // The HTTP loader drains its own cancellations. App calls read the committed suffix.
        for turn in calling(engine).call_turns(self.next_turn) {
            self.next_turn = turn.index + 1;
            result.work.turns += 1;
            for &ticket in &turn.cancelled {
                result.work.keys += 1;
                if let Some(held) = self.held.get_mut(&ticket) {
                    held.settled = Some(Settlement::Cancelled);
                    result.cancelled.push(ticket);
                }
            }
        }
        result.work.keys += released.len();
        result.released = released
            .into_iter()
            .filter(|call| self.held[&call.capability.ticket].settled.is_none())
            .collect();
        result.work.ticket_visits = calling(engine)
            .source()
            .map_or(0, |source| source.take_ticket_visits(self.seed_scan));
        Ok(result)
    }

    fn records(&self) -> Vec<AppCallRecord> {
        self.held
            .iter()
            .map(|(&ticket, held)| AppCallRecord {
                ticket,
                target: held.target.clone(),
                source: held.source.clone(),
                settled: held
                    .settled
                    .as_ref()
                    .map(|settled| settled.message().into()),
            })
            .collect()
    }
}

impl Held {
    fn deliver<E: Engine<Capability = Capability>>(
        &mut self,
        engine: &mut E,
        reply: Reply,
    ) -> Verdict {
        if let Some(settled) = &self.settled {
            return match settled {
                Settlement::Cancelled => Verdict::Cancelled,
                Settlement::Accepted(_) | Settlement::Refused => Verdict::Consumed,
            };
        }
        let status = match &reply {
            Reply::Called(Ok(_)) => "answered".into(),
            Reply::Called(Err(failure)) => failure.message.clone(),
            _ => "reply is not an app call".into(),
        };
        let verdict = engine.deliver(&self.capability, reply);
        match verdict {
            Verdict::Accepted => self.settled = Some(Settlement::Accepted(status)),
            Verdict::CommitRefused => self.settled = Some(Settlement::Refused),
            _ => {}
        }
        verdict
    }
}

/// The development listener owns one call state until it closes.
#[no_mangle]
extern "C" fn exact_app_calls_create() -> *mut c_void {
    Box::into_raw(Box::new(AppCalls::new())).cast()
}

/// # Safety
/// The state is an unfreed return from create.
#[no_mangle]
unsafe extern "C" fn exact_app_calls_free(raw: *mut c_void) {
    drop(Box::from_raw(raw.cast::<AppCalls>()));
}

/// # Safety
/// The state and session are exclusive on main. Bytes are readable and count writable.
/// The result is borrowed until the next exchange or free.
#[no_mangle]
unsafe extern "C" fn exact_app_calls_exchange(
    raw: *mut c_void,
    session: *mut c_void,
    bytes: *const u8,
    len: usize,
    abort_delivery: bool,
    count: *mut usize,
) -> *const u8 {
    let calls = &mut *raw.cast::<AppCalls>();
    let request = serde_json::from_slice::<AppCallRequestWire>(slice::from_raw_parts(bytes, len))
        .map_err(|_| "an app-call exchange must be a separate listener request".to_string());
    let respond = || {
        let request = request?;
        if let Some((last, output)) = &calls.last {
            if request == *last {
                *count = output.len();
                return Ok(output.as_ptr());
            }
        }
        let next = calls.last.as_ref().map_or(1, |(last, _)| last.seq + 1);
        if request.seq != next {
            return Err(format!(
                "app-call exchange {} arrived where {next} was due",
                request.seq
            ));
        }
        if abort_delivery && matches!(request.app_calls, AppCallRequest::Deliver { .. }) {
            return Err("app-call delivery aborted before commit".into());
        }
        let batch = calls.exchange(&mut *session.cast::<Session>(), &request.app_calls)?;
        let output = json!({"seq": request.seq, "appCalls": batch}).to_string();
        *count = output.len();
        let bytes = output.as_ptr();
        calls.last = Some((request, output));
        Ok(bytes)
    };
    match respond() {
        Ok(bytes) => bytes,
        Err(error) => {
            calls.output = json!({"error": error}).to_string();
            *count = calls.output.len();
            calls.output.as_ptr()
        }
    }
}

pub(super) trait PressTurns {
    fn press_turns(&self) -> PressTurn<'_>;
}

pub(super) struct PressTurn<'a>(Option<&'a exact_engine_api::Turn>);

impl<'a> PressTurn<'a> {
    pub fn pop(&mut self) -> Option<&'a exact_engine_api::Turn> {
        self.0.take()
    }
}

impl PressTurns for exact_loader::Loaded<CallEngine> {
    fn press_turns(&self) -> PressTurn<'_> {
        PressTurn(calling(&self.engine).latest_turn())
    }
}

#[cfg(all(test, not(exact_apple_canvas)))]
#[test]
fn resident_app_calls_keep_their_captured_input_source() {
    use exact_engine_interim::CapturedAppSources;

    let _: fn(&CallEngine) -> &Calling<CapturedAppSources<true, true>> = calling;
}
