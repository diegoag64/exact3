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
    assert_eq!(report.0.len(), 46);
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

#[test]
fn clockless_shell_keeps_a_sixteen_byte_arrival_field() {
    use exact_engine_api::{Answered, Arrival, Engine, Event, Question, Verdict};
    use exact_engine_shell::Shell;

    let plan = contract::compile("component App\n  state count = 0\n  action add\n    count = count + 1\n  view\n    button testId=\"press\" press=add\n      text `${count}`\n").unwrap();
    let mut shell = Shell::with_sources(
        plan,
        7,
        Box::new(|source, _| panic!("unexpected source: {source}")),
    )
    .unwrap();
    shell.open("/").unwrap();
    let Answered::Node(Some(node)) = shell
        .sync(Question::Find {
            test_id: "press".into(),
        })
        .unwrap()
    else {
        panic!("missing press")
    };
    let before = shell.turns(0).len() as u64;
    assert_eq!(shell.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(shell.run(), Verdict::Accepted);
    let turns = shell.turns(before);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].arrival, None);
    assert_eq!(std::mem::size_of::<Option<Arrival>>(), 16);
}
