use super::*;

fn colour(shell: &Shell, node: u32) -> String {
    format!(
        "{:?}",
        shell
            .kernel
            .node(node)
            .unwrap()
            .style
            .get(exact_kernel::StyleId::TextColor)
    )
}

#[test]
fn a_design_edit_and_inverse_repaint_live_nodes_and_keep_issued_identity() {
    let fixture = notes_fixture::Notes::new("live-token");
    let mut shell = Shell::new(&fixture.0.join("app.contract"), 1).unwrap();
    shell.open("/").unwrap();
    let work = shell.take_work().remove(0);
    let pending = shell.state.issued.clone();
    shell.deliver(
        &work.capability,
        Reply::Response {
            status: 200,
            headers: vec![],
            body: std::fs::read(fixture.0.join("data/notes.json")).unwrap(),
        },
    );
    let Answered::Node(Some(node)) = shell
        .sync(Question::Find {
            test_id: "title-1".into(),
        })
        .unwrap()
    else {
        panic!("mounted title")
    };
    let before = colour(&shell, node);
    let slots = shell.state.slots.clone();
    shell
        .sync(Question::SetToken {
            name: "note.ink".into(),
            value: "#b91c1c".into(),
        })
        .unwrap();
    assert_ne!(colour(&shell, node), before);
    assert_eq!(shell.state.slots, slots);
    shell
        .sync(Question::SetToken {
            name: "note.ink".into(),
            value: "#1d4ed8".into(),
        })
        .unwrap();
    assert_eq!(colour(&shell, node), before);
    assert_eq!(shell.state.slots, slots);
    // Accepted token edits keep the door's issued identity and outcome.
    assert_eq!(shell.state.issued.len(), pending.len());
    assert_eq!(
        shell.state.issued[&Shell::info(&work.capability).ticket].1,
        Verdict::Consumed
    );
    assert!(shell.take_work().is_empty());
}

#[test]
fn a_structure_change_refuses_a_token_edit_and_preserves_the_live_checkpoint() {
    let fixture = notes_fixture::Notes::new("refused-token");
    let mut shell = Shell::new(&fixture.0.join("app.contract"), 1).unwrap();
    shell.open("/").unwrap();
    let before = published(&shell);
    let design = std::fs::read(fixture.0.join("app.forma")).unwrap();
    let app = fixture.0.join("app.contract");
    let text = std::fs::read_to_string(&app).unwrap();
    std::fs::write(
        &app,
        text.replace("component Notes", "component Notes\n  state added = 1"),
    )
    .unwrap();
    assert_eq!(
        shell.sync(Question::SetToken {
            name: "note.ink".into(),
            value: "#b91c1c".into()
        }),
        Err(Verdict::AppRefused)
    );
    assert_eq!(published(&shell), before);
    assert_eq!(std::fs::read(fixture.0.join("app.forma")).unwrap(), design);
}
