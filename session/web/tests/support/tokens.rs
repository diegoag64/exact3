use super::*;

fn edit(host: &mut Web) -> Answer {
    host.send(Record::SetToken {
        name: "note.ink".into(),
        value: "#B91C1C".into(),
    })
}
fn style(host: &mut Web) -> Value {
    let answer = host.send(Record::Style {
        test_id: "title-1".into(),
        property: "text_color".into(),
    });
    serde_json::to_value(answer.result.unwrap()).unwrap()["style"].clone()
}
fn state(running: &mut Running) -> Value {
    running.probe("(()=>{const h=document.body.sessionHost;return [h.frame().url,h.texts('title'),h.frame().requests,document.activeElement?.dataset.testid];})()")
}
fn presented(running: &mut Running) -> Value {
    running.probe("[...document.body.querySelectorAll('[data-site]')].map(n=>[n.dataset.site,n.dataset.k,n.dataset.testid||'',Object.fromEntries([...getComputedStyle(n)].map(p=>[p,getComputedStyle(n).getPropertyValue(p)]))])")
}
fn prepare(running: &mut Running) {
    inspection::loaded(&mut running.host);
    assert!(running
        .host
        .send(Record::Press("row-1".into()))
        .result
        .is_ok());
    assert!(running
        .host
        .send(Record::Type {
            test_id: "title".into(),
            text: "Still typing".into()
        })
        .result
        .is_ok());
}

#[test]
fn an_in_place_edit_matches_a_rebuilt_publication_and_refuses_each_seed() {
    let scratch = tempfile::tempdir().unwrap();
    let app = scratch.path().join("edited");
    inspection_copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes"),
        &app,
    );
    let design = app.join("app.forma");
    std::fs::write(
        &design,
        std::fs::read_to_string(&design)
            .unwrap()
            .replace("#1d4ed8", "#B91C1C"),
    )
    .unwrap();
    let mut rebuilt = Running::app("", &app);
    prepare(&mut rebuilt);
    let expected = presented(&mut rebuilt);
    for seed in ["", "edit-drift", "reload-kept"] {
        let mut running = Running::launch(seed);
        prepare(&mut running);
        let before = state(&mut running);
        assert_eq!(style(&mut running.host), "#1d4ed8ff");
        let start = std::time::Instant::now();
        let answer = edit(&mut running.host);
        assert!(
            matches!(
                answer.result,
                Ok(Answered::TokenSet(exact_session_host::Applied::Kept))
            ),
            "{answer:?}"
        );
        eprintln!("token edit to presented colour: {:?}", start.elapsed());
        let failures = [
            (state(&mut running) != before, "kept state"),
            (presented(&mut running) != expected, "rebuilt presentation"),
        ]
        .into_iter()
        .filter(|(failed, _)| *failed)
        .map(|(_, name)| name)
        .collect::<Vec<_>>();
        match seed {
            "" => {
                assert!(failures.is_empty(), "{failures:?}");
                assert_eq!(style(&mut running.host), "#b91c1cff");
            }
            "edit-drift" => assert_eq!(failures, ["rebuilt presentation"]),
            _ => assert!(failures.contains(&"kept state"), "{failures:?}"),
        }
        eprintln!("edit acceptance {seed:?}: {failures:?}");
    }
}

#[test]
fn style_follows_the_presented_node_and_refuses_the_emitted_table_seed() {
    for seed in ["", "table-style"] {
        let mut running = Running::launch(seed);
        inspection::loaded(&mut running.host);
        assert_eq!(style(&mut running.host), "#1d4ed8ff");
        running.probe("document.body.sessionHost.node('title-1').style.color='#123456';true");
        let follows = style(&mut running.host) == "#123456ff";
        assert_eq!(follows, seed.is_empty());
        eprintln!("computed style acceptance {seed:?}: follows page = {follows}");
    }
}

fn inspection_copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name() != ".exact")
    {
        if entry.path().is_dir() {
            inspection_copy(&entry.path(), &to.join(entry.file_name()));
        } else {
            std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }
}
