//! Android thermal and memory-trim pressure mapping (`LLP 1183.014` N8).

use exact_game_host::Level;

/// Maps Android `AThermalManager` status (`0..=6`) to `exact_game_host::Level`.
/// `0 = NONE`, `1 = LIGHT`, `2 = MODERATE`, `3+ = SEVERE/CRITICAL/EMERGENCY/SHUTDOWN`.
pub fn map_thermal_status(status: i32) -> Level {
    match status {
        ..=0 => Level::Nominal,
        1 => Level::Fair,
        2 => Level::Serious,
        _ => Level::Critical,
    }
}

/// Maps Android `ComponentCallbacks2.TRIM_MEMORY_*` level for API `api_level`.
/// On API 34+, running trim callbacks were removed (memory stays Nominal while visible).
/// On API 33 and below: `TRIM_MEMORY_RUNNING_MODERATE (5)` -> Fair,
/// `TRIM_MEMORY_RUNNING_LOW (10)` -> Serious, `TRIM_MEMORY_RUNNING_CRITICAL (15)` -> Critical.
pub fn map_memory_trim(trim_level: i32, api_level: u32) -> Level {
    if api_level >= 34 {
        return Level::Nominal;
    }
    match trim_level {
        15 => Level::Critical,
        10 => Level::Serious,
        5 => Level::Fair,
        _ => Level::Nominal,
    }
}

/// Tracks both pressure dimensions, retaining the unchanged axis on every update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PressureTracker {
    pub memory: Level,
    pub thermal: Level,
    pub api_level: u32,
}

impl PressureTracker {
    pub fn new(api_level: u32) -> Self {
        Self {
            memory: Level::Nominal,
            thermal: Level::Nominal,
            api_level,
        }
    }

    pub fn on_thermal(&mut self, status: i32) -> (Level, Level) {
        self.thermal = map_thermal_status(status);
        (self.memory, self.thermal)
    }

    pub fn on_trim(&mut self, trim_level: i32) -> (Level, Level) {
        self.memory = map_memory_trim(trim_level, self.api_level);
        (self.memory, self.thermal)
    }

    pub fn on_start(&mut self) -> (Level, Level) {
        self.memory = Level::Nominal;
        (self.memory, self.thermal)
    }
}
