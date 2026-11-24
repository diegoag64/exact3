//! A checked edit reaches the running app without replacing its session.
use super::*;

pub(super) struct App(tempfile::TempDir);
impl App {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }
    pub(super) fn notes() -> Self {
        let app = Self::new();
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes");
        for name in [
            "app.contract",
            "app.forma",
            "slice.toml",
            "data/notes.json",
            "data/note-2.json",
            "data/note-2-saved.json",
            "data/notes-saved.json",
            "data/note-1.json",
        ] {
            app.write(name, &std::fs::read_to_string(source.join(name)).unwrap());
        }
        app
    }
    pub(super) fn path(&self) -> &Path {
        self.0.path()
    }
    fn write(&self, path: &str, text: &str) {
        let path = self.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    fn engine(&self) -> Interim {
        Interim::new(&self.path().join("app.contract"), 7).unwrap()
    }
}
fn edit(engine: &mut Interim, value: &str) -> Result<Answered, Verdict> {
    engine.sync(Question::SetToken {
        name: "ink".into(),
        value: value.into(),
    })
}
fn token(plan: &Plan) -> &str {
    let row = plan
        .theme
        .iter()
        .find(|r| plan.str(r.name) == "ink")
        .unwrap();
    plan.str(row.value)
}

#[test]
fn a_token_edit_and_inverse_replace_the_running_plan_and_keep_session_state() {
    let app = App::new();
    app.write("app.contract", "component App\n  state draft = \"before\"\n  action edit(v: string)\n    draft = v\n  view\n    column\n      input value=draft input=edit testId=\"draft\" aria-label=\"Draft\"\n      text draft color=\"ink\" testId=\"label\"\n");
    app.write(
        "app.forma",
        "forma t\n\ntheme\n  ink = #1d4ed8  scheme=fixed\n",
    );
    let mut engine = app.engine();
    engine.open("/").unwrap();
    let Answered::Node(Some(field)) = engine
        .sync(Question::Find {
            test_id: "draft".into(),
        })
        .unwrap()
    else {
        panic!()
    };
    let Answered::Node(Some(label)) = engine
        .sync(Question::Find {
            test_id: "label".into(),
        })
        .unwrap()
    else {
        panic!()
    };
    let original_plan = engine.runner.as_ref().unwrap().plan().encode();
    engine.post(Event::Text {
        node: field,
        text: "kept".into(),
    });
    for value in ["#b91c1c", "#1d4ed8"].into_iter().cycle().take(16) {
        assert!(matches!(edit(&mut engine, value), Ok(Answered::Texts(diff)) if !diff.is_empty()));
        assert_eq!(token(&engine.plan), format!("{value}ff"));
        let runner = engine.runner.as_ref().unwrap();
        assert_eq!(token(runner.plan()), format!("{value}ff"));
        assert_eq!(
            runner.plan().encode() == original_plan,
            value == "#1d4ed8",
            "the running plan's bytes must change on edit and return on inverse"
        );
        assert_eq!(runner.slot("draft"), Some(&Value::str("kept")));
        let node: Json = serde_json::from_str(&agent::node(runner, label)).unwrap();
        assert_eq!(node["style"]["text_color"]["value"], value, "{node}");
        assert_eq!(
            engine.sync(Question::Text { node: field }),
            Ok(Answered::Texts(vec!["kept".into()]))
        );
    }
}

#[test]
fn a_host_token_edit_keeps_imported_package_tokens_in_scope() {
    let app = App::new();
    app.write(
        "node_modules/reading/package.json",
        r#"{"name":"reading","version":"1.0.0","exports":{".":"./index.contract"}}"#,
    );
    app.write("node_modules/reading/index.contract", "component Card\n  params\n    fill: color = \"reading.card\"\n  view\n    text \"card\" color=\"param.fill\"\n");
    app.write(
        "node_modules/reading/reading.forma",
        "forma reading\n\ntheme\n  reading.card = #112233\n",
    );
    app.write("app.contract", "use Card from \"reading\"\ncomponent App\n  view\n    column background-color=\"brand\"\n      Card()\n      text \"local\" color=\"ink\"\n");
    app.write(
        "app.forma",
        "forma t\n\ntheme\n  brand = reading.card\n  ink = #1d4ed8  scheme=fixed\n",
    );
    let mut engine = app.engine();
    engine.open("/").unwrap();
    assert!(edit(&mut engine, "#b91c1c").is_ok());
    assert!(std::fs::read_to_string(app.path().join("app.forma"))
        .unwrap()
        .contains("ink = #b91c1c"));
}

#[test]
fn a_refused_plan_swap_restores_the_file_and_the_running_session() {
    let app = App::new();
    app.write(
        "app.contract",
        "component App\n  view\n    text \"before\" color=\"ink\"\n",
    );
    let design = "forma t\n\ntheme\n  ink = #1d4ed8\n";
    app.write("app.forma", design);
    let mut engine = app.engine();
    engine.open("/").unwrap();
    app.write(
        "app.contract",
        "component App\n  view\n    text \"changed\" color=\"ink\"\n",
    );
    assert_eq!(edit(&mut engine, "#b91c1c"), Err(Verdict::AppRefused));
    assert_eq!(
        std::fs::read_to_string(app.path().join("app.forma")).unwrap(),
        design
    );
    assert_eq!(token(&engine.plan), "#1d4ed8ff");
    assert_eq!(engine.texts(1).unwrap(), ["before"]);
}

#[test]
fn the_queue_bound_keeps_sixteen_posted_events() {
    let app = App::new();
    app.write("app.contract", "component App\n  view\n    text \"ok\"\n");
    let mut engine = app.engine();
    assert_eq!(QUEUE_BOUND, 16);
    for _ in 0..QUEUE_BOUND {
        assert_eq!(engine.post(Event::Back), Verdict::Queued);
    }
    assert_eq!(engine.post(Event::Back), Verdict::QueueFull);
    assert_eq!(engine.posted().len(), QUEUE_BOUND);
}

/// Extend the shared slice's edit steps with reads of the running node's colour.
struct ReadEdits(Interim, Option<&'static str>);
impl Engine for ReadEdits {
    type Capability = Capability;
    fn info(c: &Capability) -> CapabilityInfo {
        Interim::info(c)
    }
    fn post(&mut self, e: Event) -> Verdict {
        self.0.post(e)
    }
    fn run(&mut self) -> Verdict {
        self.0.run()
    }
    fn sync(&mut self, q: Question) -> Result<Answered, Verdict> {
        let edit = match &q {
            Question::SetToken { value, .. } => Some(value.clone()),
            _ => None,
        };
        let before = edit
            .as_ref()
            .map(|_| self.0.runner.as_ref().unwrap().plan().clone());
        let answer = self.0.sync(q)?;
        if let Some(value) = edit {
            if self.1 == Some(value.as_str()) {
                self.0
                    .runner
                    .as_mut()
                    .unwrap()
                    .replace_design_plan(before.unwrap())
                    .unwrap();
            }
            let Answered::Node(Some(node)) = self.0.sync(Question::Find {
                test_id: "title-1".into(),
            })?
            else {
                return Err(Verdict::AppRefused);
            };
            let runner = self.0.runner.as_ref().unwrap();
            let read: Json = serde_json::from_str(&agent::node(runner, node)).unwrap();
            if read["style"]["text_color"]["value"] != value {
                return Err(Verdict::AppRefused);
            }
        }
        Ok(answer)
    }
    fn deliver(&mut self, c: &Capability, r: Reply) -> Verdict {
        self.0.deliver(c, r)
    }
    fn take_work(&mut self) -> Vec<Work<Capability>> {
        self.0.take_work()
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        self.0.take_cancelled()
    }
    fn resize(&mut self, viewport: exact_engine_api::Viewport) -> Verdict {
        self.0.resize(viewport)
    }
    fn refuse(&mut self, shown: exact_engine_api::Acknowledgement) -> Verdict {
        self.0.refuse(shown)
    }
    fn acknowledge(&mut self, shown: exact_engine_api::Acknowledgement) -> Verdict {
        self.0.acknowledge(shown)
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        self.0.take_revision()
    }
    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        self.0.open(url)
    }
    fn url(&self) -> String {
        self.0.url()
    }
    fn turns(&self, from: u64) -> Vec<Turn> {
        self.0.turns(from)
    }
}

fn read_slice(seed: Option<&'static str>) -> exact_engine_slice::Report {
    let app = App::notes();
    exact_engine_slice::run(&mut ReadEdits(app.engine(), seed), app.path()).unwrap()
}

#[test]
fn notes_slice_reads_the_live_token_after_the_edit_and_inverse() {
    assert!(read_slice(None).failures().is_empty());
}

#[test]
fn an_open_token_edit_does_not_change_another_notes_fixture() {
    let edit = |app: &App| {
        let mut engine = app.engine();
        engine.open("/").unwrap();
        engine.sync(Question::SetToken {
            name: "note.ink".into(),
            value: "#b91c1c".into(),
        })
    };
    let writer = App::notes();
    let answer = edit(&writer);
    assert!(matches!(&answer, Ok(Answered::Texts(diff)) if !diff.is_empty()));
    let reader = App::notes();
    assert_eq!(edit(&reader), answer);

    // Seed the old interleaving by copying the first walk's design before its inverse.
    let seeded = App::notes();
    let between_edits = std::fs::read_to_string(writer.path().join("app.forma")).unwrap();
    seeded.write("app.forma", &between_edits);
    assert_eq!(edit(&seeded), Ok(Answered::Texts(vec![])));
}

#[test]
fn seeded_a_token_edit_or_inverse_leaving_the_running_plan_unchanged() {
    for (value, step) in [
        ("#b91c1c", "set the list's token"),
        ("#1d4ed8", "set it back: the file restored byte for byte"),
    ] {
        let report = read_slice(Some(value));
        let wrong: Vec<_> = report.0.iter().filter(|o| o.wrong().is_some()).collect();
        assert_eq!(wrong.len(), 1, "{:?}", report.failures());
        assert_eq!(wrong[0].name, step);
        assert_eq!(wrong[0].failed[0].0, "set_token");
    }
}
