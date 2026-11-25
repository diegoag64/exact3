use super::*;

#[test]
fn replayed_dialog_effects_do_not_reach_the_new_presenter() {
    use exact_engine_api::{DialogAction, DialogCommand, DialogCommands, Question};
    use exact_engine_interim::Interim;

    let make = || {
        let mut engine = Interim::new(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../engine/api/tests/completions/dialogs.contract"),
            23,
        )?;
        assert!(engine.select_dialog_commands()?);
        Ok(engine)
    };
    for take_before_reopen in [false, true] {
        let mut state = State::new(make().unwrap(), Box::new(make), None, String::new());
        let opened = state.handle(Op::Open("/".into())).unwrap();
        assert!(matches!(opened, Answer::Opened(Ok(_))));
        let take = |state: &mut State<Interim>| {
            let Answer::Revision(Ok(Some(revision))) = state.handle(Op::TakeRevision).unwrap()
            else {
                panic!("expected journal publication");
            };
            revision
        };
        let stamp = |revision: &exact_engine_api::Revision| {
            let h = revision.header;
            Acknowledgement::new(h.session, h.revision, h.generation)
        };
        let press = |state: &mut State<Interim>, name: &str| {
            let find = Question::Find {
                test_id: name.into(),
            };
            let Ok(Answered::Node(Some(node))) = state.engine.sync(find) else {
                panic!("missing journal control {name}");
            };
            assert_eq!(
                wired_verdict(state, Op::Input(Event::Press { node })),
                Verdict::Accepted
            );
        };
        let mut host = exact_scene::Snapshot::default();
        for control in [None, Some("mount")] {
            if let Some(control) = control {
                press(&mut state, control);
            }
            let revision = take(&mut state);
            host.apply(&revision).unwrap();
            let ack = Op::Acknowledge(stamp(&revision));
            assert_eq!(wired_verdict(&mut state, ack), Verdict::Accepted);
        }
        press(&mut state, "show");
        let pending = take_before_reopen.then(|| take(&mut state));
        let reopen = state.handle(Op::Reopen(state.checkpoint())).unwrap();
        assert!(matches!(reopen, Answer::Url(_)));
        let replacement = take(&mut state);
        assert_eq!(replacement.header.whole, 1);
        if let Some(pending) = pending {
            assert_eq!(
                state.engine.acknowledge_dialogs(stamp(&pending)),
                Err(Verdict::StaleGeneration)
            );
        }
        let mut presenter = exact_scene::Snapshot::default();
        presenter.apply(&replacement).unwrap();
        assert_eq!(presenter.tables(), host.tables());
        let historical = state
            .engine
            .acknowledge_dialogs(stamp(&replacement))
            .unwrap();
        assert!(
            historical.is_empty(),
            "replayed dialog commands: {historical:?}"
        );
        press(&mut state, "show");
        let fresh = take(&mut state);
        presenter.apply(&fresh).unwrap();
        let commands = state.engine.acknowledge_dialogs(stamp(&fresh)).unwrap();
        assert!(matches!(
            commands.as_slice(),
            [DialogCommand {
                action: DialogAction::ShowModal,
                ..
            }]
        ));
        assert!(presenter
            .row::<exact_scene::Dialog>(commands[0].target)
            .is_some());
    }
}
