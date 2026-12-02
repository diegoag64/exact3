/// The most instructions the kernel retires for one unit of system time. 2,400 brackets
/// that touched, or wired and touched, 16 to 4,096 fresh pages on arm64 macOS read 321
/// to 909 a unit, and a walk over pages the kernel had taken back read 61 to 262.
pub const KERNEL_A_UNIT: u64 = 909;
/// The system time by which a reading may exceed its bracket's own before it is
/// disturbed, in the units of the process's record (125/3 ns on arm64). The kernel
/// retired 61 to 262 instructions a unit on the readings that chose it, so 400 units
/// hold about 100,000 instructions.
pub const DISTURBED: u64 = 400;
/// A longer reading may exceed its bracket's own by one unit for this many of its
/// instructions: under 1% of the reading, where `NOISE` is 5%.
const INSTRUCTIONS_A_UNIT: u64 = 25_000;
pub fn disturbed(instructions: u64, system: u64, own: u64) -> bool {
    system - own > DISTURBED.max(instructions / INSTRUCTIONS_A_UNIT)
}

pub fn own_instructions(instructions: u64, system: u64, own: u64) -> u64 {
    instructions.saturating_sub(KERNEL_A_UNIT * (system - own))
}

/// One reading of a call that is past the bound as the counter gave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crossing {
    /// Which of the call's readings, in the order they were taken.
    pub reading: usize,
    pub raw: u64,
    /// The most the kernel can have retired of it: `KERNEL_A_UNIT` for each unit of
    /// system time above the bracket's own.
    pub allowance: u64,
    /// The reading less the allowance: the least the call itself retired.
    pub adjusted: u64,
}

/// The readings of one call, each `(instructions, system time)`, that are past `bound`
/// raw, and whether the call is resolved. The allowance shows what a reading cannot
/// refuse; it does not show that the call is under the bound. A call that crossed raw on
/// any reading is resolved by a reading under the bound raw, which no allowance lowered;
/// without one nothing was read of it, and it is no pass.
pub fn crossings(readings: &[(u64, u64)], bound: u64) -> (Vec<Crossing>, bool) {
    let own = readings.iter().map(|r| r.1).min().unwrap_or(0);
    let over = readings.iter().enumerate().filter(|(_, r)| r.0 > bound);
    let crossed = |(reading, &(raw, system)): (usize, &(u64, u64))| Crossing {
        reading,
        raw,
        allowance: KERNEL_A_UNIT * (system - own),
        adjusted: own_instructions(raw, system, own),
    };
    let crossed: Vec<Crossing> = over.map(crossed).collect();
    let resolved = crossed.is_empty() || readings.iter().any(|r| r.0 <= bound);
    (crossed, resolved)
}

/// One line a crossing: the call, the reading, the raw count, the allowance, the
/// adjusted figure, and the readings of the same call under the bound raw.
pub fn report(call: &str, readings: &[(u64, u64)], bound: u64, cold: Option<usize>) -> usize {
    let (crossed, resolved) = crossings(readings, bound);
    let under = readings.iter().filter(|r| r.0 <= bound).map(|r| r.0);
    let under: Vec<u64> = under.collect();
    for c in &crossed {
        let pass = match cold {
            Some(cold) if cold == c.reading => "the cold pass".to_string(),
            _ => format!("pass {}", c.reading + 1),
        };
        println!(
            "CROSSING {call} on {pass}: raw {} allowance {} adjusted {}; {}",
            c.raw,
            c.allowance,
            c.adjusted,
            if resolved {
                format!("under the bound raw on its other readings {under:?}")
            } else {
                "UNRESOLVED, no reading of it is under the bound raw".to_string()
            }
        );
    }
    crossed.len()
}
