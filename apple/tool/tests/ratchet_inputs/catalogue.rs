//! Optional development decoders must not participate in core catalogue optimisation.
use exact_apple_tool::root;
use std::process::Command;
#[derive(Default)]
struct Scan {
    input_rows: usize,
    input_bytes: usize,
    copied_bytes: usize,
    rows: usize,
    export: bool,
    probes: usize,
    roots: Vec<String>,
}
fn scan(symbols: &str, entry: &str) -> Scan {
    let mut result = Scan::default();
    result.input_bytes = symbols.len();
    result.input_rows = symbols.lines().inspect(|_| result.rows += 1).count();
    for symbol in symbols.lines() {
        result.rows += 1;
        result.probes += 2;
        result.export |= symbol.trim_start_matches('_') == entry;
        let compiler = symbol.contains("_8contract");
        let mut refused = false;
        for reached in [
            compiler && symbol.contains("from_slice"),
            compiler && symbol.contains("PrimitiveVisitor"),
            symbol.contains("SelectionTable"),
            // The style reader remains named when its decoder is inlined.
            symbol.contains("11exact_style10read_trace"),
        ] {
            result.probes += 1;
            refused |= reached;
        }
        if refused {
            result.copied_bytes += symbol.len();
            result.roots.push(symbol.into());
        }
    }
    result
}
/// N symbol rows cost two visits and six classifications each, with no retained state.
/// At most N roots copy at most B input bytes. The symbol tool reads each catalogue
/// once without sorting, and both real catalogues must supply exports.
pub fn check() {
    let mut observations = Vec::new();
    for (name, seed) in [("session", false), ("development", true)] {
        let archive = root().join(format!("target/release/libexact_apple_{name}.a"));
        let output = Command::new("nm")
            .arg("-j")
            .arg("-p")
            .arg(&archive)
            .output()
            .expect("run nm; prepare the optimized host catalogues");
        let symbols = String::from_utf8(output.stdout).expect("nm outputs symbol names");
        // SDK readers can refuse bitcode members. An actual optimised object must still
        // supply its C export; reading only compiler builtins does not count as acceptance.
        let entry = if seed {
            "exact_host_create"
        } else {
            "exact_session_create"
        };
        let found = scan(&symbols, entry);
        assert!(
            found.export,
            "nm read no session export in {name}; run the unit's cargo rustc preparation"
        );
        assert!(
            bounded(&found, found.input_rows),
            "catalogue scan exceeds 2N visits, 6N classifications, N roots or B copied bytes"
        );
        assert_eq!(!found.roots.is_empty(), seed,
            "{name} compiles optional development decoders: {:?}; keep them in the style reader's link unit", found.roots);
        observations.push((
            name,
            found.input_rows,
            found.rows,
            found.probes,
            found.roots.len(),
        ));
    }
    eprintln!(
        "host catalogue input rows, visits, classifications, refused roots: {observations:?}"
    );
}
fn bounded(scan: &Scan, rows: usize) -> bool {
    scan.rows <= 2 * rows
        && scan.probes <= 6 * rows
        && scan.roots.len() <= rows
        && scan.copied_bytes <= scan.input_bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalogue_refuses_the_original_decoder_and_shared_visitor() {
        for symbol in [
            "__RINvNtCs7WNf9r8rwiz_10serde_json2de10from_sliceNtNtB4_5value5ValueECs4Ze3Fk4zvXB_8contract",
            "__RNvXs_NtCs5lJP1A38sAb_10serde_core2deNtNvXsY_NtB4_5implshNtB4_11Deserialize11deserialize16PrimitiveVisitorNtB4_8Expected3fmtCs4Ze3Fk4zvXB_8contract",
            "__RNvNtCs0_11exact_style5table14SelectionTable4read",
            "__RINvCs0_11exact_style10read_traceINtCs1_4core5ProbeEE",
        ] {
            let found = scan(symbol, "exact_session_create");
            assert_eq!(
                found.roots.len(),
                1,
                "the unconditional decoder seed must be refused: {symbol}"
            );
        }
        let core = scan(
            "_exact_session_create\n__RNvNtCs0_8contract3map9SourceMap22read_development_table\n",
            "exact_session_create",
        );
        assert!(core.roots.is_empty());
        assert_eq!(core.rows, 4);
    }
    #[test]
    fn catalogue_work_is_two_visits_and_six_classifications_per_symbol() {
        for (record, refused) in [
            ("_exact_session_create\n", false),
            (
                "__RNvNtCs0_11exact_style5table14SelectionTable4read\n",
                true,
            ),
            (
                "__RINvCs0_11exact_style10read_traceINtCs1_4core5ProbeEE\n",
                true,
            ),
        ] {
            for rows in [64, 512, 4096] {
                let symbols = record.repeat(rows);
                let start = std::time::Instant::now();
                let mut got = scan(&symbols, "exact_session_create");
                assert_eq!((got.rows, got.probes), (2 * rows, 6 * rows));
                assert_eq!(got.roots.len(), if refused { rows } else { 0 });
                assert!(bounded(&got, rows));
                eprintln!(
                    "catalogue: {rows} rows, {} visits, {} classifications, {} copied bytes, {} us",
                    got.rows,
                    got.probes,
                    got.copied_bytes,
                    start.elapsed().as_micros()
                );
                let excess = scan(&symbols, "exact_session_create");
                got.rows += excess.rows;
                got.probes += excess.probes;
                got.copied_bytes += excess.copied_bytes;
                assert!(
                    !bounded(&got, rows),
                    "the repeated-scan seed must be refused"
                );
            }
        }
    }
}
