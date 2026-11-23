//! The readings kept beside the timings (`readings.txt`): each cell's time
//! at the base a lane started from and at the last lane's end, read on the
//! machine and date the file names. A cell is printed beside them, marked
//! where it is more than a tenth slower than either. Times are noisy: read a
//! mark again before believing it, and compare only runs on one machine.

const KEPT: &str = include_str!("readings.txt");

/// The kept readings of a cell, in milliseconds: base, then last.
fn kept(cell: &str) -> Option<(f64, f64)> {
    KEPT.lines().filter(|l| !l.starts_with('#')).find_map(|l| {
        let mut parts = l.split_whitespace();
        (parts.next()? == cell).then_some(())?;
        Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
    })
}

/// A cell's time in milliseconds, beside its kept readings and the ratio to
/// each; `SLOWER` where it is past either by more than a tenth.
pub fn beside(cell: &str, ms: f64) -> String {
    let Some((base, last)) = kept(cell) else {
        return format!("{cell:<34} {ms:>9.3}   (no kept reading)");
    };
    let (b, l) = (ms / base, ms / last);
    let mark = if b > 1.1 || l > 1.1 { "  SLOWER" } else { "" };
    format!("{cell:<34} {ms:>9.3}   base {base:>8.3} x{b:.2}   last {last:>8.3} x{l:.2}{mark}")
}

/// The machine and date the kept readings were read on.
pub fn header() -> &'static str {
    KEPT.lines().next().unwrap_or("")
}
