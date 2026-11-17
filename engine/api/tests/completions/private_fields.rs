//! Runs inside each engine crate, so test mutations cannot make a public capability forgeable.
use exact_engine_api::*;

pub fn check<E: Engine>(
    make: impl Fn() -> E,
    change: impl Fn(&mut E::Capability, usize),
    lie: Option<usize>,
) -> Result<(), String> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = std::fs::read_to_string(root.join("engine/api/tables/completions.toml")).unwrap();
    let table: toml::Value = toml::from_str(&text).unwrap();
    let row = table["row"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"].as_str() == Some("q-http"))
        .unwrap();
    for (field, name) in ["session", "generation", "owner"].iter().enumerate() {
        let mut e = make();
        e.open("/").unwrap();
        let mut cap = e.take_work().remove(0).capability;
        let r = e.take_revision().unwrap().unwrap();
        assert_eq!(
            e.acknowledge(Acknowledgement::new(
                r.header.session,
                r.header.revision,
                r.header.generation
            )),
            Verdict::Accepted
        );
        let node = match e
            .sync(Question::Find {
                test_id: "state".into(),
            })
            .unwrap()
        {
            Answered::Node(Some(n)) => n,
            _ => unreachable!(),
        };
        let before = e.sync(Question::Text { node }).unwrap();
        change(&mut cap, field);
        let verdict = e.deliver(
            &cap,
            Reply::Response {
                status: 200,
                headers: vec![],
                body: br#"{"value":9}"#.to_vec(),
            },
        );
        let after = e.sync(Question::Text { node }).unwrap();
        let revision = e.take_revision().unwrap();
        let compared = row["compares"][*name].as_bool().unwrap() ^ (lie == Some(field));
        let protected = verdict == Verdict::WrongSession && before == after && revision.is_none();
        let unprotected = verdict == Verdict::Accepted && before != after && revision.is_some();
        if if compared { !protected } else { !unprotected } {
            return Err(format!("{name}: declared comparison={compared}, verdict={verdict:?}, state changed={}, scene changed={}", before != after, revision.is_some()));
        }
    }
    Ok(())
}
