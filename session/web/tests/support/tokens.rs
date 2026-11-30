use super::*;

fn edit(host: &mut Web) -> Answer {
    host.send(Record::SetToken {
        name: "note.ink".into(),
        value: "#B91C1C".into(),
        range: None,
    })
}
fn style(host: &mut Web) -> Value {
    let answer = host.send(Record::Style {
        test_id: "title-1".into(),
        property: "text_color".into(),
    });
    serde_json::to_value(answer.result.unwrap()).unwrap()["style"].clone()
}

#[test]
fn a_reload_during_preparation_refuses_both_edits_on_the_replacement() {
    let app = tempfile::tempdir().unwrap();
    std::fs::write(
        app.path().join("app.json"),
        r#"{"name":"Style edit","app":{"id":"test.style-edit","name":"Style edit"}}"#,
    )
    .unwrap();
    std::fs::write(
        app.path().join("app.forma"),
        include_str!("../../../../apps/notes/app.forma"),
    )
    .unwrap();
    std::fs::write(
        app.path().join("app.contract"),
        r#"component App
  state count = 0
  action add
    count = count + 1
  view
    column
      button press=add
        text "Add"
      text `${count}` testId="value" color="note.ink" opacity=1
"#,
    )
    .unwrap();
    for (record, colour, opacity) in [
        (
            Record::SetToken {
                name: "note.ink".into(),
                value: "#B91C1C".into(),
                range: None,
            },
            "#b91c1cff",
            "1",
        ),
        (
            Record::SetStyle {
                test_id: "value".into(),
                property: "opacity".into(),
                value: "0.5".into(),
            },
            "#1d4ed8ff",
            "0.5",
        ),
    ] {
        let values = "(()=>{const h=document.body.sessionHost;return [h.style('value','text_color'),h.style('value','opacity'),h.frame().at.applied];})()";
        let mut control = Running::app("", app.path());
        assert!(control.host.send(Record::Open("/".into())).result.is_ok());
        assert!(control.host.send(record.clone()).result.is_ok());
        let accepted = control.probe(values);
        assert_eq!(
            accepted.as_array().unwrap()[..2],
            [json!(colour), json!(opacity)]
        );

        for seed in ["edit-after-reload", "edit-after-reload-unchecked"] {
            let mut running = Running::app(seed, app.path());
            let opened = running.host.send(Record::Open("/".into()));
            assert!(opened.result.is_ok(), "{opened:?}");
            let before = running.host.about().design.clone();
            let publication =
                serde_json::to_value(running.host.send(Record::Build).result.unwrap()).unwrap();
            let answer = running.host.send(record.clone());
            let refusal = answer
                .result
                .expect_err("the replacement document must refuse the edit");
            let unchecked = seed.ends_with("unchecked");
            let when = if unchecked { "after" } else { "before" };
            assert!(
                refusal
                    .message
                    .contains(&format!("The document changed {when} the edit")),
                "{refusal:?}"
            );
            assert_eq!(answer.at, opened.at);
            assert_eq!(running.host.about().design, before);
            assert_eq!(
                serde_json::to_value(running.host.send(Record::Build).result.unwrap()).unwrap(),
                publication
            );
            let shown = running.probe(values);
            if unchecked {
                assert_eq!(shown, accepted);
                eprintln!("the missing write guard let the replacement take a refused edit");
            } else {
                assert_eq!(shown, json!(["#1d4ed8ff", "1", 0]));
            }
            assert!(running.host.send(Record::Relaunch).result.is_ok());
            let reopened = running.host.send(Record::Open("/".into()));
            assert!(reopened.result.is_ok(), "{reopened:?}");
            let revision = reopened.at.applied + 2;
            for final_record in [
                record.clone(),
                match &record {
                    Record::SetStyle {
                        test_id, property, ..
                    } => Record::SetStyle {
                        test_id: test_id.clone(),
                        property: property.clone(),
                        value: "0.65".into(),
                    },
                    Record::SetToken { name, .. } => Record::SetToken {
                        name: name.clone(),
                        value: "#225588".into(),
                        range: None,
                    },
                    _ => unreachable!("only a paint edit is tried"),
                },
            ] {
                let answer = running.host.send(final_record);
                assert!(answer.result.is_ok(), "{answer:?}");
                assert_eq!(answer.at.applied, answer.at.presented);
            }
            let final_values = running.probe(values);
            if matches!(record, Record::SetStyle { .. }) {
                assert_eq!(final_values, json!(["#1d4ed8ff", "0.65", revision]));
            } else {
                assert_eq!(final_values, json!(["#225588ff", "1", revision]));
            }
        }
    }
}
fn state(running: &mut Running) -> Value {
    running.probe("(()=>{const h=document.body.sessionHost;return [h.frame().url,h.texts('title'),h.frame().requests,h.state({paths:['draft'],schema:h.stateSchema}),document.activeElement?.dataset.testid];})()")
}
fn presented(running: &mut Running) -> Value {
    running.probe("[...document.body.querySelectorAll('[data-site]')].map(n=>[n.dataset.site,n.dataset.k,n.dataset.testid||'',Object.fromEntries([...getComputedStyle(n)].map(p=>[p,getComputedStyle(n).getPropertyValue(p)]))])")
}
fn bound_presentation(running: &mut Running) -> Value {
    running.probe("[...document.body.querySelectorAll('[data-site]')].map(n=>[n.dataset.site,n.dataset.k,n.dataset.testid||'',n.textContent,[...n.attributes].map(a=>[a.name,a.value]),Object.fromEntries([...getComputedStyle(n)].map(p=>[p,getComputedStyle(n).getPropertyValue(p)]))])")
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
    let original = scratch.path().join("original");
    inspection_copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes"),
        &original,
    );
    let source = original.join("app.contract");
    let text = std::fs::read_to_string(&source).unwrap();
    let anchor = "text n.title color=\"note.ink\"";
    assert_eq!(text.matches(anchor).count(), 1);
    // The retained row carries cached text, style and attribute bindings together.
    std::fs::write(
        &source,
        text.replace(
            anchor,
            "text n.title color=\"note.ink\" width=(formatId(n.id) == \"1\" ? 160 : 180) aria-label=n.title",
        ),
    )
    .unwrap();
    let app = scratch.path().join("edited");
    inspection_copy(&original, &app);
    let design = app.join("app.forma");
    std::fs::write(
        &design,
        std::fs::read_to_string(&design)
            .unwrap()
            .replace("#1d4ed8", "#B91C1C"),
    )
    .unwrap();
    for covered in [false, true] {
        let mut rebuilt = Running::app("", &app);
        prepare(&mut rebuilt);
        if !covered {
            assert!(rebuilt.host.send(Record::Back).result.is_ok());
        }
        let expected = bound_presentation(&mut rebuilt);
        for seed in ["", "edit-drift", "reload-kept"] {
            let mut running = Running::app(seed, &original);
            prepare(&mut running);
            if !covered {
                assert!(running.host.send(Record::Back).result.is_ok());
            }
            running
                .probe("self.tokenNodes=[...document.body.querySelectorAll('[data-site]')];true");
            let before = state(&mut running);
            let receipt = running.host.send(Record::Build);
            assert_eq!(style(&mut running.host), "#1d4ed8ff");
            let start = std::time::Instant::now();
            let answer = edit(&mut running.host);
            if seed == "reload-kept" {
                lost_edit(&mut running, answer, before, receipt);
                continue;
            }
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
                (
                    bound_presentation(&mut running) != expected,
                    "rebuilt presentation",
                ),
            ]
            .into_iter()
            .filter(|(failed, _)| *failed)
            .map(|(_, name)| name)
            .collect::<Vec<_>>();
            match seed {
                "" => {
                    assert!(failures.is_empty(), "{failures:?}");
                    assert_eq!(style(&mut running.host), "#b91c1cff");
                    assert_eq!(running.probe("tokenNodes.every(n=>n.isConnected)"), true);
                    if !covered {
                        assert!(running
                            .host
                            .send(Record::Press("row-1".into()))
                            .result
                            .is_ok());
                    }
                    assert_eq!(title(&mut running), serde_json::json!(["Still typing"]));
                }
                "edit-drift" => assert_eq!(failures, ["rebuilt presentation"]),
                _ => unreachable!(),
            }
            eprintln!("edit acceptance {seed:?}, covered={covered}: {failures:?}");
        }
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

fn typed(host: &mut Web) -> Answer {
    let (test_id, property, value) = ("not-found".into(), "gap".into(), "16".into());
    host.send(Record::SetStyle {
        test_id,
        property,
        value,
    })
}
fn gap(host: &mut Web) -> Value {
    let (test_id, property) = ("not-found".into(), "row_gap".into());
    let answer = host.send(Record::Style { test_id, property });
    serde_json::to_value(answer.result.unwrap()).unwrap()["style"].clone()
}

fn lost_edit(running: &mut Running, answer: Answer, before: Value, receipt: Answer) {
    assert_eq!(answer.at, receipt.at);
    let refusal = answer
        .result
        .expect_err("the replacement document cannot acknowledge the write");
    assert!(
        refusal
            .message
            .contains("The document changed after the edit"),
        "{refusal:?}"
    );
    assert_eq!(
        serde_json::to_value(running.host.send(Record::Build).result.unwrap()).unwrap(),
        serde_json::to_value(receipt.result.unwrap()).unwrap()
    );
    assert!(matches!(
        running.host.send(Record::Relaunch).result,
        Ok(Answered::Relaunched)
    ));
    let url = before[0].as_str().unwrap();
    prepare(running);
    if url == "/nowhere" {
        assert!(running.host.send(Record::Open(url.into())).result.is_ok());
    } else if state(running)[0] != url {
        assert!(running.host.send(Record::Back).result.is_ok());
    }
    let after = state(running);
    assert_eq!(after[0], before[0]);
    assert_eq!(
        after[2].as_array().unwrap().len(),
        before[2].as_array().unwrap().len()
    );
    assert_eq!(after[3], before[3]);
    eprintln!(
        "the lost edit leaves the build receipt unchanged and the session replays its prior state"
    );
}
fn title(running: &mut Running) -> Value {
    running.probe("document.body.sessionHost.texts('title')")
}

/// A typed edit applied in place presents what a page rebuilt on the edited source does, on
/// every computed property of every node, and keeps the state and typed draft. A drifting
/// page fails that comparison. A departed offer refuses, and bypassing the guard reloads
/// the accepted source and reports that the page reopened.
#[test]
fn an_in_place_typed_edit_matches_a_rebuilt_publication_and_refuses_each_seed() {
    let scratch = tempfile::tempdir().unwrap();
    let app = scratch.path().join("edited");
    inspection_copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes"),
        &app,
    );
    let source = app.join("app.contract");
    let text = std::fs::read_to_string(&source).unwrap();
    let (old, new) = ("gap=8 testId=\"not-found\"", "gap=16 testId=\"not-found\"");
    assert!(text.contains(old));
    std::fs::write(&source, text.replace(old, new)).unwrap();
    let nowhere = |running: &mut Running| {
        prepare(running);
        let opened = running.host.send(Record::Open("/nowhere".into()));
        assert!(opened.result.is_ok());
    };
    let mut rebuilt = Running::app("", &app);
    nowhere(&mut rebuilt);
    let expected = presented(&mut rebuilt);
    for seed in ["", "style-drift", "style-reload", "style-reload-unchecked"] {
        let mut running = Running::launch(seed);
        nowhere(&mut running);
        let before = state(&mut running);
        let receipt = running.host.send(Record::Build);
        assert_eq!(gap(&mut running.host), "8px");
        let start = std::time::Instant::now();
        let answer = typed(&mut running.host);
        if seed == "style-reload" {
            lost_edit(&mut running, answer, before, receipt);
            assert_eq!(gap(&mut running.host), "8px");
            continue;
        }
        if seed == "style-reload-unchecked" {
            assert!(
                matches!(
                    answer.result,
                    Ok(Answered::StyleSet(exact_session_host::Applied::Reopen))
                ),
                "the replaced document requires recovery: {answer:?}"
            );
            assert_ne!(state(&mut running), before);
            assert_eq!(gap(&mut running.host), "16px");
            eprintln!("The frame guard seed must recover from the unacknowledged write.");
            continue;
        }
        assert!(
            matches!(
                answer.result,
                Ok(Answered::StyleSet(exact_session_host::Applied::Kept))
            ),
            "{answer:?}"
        );
        eprintln!("typed edit to presented gap: {:?}", start.elapsed());
        let mut failures = vec![];
        let after = state(&mut running);
        if after != before {
            eprintln!("typed state before={before} after={after}");
            failures.push("kept state");
        }
        if presented(&mut running) != expected {
            failures.push("rebuilt presentation");
        }
        let shown = gap(&mut running.host);
        assert!(running.host.send(Record::Back).result.is_ok());
        if title(&mut running) != serde_json::json!(["Still typing"]) {
            failures.push("kept draft");
        }
        match seed {
            "" => {
                assert!(failures.is_empty(), "{failures:?}");
                assert_eq!(shown, "16px");
            }
            "style-drift" => assert_eq!(failures, ["rebuilt presentation"]),
            _ => unreachable!(),
        }
        eprintln!("typed edit acceptance {seed:?}: {failures:?}");
    }
}
