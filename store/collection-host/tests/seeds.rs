use std::{fs, process::Command};

struct Remove(std::path::PathBuf);

impl Drop for Remove {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Seed {
    name: &'static str,
    test: &'static str,
    edits: &'static [(&'static str, &'static str)],
    words: &'static str,
}

const SEEDS: &[Seed] = &[
    Seed {
        name: "one_queue",
        test: "read_passes_waiting_write_and_held_reply",
        edits: &[
            ("if self.closing || !waiting", "if self.writes.is_empty() && (self.closing || !waiting"),
            ("self.read_run < READS_BEFORE_SERVICE {", "self.read_run < READS_BEFORE_SERVICE) {"),
        ],
        words: "read waited behind a heavy write",
    },
    Seed {
        name: "stale",
        test: "busy_retry_reads_the_head_again",
        edits: &[
            ("retries: VecDeque<Request>", "retries: VecDeque<(Request, R)>"),
            ("let request = self\n                    .retries", "let (request, stale) = self\n                    .retries"),
            ("let attempt = store.apply(&request.bytes, false);", "let attempt = Applied::Busy(stale);"),
            ("Applied::Busy(_) if !retried", "Applied::Busy(stale) if !retried"),
            ("self.retries.push_back(request);", "self.retries.push_back((request, stale));"),
        ],
        words: "retry reused the first attempt",
    },
    Seed {
        name: "light",
        test: "light_passes_bulk_at_the_exact_packet_bound",
        edits: &[("pub const LIGHT: usize = 4096;", "pub const LIGHT: usize = 4097;")],
        words: "4097-byte packet passed the held reply",
    },
    Seed {
        name: "queued_barrier",
        test: "barrier_passes_above_the_share",
        edits: &[("if let Some(request) = self.barriers.pop_front()",
            "if let Some(request) = self.writes.is_empty().then(|| self.barriers.pop_front()).flatten()")],
        words: "strict barrier waited above five sixths",
    },
    Seed {
        name: "first_busy",
        test: "busy_barrier_gets_one_maintenance_and_one_retry",
        edits: &[("Err(_) if store.debt(0) == 1", "Err(_) if false")],
        words: "barrier returned its first Busy",
    },
    Seed {
        name: "unbounded_reads",
        test: "sustained_reads_leave_room_for_debt",
        edits: &[("const READS_BEFORE_SERVICE: u8 = 8;", "const READS_BEFORE_SERVICE: u8 = 255;")],
        words: "reads starved debt past eight replies",
    },
    Seed {
        name: "over_cap",
        test: "cap_prices_distinct_log_entries_before_commit",
        edits: &[("if record > CAP", "if record > CAP + 1")],
        words: "1,048,577 log bytes accepted",
    },
    Seed {
        name: "scan",
        test: "blocked_requests_are_not_visited_by_a_read",
        edits: &[("if self.closing || !waiting", "for _ in &self.writes { store.read(&[]); } if self.closing || !waiting")],
        words: "a read visited retained requests",
    },
    Seed {
        name: "reclaim_first",
        test: "reclaim_runs_between_reads_and_never_ahead_of_one_waiting",
        edits: &[("if self.closing || !waiting", "if store.reclaim().is_some() { return Step::Progress; } if self.closing || !waiting")],
        words: "reclaim overtook a waiting read",
    },
];

fn mutate(original: &str, seed: &Seed) -> String {
    let mut text = original.to_owned();
    for (from, to) in seed.edits {
        assert_eq!(text.matches(from).count(), 1, "{} seed anchor", seed.name);
        text = text.replace(from, to);
    }
    text
}

#[test]
fn seeded_native_checks_refuse_each_named_fault() {
    let path = std::env::temp_dir().join(format!("exact-collection-seeds-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let _guard = Remove(path.clone());
    let original = include_str!("../src/queue.rs");
    let tests = include_str!("queue.rs").replace("exact_collection_host::queue", "self::queue");
    let mut harness = String::new();
    for seed in SEEDS {
        let queue = mutate(original, seed);
        harness.push_str(&format!(
            "mod {} {{ mod queue {{ {} }} {} }}\n",
            seed.name, queue, tests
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

#[test]
#[ignore = "the collection browser row builds this isolated Cargo fixture"]
fn seeded_bad_descriptor_fails_to_build() {
    let target = std::env::current_exe().unwrap();
    let path = target
        .parent()
        .unwrap()
        .join(format!("collection-admission-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let _guard = Remove(path.clone());
    let fixture = path.join("collection-host");
    fs::create_dir_all(fixture.join("src")).unwrap();
    fs::create_dir(path.join("web-host")).unwrap();
    fs::write(
        path.join("web-host/build.rs"),
        include_str!("../../web-host/build.rs"),
    )
    .unwrap();
    fs::write(fixture.join("build.rs"), include_str!("../build.rs")).unwrap();
    fs::write(fixture.join("src/lib.rs"), "").unwrap();
    let api = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../collection-api");
    fs::write(
        fixture.join("Cargo.toml"),
        format!(
            "[workspace]\n[package]\nname = \"collection-admission\"\nedition = \"2021\"\n\
             [build-dependencies]\nexact-collection-api = {{ path = {api:?} }}\n"
        ),
    )
    .unwrap();
    let seed = Seed {
        name: "unknown_collection",
        test: "seeded_bad_descriptor_fails_to_build",
        edits: &[("collections: &[1]", "collections: &[999]")],
        words: "declare collection 999 listed by source 1",
    };
    let schema = include_str!("../src/schema.rs");
    let schema_path = fixture.join("src/schema.rs");
    let check = || {
        Command::new(env!("CARGO"))
            .current_dir(&fixture)
            .env("CARGO_TARGET_DIR", path.join("build"))
            .args(["check", "--offline", "--quiet"])
            .output()
            .unwrap()
    };
    fs::write(&schema_path, schema).unwrap();
    let valid = check();
    assert!(
        valid.status.success(),
        "{}",
        String::from_utf8_lossy(&valid.stderr)
    );
    fs::write(schema_path, mutate(schema, &seed)).unwrap();
    let wrong = check();
    let diagnostic = String::from_utf8_lossy(&wrong.stderr);
    assert!(
        !wrong.status.success() && diagnostic.contains(seed.words),
        "bad descriptor binding still builds or fails for the wrong reason: {diagnostic}"
    );
    eprintln!("{}", seed.words);
}
