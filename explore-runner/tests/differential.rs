use exact_explore_runner::{
    Carrier, Prepared,
    differential::{Report, Snapshot, replay, schedules},
};
use exact_model::{Command, Schedule, fixtures::Fixture};
use exact_runner::Runner;

#[test]
fn releases_compare_method_url_and_body_instead_of_ticket_numbers() {
    use exact_explore_runner::differential::RequestDescription;
    let request = RequestDescription {
        method: "POST".into(),
        url: "https://example.test/item".into(),
        headers: vec![("X-Test".into(), "one".into())],
        body: b"one".to_vec(),
    };
    for i in 0..4 {
        let mut seeded = request.clone();
        match i {
            0 => seeded.method = "GET".into(),
            1 => seeded.url.push_str("/wrong"),
            2 => seeded.body = b"two".to_vec(),
            _ => seeded.headers.clear(),
        }
        let mut report = Report::default();
        report.compare(
            &Snapshot::from([("released".into(), format!("{seeded:?}"))]),
            &Snapshot::from([("released".into(), format!("{request:?}"))]),
            "release",
        );
        assert!(!report.clean());
    }
}

#[test]
fn replay_handles_ended_sessions_and_durable_restore() {
    let counter = Prepared::compile(Fixture::Counter).unwrap();
    let generated = schedules(&counter, 1);
    assert!(
        generated
            .iter()
            .any(|schedule| schedule.commands.contains(&Command::End)),
        "depth-1 schedules must exercise Command::End"
    );
    let mut report = Report::default();
    for schedule in &generated {
        replay::<Runner<Carrier>>(&counter, schedule, &mut report);
    }
    assert!(report.clean(), "{report:?}");
    assert!(report.steps > 0);

    let durable = Prepared::compile(Fixture::Durable).unwrap();
    for tail in [
        vec![Command::End, Command::Restore],
        vec![Command::End, Command::Delay, Command::Restore],
    ] {
        let schedule = Schedule {
            scenario: Fixture::Durable as u16,
            seed: 0,
            commands: [Fixture::Durable.setup(), tail].concat(),
        };
        let mut report = Report::default();
        replay::<Runner<Carrier>>(&durable, &schedule, &mut report);
        assert!(report.clean(), "{report:?}");
        assert_eq!(report.steps, schedule.commands.len());
    }
}
