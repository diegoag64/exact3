//! Files no unit reads, filling the dependency directory, leave a doctest row's verdict unchanged.
use super::*;

/// The row's processor reading after `files` unread entries are added to `target/debug/deps`.
fn doctest_reading(repo: &Repo, files: usize, build_files: usize) -> (Verdict, u64) {
    let deps = repo.directory.path().join("target/debug/deps");
    for i in 0..files {
        fs::File::create(deps.join(format!("unread-{i:07}.unread.cgu.0.rcgu.o"))).unwrap();
    }
    let options = GateOptions { remeasure: Some("all".into()), build_files, ..repo.options() };
    let verdict = gate(&options);
    let row = verdict.unit_times.iter().find(|t| t.unit.ends_with("units.toml#unit[0]"));
    let reading = row.map_or(0, |t| t.measured_ms);
    println!("{} files: {reading} ms processor", fs::read_dir(&deps).unwrap().count());
    (verdict, reading)
}

#[test]
#[ignore = "fills a dependency directory with 200000 files; about 30 s"]
fn unread_dependency_files_leave_a_doctest_verdict_unchanged() {
    let repo = Repo::new();
    let example = "/// ```compile_fail\n/// let value: u8 = \"text\";\n/// ```\n";
    repo.write("leaf/src/lib.rs", &format!("{}pub fn example() {{}}\n", example.repeat(20)));
    let row = "[[unit]]\ncheck = 'cargo test -p leaf --doc'\ngate = true\nbudget_ms = 500\npackage = 'leaf'\n";
    repo.write("loop/tables/units.toml", row);
    repo.commit();
    repo.write("leaf/edit.txt", "selects the row\n");
    let (_, empty) = doctest_reading(&repo, 0, BUILD_FILES);
    // The seed keeps every file: the reading rises with them and the hard bound refuses it.
    let (seeded, rising) = doctest_reading(&repo, 200_000, usize::MAX);
    let refusal = seeded.failures.iter().map(|f| f.reason.as_str()).collect::<String>();
    assert!(rising > 5000 && refusal.contains("beside 2000"), "{empty} ms, {rising} ms: {refusal}");
    assert!(seeded.budget_misses[0].deps_files >= 200_000);
    let (full, reading) = doctest_reading(&repo, 0, BUILD_FILES);
    assert!(full.passed && reading < 5000, "{empty} ms became {reading} ms: {:?}", full.failures);
}

#[test]
fn a_dependency_directory_past_its_limit_is_removed_only_under_cargos_build_lock() {
    let build = tempfile::tempdir().unwrap();
    let deps = build.path().join("debug/deps");
    fs::create_dir_all(&deps).unwrap();
    for name in ["a", "b", "c"] {
        fs::write(deps.join(name), "").unwrap();
    }
    assert_eq!(crate::gate::deps_files(build.path(), 3), Ok(3));
    assert!(deps.exists());
    let lock = fs::File::create(build.path().join("debug/.cargo-build-lock")).unwrap();
    lock.lock().unwrap();
    let root = build.path().to_path_buf();
    let pruning = std::thread::spawn(move || crate::gate::deps_files(&root, 2));
    std::thread::sleep(Duration::from_millis(300));
    assert!(deps.exists(), "removed while Cargo held its build lock");
    drop(lock);
    assert_eq!(pruning.join().unwrap(), Ok(3));
    assert!(!deps.exists());
}
