use super::*;
use exact_session::{
    api::{Answer, Op},
    client::Client,
    Started,
};

pub(super) fn replay(take_before_reopen: bool) -> Result<(), String> {
    let plan = contract::compile(SOURCE).unwrap().encode();
    let path = tempfile::tempdir().unwrap();
    let Started::New(worker) = exact_session::embed(path.path(), move || {
        let mut engine = Interim::from_plan(
            &plan,
            23,
            Box::new(crate::harness::Fixed),
            exact_engine_interim::DEFAULT_VIEWPORT,
            exact_engine_interim::Links::ALL,
        )?;
        assert!(engine.select_dialog_commands()?);
        Ok(engine)
    })
    .unwrap() else {
        panic!("expected a new session");
    };
    let client = Client::connect(path.path()).unwrap();
    let result = check(&client, take_before_reopen);
    exact_session::close(path.path()).unwrap();
    worker.join();
    result
}

fn check(client: &Client, take_before_reopen: bool) -> Result<(), String> {
    let call = |operation| client.call(operation).map_err(|error| error.message);
    if !matches!(call(Op::Open("/".into()))?, Answer::Opened(Ok(_))) {
        return Err("I2: failed to open the journal's app".into());
    }
    let take = || match call(Op::TakeRevision)? {
        Answer::Revision(Ok(Some(revision))) => Ok(revision),
        other => Err(format!("I2: expected a publication, received {other:?}")),
    };
    let acknowledge = |revision: &Revision| -> Result<Acknowledgement, String> {
        let h = revision.header;
        let stamp = Acknowledgement::new(h.session, h.revision, h.generation);
        if !matches!(
            call(Op::Acknowledge(stamp))?,
            Answer::Verdict(Verdict::Accepted)
        ) {
            return Err("I2: the replay's publisher refused its own revision".into());
        }
        Ok(stamp)
    };
    let press = |id: &str| {
        let find = Op::Sync(exact_engine_api::Question::Find { test_id: id.into() });
        let Answer::Answered(exact_engine_api::Answered::Node(Some(node))) = call(find)? else {
            return Err(format!("I2: expected journal control {id}"));
        };
        if !matches!(
            call(Op::Input(Event::Press { node }))?,
            Answer::Verdict(Verdict::Accepted)
        ) {
            return Err(format!("I2: journal action {id} refused"));
        }
        Ok(())
    };
    let mut shown = Snapshot::default();
    let initial = take()?;
    shown.apply(&initial)?;
    acknowledge(&initial)?;
    press("mount")?;
    let mounted = take()?;
    shown.apply(&mounted)?;
    let old = acknowledge(&mounted)?;
    press("show")?;
    if take_before_reopen {
        take()?;
    }
    if !matches!(call(Op::Reopen(client.checkpoint()))?, Answer::Url(_)) {
        return Err("I2: the journal did not reopen".into());
    }
    let restored = take()?;
    if restored.header.whole != 1 || restored.header.generation == old.generation {
        return Err(
            "I2: replay needs a new whole revision instead of the historical effect".into(),
        );
    }
    let checkpoint = client.checkpoint();
    if !matches!(
        call(Op::Acknowledge(old))?,
        Answer::Verdict(Verdict::StaleGeneration)
    ) {
        return Err("I1: a pre-reopen acknowledgement reached the restored publisher".into());
    }
    if client.checkpoint() != checkpoint {
        return Err("I2: a refused acknowledgement entered the journal".into());
    }
    let mut new = Snapshot::default();
    new.apply(&restored)?;
    acknowledge(&restored)?;
    if new.tables() != shown.tables() {
        return Err("I2: the reconstructed scene differs from the accepted document".into());
    }
    if !matches!(call(Op::TakeRevision)?, Answer::Revision(Ok(None))) {
        return Err("I2: replay left a command to publish again".into());
    }
    press("show")?;
    let effect = take()?;
    if !effect.nodes.is_empty() {
        return Err("I2: a new command after replay needs only its presentation revision".into());
    }
    new.apply(&effect)?;
    acknowledge(&effect)?;
    Ok(())
}

#[test]
fn reopening_the_session_journal_does_not_reissue_an_unpresented_command() {
    for take_before_reopen in [false, true] {
        replay(take_before_reopen).unwrap();
    }
}
