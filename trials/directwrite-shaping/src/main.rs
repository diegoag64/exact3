//! CLI driver for the hostless DirectWrite step-16 qualification trial.

use directwrite_shaping::{
    corpus::{load_chrome_corpus, shaping_probes, RECORDED_BREAKS},
    qualify::run_qualification,
};
use std::env;
use std::fs;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let json = args.iter().any(|a| a == "--json");
    let max_paragraphs: usize = args
        .windows(2)
        .find(|w| w[0] == "--max-paragraphs")
        .and_then(|w| w[1].parse().ok())
        .unwrap_or(24);
    let font_bytes = args
        .windows(2)
        .find(|w| w[0] == "--font-file")
        .map(|w| fs::read(&w[1]).expect("read --font-file"));

    let mut paragraphs = load_chrome_corpus(RECORDED_BREAKS);
    paragraphs.truncate(max_paragraphs);
    let probes = shaping_probes();

    let report = run_selected(&paragraphs, &probes, font_bytes.as_deref())
        .expect("qualification run failed");

    if json {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    } else {
        println!("Shaper: {}", report.shaper);
        println!("Invariants hold: {}", report.invariants_hold);
        println!(
            "Chrome corpus ({} paragraphs, {} opportunities): {} missing, {} extra ({} us)",
            report.corpus.paragraphs_tested,
            report.corpus.chrome_opportunities,
            report.corpus.missing_opportunities,
            report.corpus.extra_opportunities,
            report.corpus.elapsed_us
        );
        for p in &report.probes {
            println!(
                "  probe {:<28} runs={} glyphs={} safe={:.0}% break={:?} edit={:?} fresh_match={} var={} fonts={:?}",
                p.id,
                p.run_count,
                p.glyph_count,
                p.safe_cluster_ratio * 100.0,
                p.break_action,
                p.edit_action,
                p.edit_matches_fresh,
                p.variable_axes_applied,
                p.resolved_fonts
            );
        }
        if !report.required_fallbacks.is_empty() {
            println!("Required E6 fallbacks:");
            for item in &report.required_fallbacks {
                println!("  - {item}");
            }
        }
    }

    let failed_probe = report.probes.iter().find(|p| !p.edit_matches_fresh);
    if !report.invariants_hold || report.corpus.missing_opportunities > 0 || failed_probe.is_some()
    {
        eprintln!(
            "directwrite-shaping qualification failed: invariants={}, missing={}, failed_probe={:?}",
            report.invariants_hold,
            report.corpus.missing_opportunities,
            failed_probe.map(|p| &p.id)
        );
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn run_selected(
    paragraphs: &[directwrite_shaping::corpus::CorpusParagraph],
    probes: &[directwrite_shaping::corpus::ShapingProbe],
    font_bytes: Option<&[u8]>,
) -> Result<directwrite_shaping::qualify::QualificationReport, String> {
    let mut shaper = directwrite_shaping::dwrite::DirectWriteShaper::new()?;
    run_qualification(&mut shaper, paragraphs, probes, font_bytes)
}

#[cfg(not(windows))]
fn run_selected(
    paragraphs: &[directwrite_shaping::corpus::CorpusParagraph],
    probes: &[directwrite_shaping::corpus::ShapingProbe],
    font_bytes: Option<&[u8]>,
) -> Result<directwrite_shaping::qualify::QualificationReport, String> {
    let mut shaper = directwrite_shaping::qualify::SyntheticDirectWriteShaper::default();
    run_qualification(&mut shaper, paragraphs, probes, font_bytes)
}
