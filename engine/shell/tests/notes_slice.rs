use exact_engine_shell::Shell;
#[path = "support/notes.rs"]
mod fixture;

#[test]
fn notes_slice() {
    let fixture = fixture::Notes::new("slice");
    let app = fixture.0.clone();
    let mut shell = Shell::new(&app.join("app.contract"), 1).unwrap();
    let report = exact_engine_slice::run_for(
        &mut shell,
        &app,
        exact_engine_slice::Construction::Source,
        "shell",
    )
    .unwrap();
    assert_eq!(report.0.len(), 45);
    assert!(report.failures().is_empty(), "{:?}", report.failures());
    let outstanding: Vec<_> = report
        .0
        .iter()
        .enumerate()
        .filter(|(_, o)| !o.failed.is_empty())
        .map(|(i, o)| {
            println!("{} {} {:?}", i + 1, o.name, o.failed);
            i + 1
        })
        .collect();
    assert_eq!(outstanding, [] as [usize; 0]);
}
