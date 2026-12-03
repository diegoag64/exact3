use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct TimeSummaryUs {
    pub min: f64,
    pub p50: f64,
    pub p95: f64,
    pub max: f64,
    pub mean: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct CountSummary {
    pub min: u64,
    pub p50: u64,
    pub p95: u64,
    pub max: u64,
    pub mean: f64,
}

/// Nearest-rank percentile on a nonempty sorted slice (`p` in 1..=100).
pub fn percentile_u64(sorted: &[u64], p: usize) -> u64 {
    assert!(!sorted.is_empty(), "percentile over empty sample");
    let n = sorted.len();
    let rank = (p * n).div_ceil(100);
    sorted[rank.saturating_sub(1).min(n - 1)]
}

pub fn summarize_ns_as_us(samples_ns: &[u64]) -> TimeSummaryUs {
    let mut sorted = samples_ns.to_vec();
    sorted.sort_unstable();
    let mean_ns = samples_ns.iter().map(|&x| x as f64).sum::<f64>() / samples_ns.len() as f64;
    TimeSummaryUs {
        min: round3(sorted[0] as f64 / 1_000.0),
        p50: round3(percentile_u64(&sorted, 50) as f64 / 1_000.0),
        p95: round3(percentile_u64(&sorted, 95) as f64 / 1_000.0),
        max: round3(*sorted.last().unwrap() as f64 / 1_000.0),
        mean: round3(mean_ns / 1_000.0),
    }
}

pub fn summarize_per_row_us(samples_ns: &[u64], rows_per_step: &[usize]) -> TimeSummaryUs {
    let mut per_row_ns: Vec<u64> = samples_ns
        .iter()
        .zip(rows_per_step.iter())
        .map(|(&ns, &rows)| if rows > 0 { ns / rows as u64 } else { ns })
        .collect();
    per_row_ns.sort_unstable();
    let mean_ns = samples_ns
        .iter()
        .zip(rows_per_step.iter())
        .map(|(&ns, &rows)| ns as f64 / (rows.max(1) as f64))
        .sum::<f64>()
        / samples_ns.len() as f64;
    TimeSummaryUs {
        min: round3(per_row_ns[0] as f64 / 1_000.0),
        p50: round3(percentile_u64(&per_row_ns, 50) as f64 / 1_000.0),
        p95: round3(percentile_u64(&per_row_ns, 95) as f64 / 1_000.0),
        max: round3(*per_row_ns.last().unwrap() as f64 / 1_000.0),
        mean: round3(mean_ns / 1_000.0),
    }
}

pub fn summarize_counts(samples: &[u64]) -> Option<CountSummary> {
    if samples.is_empty() {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let mean = samples.iter().map(|&x| x as f64).sum::<f64>() / samples.len() as f64;
    Some(CountSummary {
        min: sorted[0],
        p50: percentile_u64(&sorted, 50),
        p95: percentile_u64(&sorted, 95),
        max: *sorted.last().unwrap(),
        mean: round3(mean),
    })
}

pub fn round3(v: f64) -> f64 {
    (v * 1_000.0).round() / 1_000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_rank_percentiles_match_expected_indices() {
        let xs: Vec<u64> = (1..=200).collect();
        assert_eq!(percentile_u64(&xs, 50), 100);
        assert_eq!(percentile_u64(&xs, 95), 190);
        assert_eq!(percentile_u64(&xs, 100), 200);
        let summary = summarize_ns_as_us(&xs.iter().map(|&v| v * 1_000).collect::<Vec<_>>());
        assert_eq!(summary.min, 1.0);
        assert_eq!(summary.p50, 100.0);
        assert_eq!(summary.p95, 190.0);
        assert_eq!(summary.max, 200.0);
        assert_eq!(summary.mean, 100.5);
    }
}
