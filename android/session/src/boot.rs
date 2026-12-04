use crate::App;
use exact_engine_api::*;
use exact_engine_interim::{Capability, Interim, Links};

// The worker's constructor is infallible at the type boundary. Report a boot refusal
// once through its publication slot, then refuse any calls already queued behind boot.
pub(super) struct Boot(Result<Interim, Option<String>>);

impl Boot {
    pub fn from_app(
        app: &App,
        links: Links,
        id: u64,
        viewport: Viewport,
        measure: impl Platform + 'static,
    ) -> Self {
        let start = || {
            if links.requests.is_some() {
                return Err("this Android session cannot deliver capability replies".into());
            }
            let mut engine = Interim::from_plan_inputs::<false>(
                &app.bytes,
                id,
                Box::new(measure),
                viewport,
                links,
            )?;
            engine.open("/").map_err(|why| why.to_string())?;
            Ok(engine)
        };
        Self(start().map_err(Some))
    }
}

// The stand-in used by the hostless Apple session tests.
pub(super) struct Measured;

impl Platform for Measured {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        let unwrapped = text.chars().count() as f32 * size * 0.5;
        Metrics {
            width: unwrapped.min(width),
            height: size * (unwrapped / width).ceil().max(1.),
            baseline: size * 0.8,
        }
    }
}

// Forward only through an admitted engine; a failed boot retains its one diagnostic.
macro_rules! forward {
    ($(fn $name:ident($($arg:ident: $ty:ty),*) -> $out:ty => $closed:expr;)*) => {
        $(fn $name(&mut self, $($arg: $ty),*) -> $out {
            self.0.as_mut().map_or_else(|_| $closed, |engine| engine.$name($($arg),*))
        })*
    };
}

impl Engine for Boot {
    type Capability = Capability;

    fn info(c: &Capability) -> CapabilityInfo {
        Interim::info(c)
    }
    fn run(&mut self) -> Verdict {
        self.0.as_mut().map_or(Verdict::Ended, |e| {
            let verdict = e.run();
            e.forget_turns(e.next_turn_index());
            verdict
        })
    }
    forward! {
        fn post(event: Event) -> Verdict => Verdict::Ended;
        fn sync(q: Question) -> Result<Answered, Verdict> => Err(Verdict::Ended);
        fn resize(viewport: Viewport) -> Verdict => Verdict::Ended;
        fn acknowledge(ack: Acknowledgement) -> Verdict => Verdict::Ended;
        fn refuse(ack: Acknowledgement) -> Verdict => Verdict::Ended;
        fn take_work() -> Vec<Work<Capability>> => vec![];
        fn take_cancelled() -> Vec<Ticket> => vec![];
    }
    fn deliver(&mut self, _: &Capability, _: Reply) -> Verdict {
        Verdict::AppRefused
    }
    fn open(&mut self, _: &str) -> Result<String, Refusal> {
        Err(Refusal {
            reason: exact_location::Reason::Table,
            detail: "open URL is unavailable".into(),
            fix: "create a session on the default route",
        })
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        match &mut self.0 {
            Ok(engine) => engine.take_revision(),
            Err(reason) => reason.take().map_or(Ok(None), Err),
        }
    }
    fn url(&self) -> String {
        self.0.as_ref().map_or_else(|_| String::new(), Engine::url)
    }
    fn turns(&self, from: u64) -> Vec<Turn> {
        self.0.as_ref().map_or_else(|_| vec![], |e| e.turns(from))
    }
}
