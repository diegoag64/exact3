use std::{fs, process::Command};

struct Seed {
    name: &'static str,
    test: &'static str,
    from: &'static str,
    to: &'static str,
    words: &'static str,
}

const SEEDS: &[Seed] = &[
    Seed {
        name: "one_queue",
        test: "read_passes_waiting_write_and_held_reply",
        from: "if let Some(request) = self.reads.pop_front()",
        to: "if let Some(request) = self.writes.is_empty().then(|| self.reads.pop_front()).flatten()",
        words: "read waited behind a heavy write",
    },
    Seed {
        name: "stale",
        test: "busy_retry_reads_the_head_again",
        from: "if !light_only && self.retry && self.head > 0",
        to: "if !light_only && self.retry && 0 > self.head",
        words: "retry accepted stale prepared bytes",
    },
    Seed {
        name: "light",
        test: "light_passes_bulk_at_the_exact_packet_bound",
        from: "if light_only && bytes.len() > 4096",
        to: "if light_only && bytes.len() > 4097",
        words: "4097-byte packet passed the held reply",
    },
    Seed {
        name: "queued_barrier",
        test: "barrier_passes_above_the_share",
        from: "if let Some(request) = self.reads.pop_front()",
        to: "if let Some(request) = (!self.reads.front().is_some_and(|next| next.kind == Kind::Barrier && !self.writes.is_empty())).then(|| self.reads.pop_front()).flatten()",
        words: "strict barrier waited above five sixths",
    },
    Seed {
        name: "over_cap",
        test: "cap_prices_distinct_log_entries_before_commit",
        from: "if record > CAP",
        to: "if record > CAP + 1",
        words: "1,048,577 log bytes accepted",
    },
    Seed {
        name: "scan",
        test: "blocked_requests_are_not_visited_by_a_read",
        from: "Kind::Read => store.read(&request.bytes),",
        to: "Kind::Read => { for _ in &self.writes { store.read(&request.bytes); } store.read(&request.bytes) },",
        words: "a read visited retained requests",
    },
];

fn mutate(text: &str, seed: &Seed) -> String {
    assert_eq!(
        text.matches(seed.from).count(),
        1,
        "{} seed anchor",
        seed.name
    );
    text.replace(seed.from, seed.to)
}

#[test]
#[ignore = "compiles out-of-band mutants"]
fn seeded_native_checks_refuse_each_named_fault() {
    let path = std::env::temp_dir().join(format!("exact-collection-seeds-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    struct Remove(std::path::PathBuf);
    impl Drop for Remove {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _guard = Remove(path.clone());
    let original = include_str!("../src/queue.rs");
    let tests = include_str!("queue.rs").replace("exact_collection_host::queue", "self::queue");
    let mut harness = String::new();
    for seed in SEEDS {
        let (queue, test) = if seed.name == "stale" || seed.name == "light" {
            (original.into(), mutate(&tests, seed))
        } else {
            (mutate(original, seed), tests.clone())
        };
        harness.push_str(&format!(
            "mod {} {{ mod queue {{ {} }} {} }}\n",
            seed.name, queue, test
        ));
    }
    fs::write(path.join("seeded.rs"), harness).unwrap();
    let built = Command::new("rustc")
        .current_dir(&path)
        .args(["--edition=2021", "--test", "seeded.rs", "-o", "seeded"])
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "seed did not compile: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    for seed in SEEDS {
        let case = format!("{}::{}", seed.name, seed.test);
        let rejected = Command::new(path.join("seeded"))
            .args(["--exact", &case])
            .output()
            .unwrap();
        let output = String::from_utf8_lossy(&rejected.stdout);
        assert!(
            !rejected.status.success() && output.contains(seed.words),
            "{case}: {output}"
        );
        eprintln!("{}: {}", seed.name, seed.words);
    }
}
