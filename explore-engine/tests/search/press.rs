use exact_model::{Call, Command, Observation, PressMode, SyncCall, Verdict};

pub const MODEL_CAPACITY: usize = 8;
pub const ENGINE_CAPACITY: usize = 16;
pub const CAPACITY: &str = "posted-press-queue-capacity";
pub const SYNC_GAP: &str = "no-synchronous-press-receiver";

pub fn call(command: &Command) -> Option<Call> {
    match *command {
        Command::Call {
            call: call @ (Call::Posted | Call::Sync(SyncCall::Press)),
            ..
        } => Some(call),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    PostedCapacity,
    RunningFull,
    SuspendedFull,
    SuspendedRoom,
}

impl Cell {
    pub fn name(self) -> &'static str {
        match self {
            Self::PostedCapacity => CAPACITY,
            Self::RunningFull | Self::SuspendedFull | Self::SuspendedRoom => SYNC_GAP,
        }
    }

    pub fn full_sync(self) -> bool {
        matches!(self, Self::RunningFull | Self::SuspendedFull)
    }

    fn engine(self) -> Verdict {
        match self {
            Self::PostedCapacity => Verdict::Queued,
            Self::RunningFull | Self::SuspendedFull => Verdict::QueueFull,
            Self::SuspendedRoom => Verdict::Suspended,
        }
    }
}

pub fn compare(
    mode: PressMode,
    call: Call,
    model_before: &Observation,
    engine_before: &Observation,
    model: Verdict,
    engine: Verdict,
) -> Result<Option<Cell>, String> {
    use Verdict::{Accepted, QueueFull, Queued};

    let posted = call == Call::Posted || mode == PressMode::Posted;
    let engine_queued = engine_before.queued.len();
    let cell = match (
        posted,
        model_before.suspended,
        engine_before.suspended,
        model,
    ) {
        (true, _, _, QueueFull)
            if model_before.queued.len() == MODEL_CAPACITY && engine_queued < ENGINE_CAPACITY =>
        {
            Some(Cell::PostedCapacity)
        }
        (false, false, false, Accepted) if engine_queued == ENGINE_CAPACITY => {
            Some(Cell::RunningFull)
        }
        (false, true, true, Queued) if engine_queued == ENGINE_CAPACITY => {
            Some(Cell::SuspendedFull)
        }
        (false, true, true, Queued) if engine_queued < ENGINE_CAPACITY => Some(Cell::SuspendedRoom),
        _ => None,
    };
    let expected = cell.map_or(model, Cell::engine);
    if engine != expected {
        let case = cell.map_or("press verdict", Cell::name);
        return Err(format!(
            "{case}: engine reported {engine:?}, expected {expected:?} (model {model:?}, model queue {}, engine queue {engine_queued})",
            model_before.queued.len()
        ));
    }
    Ok(cell)
}

pub fn recorded_pair(
    mode: PressMode,
    call: Call,
    model_before: &Observation,
    engine_before: &Observation,
    kind: &str,
) -> Option<Cell> {
    let (model, engine) = match kind {
        "verdict/QueueFull/Queued" => (Verdict::QueueFull, Verdict::Queued),
        "verdict/Accepted/QueueFull" => (Verdict::Accepted, Verdict::QueueFull),
        "verdict/Queued/QueueFull" => (Verdict::Queued, Verdict::QueueFull),
        "verdict/Queued/Suspended" => (Verdict::Queued, Verdict::Suspended),
        _ => return None,
    };
    compare(mode, call, model_before, engine_before, model, engine)
        .ok()
        .flatten()
}
