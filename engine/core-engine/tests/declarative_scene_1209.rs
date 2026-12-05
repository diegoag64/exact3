//! End-to-end verification of `LLP 1212` D3 keyed `Entry` modal projection, responsive
//! `ModalOnCompact` resize, `reset`, and dynamic `backGuarded` updates without route changes.

use exact_core_engine::{CoreEngine, HostInputs};
use exact_core_plan::StyleColumn as Column;
use exact_engine_api::{
    Acknowledgement, Answered, Engine, Event, Metrics, Question, StyledPlatform, Verdict, Viewport,
};
use exact_plan::Plan;
use exact_scene::Presentation;

struct Measured;
impl StyledPlatform for Measured {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let width = match r.width {
            exact_scene::text::AxisOffer::Definite(w) => w,
            exact_scene::text::AxisOffer::MinContent => 0.,
            exact_scene::text::AxisOffer::MaxContent => f32::INFINITY,
        };
        let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
        let size = r.runs.first().map_or(16.0, |run| run.style.font_size);
        let advance = size / 2.;
        let wrap = ((width / advance).floor() as usize).max(1);
        let n = text.chars().count();
        let lines = n.max(1).div_ceil(wrap);
        Metrics::new(
            (advance * n.min(wrap) as f32).min(width),
            size * lines as f32,
            size * 0.8,
        )
    }
}

fn ack(engine: &mut CoreEngine, rev: &exact_engine_api::Revision) {
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(
            rev.header.session,
            rev.header.revision,
            rev.header.generation,
        )),
        Verdict::Accepted
    );
}

#[test]
fn keyed_entries_project_modals_responsive_width_reset_and_redirects() {
    let src = r#"
routes nav
  notes "/" NotesList
    compose "/notes/new" modal Compose
    preview "/notes/preview" fullscreen Preview
    inspector "/notes/inspect" modal-on-compact Inspector
    note "/notes/:id: uint" NoteDetail
  redirect "/n/:id: uint" -> note status=301
  notfound NotFound

component App
  action openCompose
    nav = push(nav, "/notes/new")
  action openPreview
    nav = push(nav, "/notes/preview")
  action openInspector
    nav = push(nav, "/notes/inspect")
  view
    column
      button "Compose" press=openCompose testId="compose"
      button "Preview" press=openPreview testId="preview"
      button "Inspector" press=openInspector testId="inspector"
      outlet

component NotesList
  view
    text "Notes"

component Compose
  view
    text "Compose"

component Preview
  view
    text "Preview"

component Inspector
  view
    text "Inspector"

component NoteDetail
  props
    id: number
  view
    text `${id}`

component NotFound
  view
    text "404"
"#;

    let plan = Plan::decode(&contract::compile(src).unwrap().encode()).unwrap();
    // Start at compact phone width (390 < 600).
    let inputs = HostInputs {
        viewport: Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        platform: Box::new(Measured),
        column: Column::Web,
    };
    let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
    assert_eq!(engine.open("/").unwrap(), "/");
    let r0 = engine.take_revision().unwrap().expect("initial revision");
    assert_eq!(r0.entries.len(), 1);
    assert_eq!(r0.entries[0].presentation, Presentation::Push as u32);
    assert_eq!(r0.entries[0].modal_group, 0);
    ack(&mut engine, &r0);

    // Push modal sheet `/notes/new`: gets Presentation::Sheet and non-zero modal_group.
    let Answered::Node(Some(compose_btn)) = engine
        .sync(Question::Find {
            test_id: "compose".into(),
        })
        .unwrap()
    else {
        panic!("missing compose button");
    };
    assert_eq!(
        engine.post(Event::Press { node: compose_btn }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    let r1 = engine.take_revision().unwrap().expect("sheet revision");
    let sheet = r1
        .entries
        .iter()
        .find(|e| e.presentation == Presentation::Sheet as u32)
        .expect("sheet entry projected");
    assert_ne!(
        sheet.modal_group, 0,
        "modal entry must carry non-zero modal_group"
    );
    assert_eq!(sheet.modal_group, sheet.visit as u32);
    let sheet_visit = sheet.visit;
    ack(&mut engine, &r1);

    // Reset to `/notes/inspect` on compact width: discards prior visits, mints fresh visit ID,
    // and projects ModalOnCompact as Sheet with non-zero modal_group.
    assert_eq!(engine.reset("/notes/inspect"), Verdict::Accepted);
    let r2 = engine.take_revision().unwrap().expect("reset revision");
    let inspector_compact = r2
        .entries
        .iter()
        .find(|e| e.visit > sheet_visit && e.presentation == Presentation::Sheet as u32)
        .expect("ModalOnCompact projects as Sheet at compact width");
    assert_ne!(inspector_compact.modal_group, 0);
    ack(&mut engine, &r2);

    // Resize to regular tablet width (900 >= 600): ModalOnCompact re-projects as Push with modal_group == 0.
    assert_eq!(
        engine.resize(Viewport {
            width: 900.0,
            height: 700.0,
            font: 16.0,
        }),
        Verdict::Accepted
    );
    let r3 = engine
        .take_revision()
        .unwrap()
        .expect("resize reprojection revision");
    let inspector_regular = r3
        .entries
        .iter()
        .find(|e| e.visit == inspector_compact.visit)
        .expect("inspector entry updated on resize");
    assert_eq!(inspector_regular.presentation, Presentation::Push as u32);
    assert_eq!(inspector_regular.modal_group, 0);
    ack(&mut engine, &r3);

    // Static redirect `/n/42` -> `/notes/42` via replace.
    assert_eq!(engine.replace("/n/42"), Verdict::Accepted);
    let r4 = engine
        .take_revision()
        .unwrap()
        .expect("redirected revision");
    assert!(
        r4.utf8
            .windows(b"/notes/42".len())
            .any(|w| w == b"/notes/42"),
        "static redirect must resolve /n/42 to /notes/42"
    );
    ack(&mut engine, &r4);
}

#[test]
fn dynamic_back_guard_toggle_publishes_updated_entry_without_route_change() {
    let src = r#"
routes nav back="back"
  home "/"
  visit "/visit/:number"

component App
  state guarded = true
  action openVisit
    nav = push(nav, "/visit/1")
  action clearGuard
    guarded = false
  action armGuard
    guarded = true
  action keep
    nav = back(nav)
  view
    main position="absolute" inset=0
      for entry in stack(nav) key=entry.id
        column position="absolute" inset=0
          if entry.name == "home"
            button "Open" press=openVisit testId="open"
          if entry.name == "visit"
            if entry.id == top(nav).id
              button id=(guarded ? "back" : "inactive-back") press=keep testId="back-btn"
                text "Stay"
              button "Clear" press=clearGuard testId="clear"
              button "Arm" press=armGuard testId="arm"
"#;

    let plan = Plan::decode(&contract::compile(src).unwrap().encode()).unwrap();
    let inputs = HostInputs {
        viewport: Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        platform: Box::new(Measured),
        column: Column::Web,
    };
    let mut engine = CoreEngine::new(&plan, 2, inputs).unwrap();
    engine.select_back_guards().unwrap();
    assert_eq!(engine.open("/visit/1").unwrap(), "/visit/1");
    let r0 = engine.take_revision().unwrap().expect("initial revision");
    let visit_entry = r0
        .entries
        .iter()
        .find(|e| e.back_guarded())
        .expect("guarded visit must publish Entry.back_guarded() == true");
    let visit_id = visit_entry.visit;
    ack(&mut engine, &r0);

    // Clear the guard WITHOUT changing the route: Entry must publish back_guarded() == false!
    let Answered::Node(Some(clear_btn)) = engine
        .sync(Question::Find {
            test_id: "clear".into(),
        })
        .unwrap()
    else {
        panic!("missing clear button");
    };
    assert_eq!(
        engine.post(Event::Press { node: clear_btn }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    let r1 = engine
        .take_revision()
        .unwrap()
        .expect("cleared guard revision");
    let updated = r1
        .entries
        .iter()
        .find(|e| e.visit == visit_id)
        .expect("updated entry published when backGuarded changes without route change");
    assert!(
        !updated.back_guarded(),
        "clearing guard id must immediately clear Entry.back_guarded()"
    );
    ack(&mut engine, &r1);

    // Re-arm the guard WITHOUT changing the route: Entry must publish back_guarded() == true!
    let Answered::Node(Some(arm_btn)) = engine
        .sync(Question::Find {
            test_id: "arm".into(),
        })
        .unwrap()
    else {
        panic!("missing arm button");
    };
    assert_eq!(engine.post(Event::Press { node: arm_btn }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let r2 = engine
        .take_revision()
        .unwrap()
        .expect("re-armed guard revision");
    let rearmed = r2
        .entries
        .iter()
        .find(|e| e.visit == visit_id)
        .expect("re-armed entry published");
    assert!(
        rearmed.back_guarded(),
        "re-arming guard id must immediately set Entry.back_guarded()"
    );
}
