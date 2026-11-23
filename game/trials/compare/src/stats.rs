//! Quartiles of a sample, and the lines a reading is written in.

use std::collections::BTreeMap;

/// The first quartile, the median and the third quartile, each the sample's
/// element at that rank (rounded), so a reported value is one that was read.
pub fn quartiles(values: &[f64]) -> [f64; 3] {
    assert!(!values.is_empty(), "a quartile of no values");
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    [at(0.25), at(0.5), at(0.75)]
}

pub fn median(values: &[f64]) -> f64 {
    quartiles(values)[1]
}

/// A reading's lines, `name value…`, by name.
pub type Lines = BTreeMap<String, Vec<f64>>;

pub fn parse(text: &str) -> Lines {
    let mut out = Lines::new();
    for line in text.lines() {
        let mut words = line.split_whitespace();
        let Some(name) = words.next() else { continue };
        let values = words.filter_map(|w| w.parse().ok()).collect();
        out.insert(name.to_string(), values);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quartiles_are_values_of_the_sample() {
        let v: Vec<f64> = (1..=9).map(f64::from).rev().collect();
        assert_eq!(quartiles(&v), [3.0, 5.0, 7.0]);
        assert_eq!(median(&[4.0, 1.0]), 4.0);
    }
}
