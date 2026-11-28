#[cfg(unix)]
#[path = "store_probe/barriers.rs"]
mod barriers;
#[cfg(unix)]
#[path = "store_probe/cache.rs"]
mod cache;

#[cfg(unix)]
include!("../tests/comparison/shared.rs");

#[cfg(unix)]
use std::path::Path;

#[cfg(unix)]
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [directory, mode, case, layout] if matches!(mode.as_str(), "barrier" | "loaded") => {
            barriers::run(Path::new(directory), case, layout, mode == "loaded");
        }
        [directory, mode, backend, shape, run, choice @ ..]
            if matches!(mode.as_str(), "store" | "maintenance") && choice.len() <= 1 =>
        {
            assert!(
                choice.is_empty() || shape != "collections",
                "collections do not edit byte-store values"
            );
            let edits = values::EditKind::argument(choice.first().map(String::as_str));
            store(
                Path::new(directory),
                mode,
                backend,
                shape,
                run.parse().unwrap(),
                edits,
            );
        }
        _ => panic!(
            concat!(
                "usage: store-probe DIRECTORY barrier|loaded CASE LAYOUT\n",
                "       store-probe DIRECTORY store|maintenance files|native|sqlite SHAPE SESSION [edits=KIND]\n",
                "{}\n",
                "Store output is JSON Lines. The strict-100 phases report ranks, totals, kinds, batches and calls, in that order.\n",
                "Times are nanoseconds. Reply starts before batch classification. Offer includes time outside maintenance calls.\n",
                "I/O counts write bytes, file barriers and directory syncs. A call's kind covers its full time and I/O.\n",
                "Native floor and tail work can share a call with another job. Other includes log freezes and unpublished work.\n",
                "edit-rest and fill-rest add summaries and service calls for the final drain."
            ),
            values::EditKind::USAGE
        ),
    }
}

#[cfg(unix)]
fn store(root: &Path, mode: &str, backend: &str, shape: &str, run: usize, edits: values::EditKind) {
    assert!(
        matches!(
            shape,
            "1000" | "64000" | "512000" | "mixed-3000" | "mixed" | "collections"
        ),
        "unknown store shape: {shape}"
    );
    let temporary = tempfile::tempdir_in(root).unwrap();
    let probe = match mode {
        "store" => "probe",
        "maintenance" if shape != "collections" => "probe-maintenance",
        _ => panic!("maintenance needs a byte-store shape"),
    };
    crate::workload::dispatch(probe, backend, shape, run, temporary.path(), edits);
    #[cfg(target_os = "android")]
    {
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let peak = status
            .lines()
            .find_map(|line| line.strip_prefix("VmHWM:"))
            .unwrap();
        let kib = peak.split_whitespace().next().unwrap();
        println!(
            r#"{{"kind":"rss","backend":"{backend}","shape":"{shape}","session":{run},"kib":{kib}}}"#
        );
    }
    temporary.close().unwrap();
}

#[cfg(not(unix))]
fn main() {
    panic!("the store probe requires Unix positioned I/O");
}
