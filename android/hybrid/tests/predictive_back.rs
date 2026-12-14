//! Behavioral wire, owner-fencing, P9 isolation, P11 engine-to-Kotlin parity, and host-side JVM
//! regression tests for Android API 34+ interactive Predictive Back (`OnBackAnimationCallback` +
//! `BackEvent`).

#[cfg(exact_native)]
#[path = "wire/tab_back.rs"]
mod tab_back;
mod wire;

use exact_android::entries_delta::{
    decode_entries_tail, encode_entries_tail, extract_entries_with, ENTRIES_TAIL_MAGIC,
};
use exact_android::{FixedMeasure, Session};
use exact_core_engine::{CoreEngine, HostInputs};
use exact_core_plan::StyleColumn;
use exact_engine_api::{
    Acknowledgement, Answered, Engine, Event, Metrics, Question, SafeAreaInsets, StyledPlatform,
    Verdict, Viewport,
};
use exact_plan::Plan;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use wire::Mirror;

const PHONE_VP: Viewport = Viewport {
    width: 390.0,
    height: 844.0,
    font: 16.0,
};

struct FixedPlatform;

impl StyledPlatform for FixedPlatform {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let size = r.runs.first().map_or(16.0, |run| run.style.font_size);
        let chars: usize = r.runs.iter().map(|run| run.text.chars().count()).sum();
        Metrics::new(chars as f32 * size * 0.5, size * 1.2, size * 0.8)
    }
}

const GUARDED_LOWER_STACK_APP: &str = r##"
routes nav:
  home "/"
  detail "/detail"
  extra "/extra"

component App:
  action openDetail:
    nav = push(nav, "/detail")
  action openExtra:
    nav = push(nav, "/extra")
  action guardHome:
    nav = back(nav)
  view:
    column width="100%" height="100%":
      main navigationBack="back" flex=1 min-height=0 width="100%":
        for e in stack(nav) key=e.id:
          column navigationKey=`${e.id}` position="absolute" inset=0:
            if e.name == "home":
              button id="back" press=guardHome testId="home-guard":
                text "Home Guard"
              button press=openDetail testId="open-detail":
                text "Open Detail"
            elif e.name == "detail":
              text "Detail" testId="detail-text"
              button press=openExtra testId="open-extra":
                text "Open Extra"
            else:
              text "Extra" testId="extra-text"
"##;

const DUE_TIMER_PUSH_APP: &str = r##"
routes nav:
  home "/"
  detail "/detail"
  extra "/extra"

component App:
  state armed = false
  action pushExtra:
    armed = false
    nav = push(nav, "/extra")
  action openDetailAndArm:
    nav = push(nav, "/detail")
    armed = true
  task pushLater when armed:
    after(50, pushExtra)
  view:
    column width="100%" height="100%":
      main flex=1 min-height=0 width="100%":
        for e in stack(nav) key=e.id:
          column navigationKey=`${e.id}` position="absolute" inset=0:
            if e.name == "home":
              button press=openDetailAndArm testId="open-and-arm":
                text "Open Detail"
            elif e.name == "detail":
              text "Detail" testId="detail-text"
            else:
              text "Extra" testId="extra-text"
"##;

const PARITY_GUARDED_AND_MODAL_APP: &str = r##"
routes nav:
  home "/"
  detail "/detail"
  guarded "/guarded"
  sheet "/modal" modal
  nested "/modal/nested" modal

component App:
  state guardCount = 0
  state outletGuarded = false
  action openDetail:
    nav = push(nav, "/detail")
  action openOutletGuarded:
    outletGuarded = true
    nav = push(nav, "/detail")
  action openGuarded:
    nav = push(nav, "/guarded")
  action openModal:
    nav = push(nav, "/modal")
  action openNestedModal:
    nav = push(nav, "/modal/nested")
  action interceptBack:
    guardCount = guardCount + 1
  view:
    column width="100%" height="100%":
      main navigationBack="back" flex=1 min-height=0 width="100%":
        if outletGuarded:
          button id="back" press=interceptBack testId="outlet-guard":
            text "Outlet Guard"
        for e in stack(nav) key=e.id:
          column navigationKey=`${e.id}` position="absolute" inset=0:
            if e.name == "home":
              text "Home" testId="home-text"
              button press=openDetail testId="open-detail":
                text "Detail"
              button press=openOutletGuarded testId="open-outlet-guarded":
                text "Outlet Guarded"
              button press=openGuarded testId="open-guarded":
                text "Guarded"
              button press=openModal testId="open-modal":
                text "Modal"
            elif e.name == "detail":
              text "Detail" testId="detail-text"
              button press=openModal testId="open-modal-from-detail":
                text "Modal"
            elif e.name == "guarded":
              text `Guarded ${guardCount}` testId="guarded-text"
              button id="back" press=interceptBack testId="guarded-back":
                text "Guard"
            elif e.name == "sheet":
              text "Modal Sheet" testId="modal-text"
              button press=openNestedModal testId="open-nested-modal":
                text "Nested Modal"
            else:
              text "Nested Modal Sheet" testId="nested-modal-text"
"##;

const PARITY_TABBED_APP: &str = r##"
routes nav:
  tab inbox "/":
    item "/inbox/:id"
  tab settings "/settings":
    sub "/settings/sub"

component App:
  action openItem:
    nav = push(nav, "/inbox/42")
  action openSub:
    nav = push(nav, "/settings/sub")
  action switchSettings:
    nav = select(nav, "settings")
  action switchInbox:
    nav = select(nav, "inbox")
  view:
    column width="100%" height="100%":
      main navigationBack="back" flex=1 min-height=0 width="100%" position="relative":
        for t in nav.tabs key=t.name:
          column position="absolute" inset=0:
            for e in t.stack key=e.id:
              column navigationKey=`${e.id}` navigationBar="none" position="absolute" inset=0:
                if e.name == "inbox":
                  text "Inbox Root"
                  button press=openItem testId="open-item":
                    text "Open Item"
                elif e.name == "item":
                  text "Inbox Item" testId="inbox-item"
                elif e.name == "settings":
                  text "Settings Root" testId="settings-root"
                  button press=openSub testId="open-sub":
                    text "Open Sub"
                else:
                  text "Settings Sub" testId="settings-sub"
      row height=48 width="100%":
        button press=switchInbox testId="tab-inbox":
          text "Inbox"
        button press=switchSettings testId="tab-settings":
          text "Settings"
"##;

const PARITY_WIDE_SPLIT_APP: &str = r##"
routes nav:
  inbox "/" split Inbox width=280 minWidth=600 empty=NoMessage:
    thread "/inbox/:id: uint" Thread
  notfound NotFound

component App:
  view:
    main width="100%" height="100%":
      outlet

component Inbox:
  action openFirst:
    nav = push(nav, "/inbox/7")
  view:
    column width="100%" height="100%":
      text "Inbox"
      button press=openFirst testId="open-first":
        text "Open 7"

component Thread:
  props:
    id: number
  action openNext:
    nav = push(nav, "/inbox/8")
  view:
    column width="100%" height="100%":
      text `Thread ${id}` testId=`thread-${id}`
      button press=openNext testId=`open-next-${id}`:
        text "Next"

component NoMessage:
  view:
    text "Pick a message"

component NotFound:
  props:
    url: string
  view:
    text url
"##;

#[cfg(all(exact_native, exact_dialogs))]
const ROUTED_PENDING_DIALOG_APP: &str = r##"
routes nav:
  home "/"
  detail "/detail"
  extra "/extra"

component App:
  state ticks = 0
  action openDetail:
    nav = push(nav, "/detail")
  action touchAndShowImperative:
    ticks = ticks + 1
    showModal("imp-sheet")
  action touchForDeclarative:
    ticks = ticks + 1
  action pushAfterClose:
    nav = push(nav, "/extra")
  view:
    column width="100%" height="100%":
      main flex=1 min-height=0 width="100%":
        for e in stack(nav) key=e.id:
          column navigationKey=`${e.id}` position="absolute" inset=0:
            if e.name == "home":
              button press=openDetail testId="open-detail":
                text "Detail"
            elif e.name == "detail":
              text `Detail ${ticks}` testId="detail-text"
              button press=touchAndShowImperative testId="open-imp":
                text "Open Imperative"
              button commandfor="decl-sheet" command="show-modal" press=touchForDeclarative testId="open-decl":
                text "Open Declarative"
            else:
              text "Extra" testId="extra-text"
      dialog id="imp-sheet" closedby="any" testId="imp-dialog":
        column width="100%" height=200:
          text "Imperative Sheet"
          button commandfor="decl-sheet" command="show-modal" press=touchForDeclarative testId="open-decl-from-imp":
            text "Stack Declarative"
      dialog id="decl-sheet" closedby="any" close=pushAfterClose testId="decl-dialog":
        column width="100%" height=200:
          text "Declarative Sheet"
          button commandfor="decl-sheet" command="close" testId="close-decl":
            text "Close Declarative"
"##;

#[cfg(all(exact_native, exact_dialogs))]
const STACKED_DIALOGS_APP: &str = r##"
component App:
  view:
    column width="100%" height="100%":
      button commandfor="sheet-a" command="show-modal" testId="open-a":
        text "Open A"
      dialog id="sheet-a" closedby="any" testId="dialog-a":
        column width="100%" height=240:
          text "Sheet A"
          button commandfor="sheet-b" command="show-modal" testId="open-b":
            text "Open B"
      dialog id="sheet-b" closedby="any" testId="dialog-b":
        column width="100%" height=200:
          text "Sheet B"
          button commandfor="sheet-a" command="request-close" testId="req-close-a-from-b":
            text "Request Close A"
"##;

fn take_and_apply(engine: &mut CoreEngine, snap: &mut exact_scene::Snapshot) -> u64 {
    while engine.run() != Verdict::Idle {}
    let rev = engine
        .take_revision()
        .expect("take revision")
        .expect("expected revision");
    let rev_num = rev.header.revision;
    snap.apply(&rev).expect("apply scene revision");
    let ack = Acknowledgement::new(
        rev.header.session,
        rev.header.revision,
        rev.header.generation,
    );
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    rev_num
}

fn boot_session_viewport(source: &str, width: f32, height: f32) -> Session {
    let plan = contract::compile(source)
        .expect("compile contract")
        .encode();
    Session::boot(
        &plan,
        1,
        Viewport {
            width,
            height,
            font: 16.0,
        },
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .expect("boot session")
}

fn boot_session(source: &str) -> Session {
    boot_session_viewport(source, 390.0, 844.0)
}

fn decode_entr_from_delta(delta: &[u8]) -> Vec<exact_android::entries_delta::EntryDeltaRow> {
    let magic = ENTRIES_TAIL_MAGIC.to_le_bytes();
    (0..delta.len().saturating_sub(4))
        .rev()
        .find_map(|pos| {
            (delta[pos..pos + 4] == magic)
                .then(|| decode_entries_tail(&delta[pos..]))
                .flatten()
        })
        .expect("ENTR tail in delta")
}

#[test]
fn entries_delta_strips_back_guarded_bit_from_wire_order_and_marks_back_top() {
    let compiled = contract::compile(GUARDED_LOWER_STACK_APP).expect("compile guarded stack app");
    let plan = Plan::decode(&compiled.encode()).expect("decode plan");
    let mut engine = CoreEngine::new(
        plan,
        1,
        HostInputs {
            viewport: PHONE_VP,
            platform: Box::new(FixedPlatform),
            column: StyleColumn::Web,
        },
    )
    .expect("create CoreEngine");
    engine.select_back_guards().expect("enable back guards");
    engine.open("/").expect("open home");
    let mut snap = exact_scene::Snapshot::default();
    let _ = take_and_apply(&mut engine, &mut snap);

    let initial_rows = extract_entries_with(&snap, &[], None, None);
    assert_eq!(initial_rows.len(), 1);
    assert!(initial_rows[0].back_guarded, "home route is back-guarded");
    assert_eq!(
        initial_rows[0].order & (1 << 31),
        0,
        "wire order must strip bit 31 BACK_GUARDED flag"
    );

    // Push unguarded detail over guarded home; guarded home's wire order must stay < detail's order,
    // selected_orders range checks must still select it, and is_back_top marks only detail.
    let open_id = match engine
        .sync(Question::Find {
            test_id: "open-detail".into(),
        })
        .expect("find open-detail")
    {
        Answered::Node(Some(id)) => id,
        other => panic!("missing open-detail node: {other:?}"),
    };
    assert_eq!(engine.post(Event::Press { node: open_id }), Verdict::Queued);
    let _ = take_and_apply(&mut engine, &mut snap);

    let top_visit = engine.back_top_visit();
    let raw_rows = extract_entries_with(&snap, &[], Some(0..2), top_visit);
    let mut tail = Vec::new();
    encode_entries_tail(&mut tail, &raw_rows);
    let pushed_rows = decode_entries_tail(&tail).expect("decode ENTR tail");
    assert_eq!(pushed_rows.len(), 2);
    let guarded_home = pushed_rows
        .iter()
        .find(|r| r.back_guarded)
        .expect("guarded lower entry");
    let unguarded_detail = pushed_rows
        .iter()
        .find(|r| !r.back_guarded)
        .expect("unguarded top entry");
    assert!(
        guarded_home.selected,
        "selected_orders range must match entry.stack_order() with bit 31 stripped"
    );
    assert!(!guarded_home.is_back_top);
    assert!(unguarded_detail.is_back_top);
    assert_eq!(Some(unguarded_detail.visit), top_visit);
    assert_eq!(
        guarded_home.order & (1 << 31),
        0,
        "covered guarded entry wire order must not carry bit 31"
    );
    assert!(
        guarded_home.order < unguarded_detail.order,
        "guarded lower entry order ({}) must remain below unguarded top entry ({})",
        guarded_home.order,
        unguarded_detail.order
    );
}

#[cfg(exact_native)]
#[test]
fn session_wire_strips_back_guarded_bit_from_entr_tail() {
    // Works under `--cfg exact_native` alone (without `--cfg exact_dialogs`) because
    // core_engine::boot_with_plan enables back_guards whenever the plan requires them.
    let mut session = boot_session(GUARDED_LOWER_STACK_APP);
    let first = session.take_and_acknowledge_delta().expect("initial delta");
    let mut mirror = Mirror::default();
    mirror.apply(&first);
    let open_id = mirror
        .by_test_id("open-detail")
        .expect("open-detail button");
    let open_gen = mirror.nodes[&open_id].generation;
    assert!(session.press(mirror.revision, open_id, open_gen, 10));
    let second = session
        .take_and_acknowledge_delta()
        .expect("pushed detail delta");
    let pushed_rows = decode_entr_from_delta(&second);
    assert_eq!(pushed_rows.len(), 2);
    let guarded_home = pushed_rows
        .iter()
        .find(|r| r.back_guarded)
        .expect("guarded home entry");
    let unguarded_detail = pushed_rows
        .iter()
        .find(|r| !r.back_guarded)
        .expect("unguarded detail entry");
    assert_eq!(guarded_home.order & (1 << 31), 0);
    assert!(guarded_home.order < unguarded_detail.order);
    assert!(unguarded_detail.is_back_top);
    assert!(!guarded_home.is_back_top);
}

#[test]
fn back_if_visit_refuses_stale_swipe_during_withheld_publication_and_seeded_unqualified_fails() {
    let setup = || {
        let mut session = boot_session(GUARDED_LOWER_STACK_APP);
        let d0 = session.take_and_acknowledge_delta().expect("home delta");
        let mut mirror = Mirror::default();
        mirror.apply(&d0);
        let open_detail = mirror.by_test_id("open-detail").expect("open-detail");
        assert!(session.press(
            mirror.revision,
            open_detail,
            mirror.nodes[&open_detail].generation,
            10
        ));
        // Take Detail's delta WITHOUT acknowledging it: publication stays InFlight (withheld).
        let d1 = session.take_delta().expect("detail delta").to_vec();
        mirror.apply(&d1);
        let visit_b = decode_entr_from_delta(&d1)
            .into_iter()
            .find(|r| r.is_back_top)
            .expect("detail entry")
            .visit;

        // Owner advances to Extra (visit C) while Detail's delta is still in flight.
        let open_extra = mirror.by_test_id("open-extra").expect("open-extra");
        assert!(session.press(
            mirror.revision,
            open_extra,
            mirror.nodes[&open_extra].generation,
            20
        ));
        assert!(
            session.take_delta().is_none(),
            "Extra's publication must remain withheld while Detail is in flight"
        );
        let visit_c = session.back_top_visit().expect("live top is Extra");
        assert_ne!(visit_b, visit_c);
        (session, visit_b, visit_c)
    };

    // 1. Real path: back_if_visit(visit_b) refuses because live top is already visit_c.
    let (mut fenced, visit_b, visit_c) = setup();
    assert!(
        !fenced.back_if_visit(visit_b, 30),
        "stale swipe for Detail must be refused once owner pushed Extra"
    );
    assert_eq!(
        fenced.back_top_visit(),
        Some(visit_c),
        "Extra must remain on top after stale swipe refusal"
    );
    // Matching visit_c commits cleanly.
    assert!(fenced.back_if_visit(visit_c, 40));
    assert_eq!(fenced.back_top_visit(), Some(visit_b));

    // 2. Seeded failure (W1): unqualified back() pops the newly pushed Extra route.
    let (mut seeded, visit_b_seeded, visit_c_seeded) = setup();
    assert_ne!(visit_b_seeded, visit_c_seeded);
    assert!(seeded.back(30));
    assert_eq!(
        seeded.back_top_visit(),
        Some(visit_b_seeded),
        "seeded unqualified back() erroneously pops Extra"
    );
}

#[test]
fn post_back_for_visit_drops_when_due_timer_pushes_new_route_before_dispatch() {
    // Regression: a due timer action queued/fired right before Event::Back dispatches pushes Extra
    // (visit C) after Detail (visit B) was live at posting time. post_back_for_visit(B) validates
    // inside CoreEngine::run() AFTER due work and drops cleanly instead of popping Extra.
    let setup = || {
        let compiled = contract::compile(DUE_TIMER_PUSH_APP).expect("compile due timer push app");
        let plan = Plan::decode(&compiled.encode()).expect("decode plan");
        let mut engine = CoreEngine::new(
            plan,
            1,
            HostInputs {
                viewport: PHONE_VP,
                platform: Box::new(FixedPlatform),
                column: StyleColumn::Web,
            },
        )
        .expect("create CoreEngine");
        engine.open("/").expect("open home");
        let mut snap = exact_scene::Snapshot::default();
        let _ = take_and_apply(&mut engine, &mut snap);

        let open_id = match engine
            .sync(Question::Find {
                test_id: "open-and-arm".into(),
            })
            .expect("find open-and-arm")
        {
            Answered::Node(Some(id)) => id,
            other => panic!("missing open-and-arm node: {other:?}"),
        };
        assert_eq!(engine.post(Event::Press { node: open_id }), Verdict::Queued);
        let _ = take_and_apply(&mut engine, &mut snap);
        let visit_b = engine.back_top_visit().expect("Detail is live top");
        // Queue a Clock advance past the 50ms deadline FIRST, then queue Back before running!
        assert_eq!(
            engine.post(Event::Clock { by_ms: Some(60.0) }),
            Verdict::Queued
        );
        (engine, visit_b)
    };

    // 1. Real path: post_back_fenced(Some(visit_b)) drops after the due timer pushes Extra.
    let (mut fenced, visit_b) = setup();
    assert_eq!(fenced.post_back_fenced(Some(visit_b)), Verdict::Queued);
    assert_eq!(fenced.run(), Verdict::Accepted); // clock fires `after 50`, pushing Extra
    let visit_c = fenced.back_top_visit().expect("Extra pushed by due timer");
    assert_ne!(visit_b, visit_c);
    assert_eq!(
        fenced.run(),
        Verdict::Dropped,
        "visit-fenced Back must drop at dispatch time after due timer pushed Extra"
    );
    assert_eq!(
        fenced.back_top_visit(),
        Some(visit_c),
        "Extra stays on top after fenced Back drops"
    );

    // 2. Seeded failure (W1): unqualified Event::Back pops Extra.
    let (mut seeded, visit_b_seeded) = setup();
    assert_eq!(seeded.post(Event::Back), Verdict::Queued);
    assert_eq!(seeded.run(), Verdict::Accepted);
    assert_eq!(seeded.run(), Verdict::Accepted);
    assert_eq!(
        seeded.back_top_visit(),
        Some(visit_b_seeded),
        "seeded unqualified Event::Back erroneously pops Extra"
    );
}

#[cfg(all(exact_native, exact_dialogs))]
#[test]
fn light_dismiss_refuses_non_topmost_stacked_dialog_while_request_close_and_programmatic_cascade() {
    let mut session = boot_session(STACKED_DIALOGS_APP);
    let d0 = session.take_and_acknowledge_delta().expect("initial delta");
    let mut mirror = Mirror::default();
    mirror.apply(&d0);

    // Open Sheet A, then stack Sheet B above Sheet A.
    let open_a = mirror.by_test_id("open-a").expect("open-a");
    assert!(session.press(
        mirror.revision,
        open_a,
        mirror.nodes[&open_a].generation,
        10
    ));
    let d1 = session.take_and_acknowledge_delta().expect("sheet-a delta");
    mirror.apply(&d1);

    let open_b = mirror.any_by_test_id("open-b")[0];
    assert!(session.press(
        mirror.revision,
        open_b,
        mirror.nodes[&open_b].generation,
        20
    ));
    let d2 = session.take_and_acknowledge_delta().expect("sheet-b delta");
    mirror.apply(&d2);

    let dialog_a = mirror.any_by_test_id("dialog-a")[0];
    let dialog_b = mirror.any_by_test_id("dialog-b")[0];
    let gen_a = mirror.nodes[&dialog_a].generation;
    let gen_b = mirror.nodes[&dialog_b].generation;

    // 1. Light-dismiss targeting non-topmost Sheet A must be refused without closing Sheet B.
    assert!(
        !session.dismiss_dialog(dialog_a, gen_a, true, 30),
        "non-topmost light-dismiss must be refused"
    );
    if let Some(sync_delta) = session.take_and_acknowledge_delta() {
        mirror.apply(&sync_delta);
    }

    // 2. Declarative `commandfor="sheet-a" command="request-close"` from inside Sheet B MUST
    //    cascade and close both Sheet B and Sheet A (matching Apple DialogHost.requestClose).
    let req_close_a = mirror.any_by_test_id("req-close-a-from-b")[0];
    assert!(session.press(
        mirror.revision,
        req_close_a,
        mirror.nodes[&req_close_a].generation,
        35
    ));
    while let Some(delta) = session.take_and_acknowledge_delta() {
        mirror.apply(&delta);
    }
    assert!(
        !session.dismiss_dialog(dialog_b, gen_b, true, 40),
        "declarative request-close on Sheet A must cascade stacked Sheet B"
    );
    assert!(
        !session.dismiss_dialog(dialog_a, gen_a, true, 41),
        "declarative request-close must close Sheet A"
    );

    // 3. Re-open A and B, verify topmost light-dismiss closes B leaving A open, then A closes.
    let open_a = mirror.by_test_id("open-a").expect("open-a 2");
    assert!(session.press(
        mirror.revision,
        open_a,
        mirror.nodes[&open_a].generation,
        50
    ));
    let d3 = session.take_and_acknowledge_delta().expect("reopen-a");
    mirror.apply(&d3);
    let open_b = mirror.any_by_test_id("open-b")[0];
    assert!(session.press(
        mirror.revision,
        open_b,
        mirror.nodes[&open_b].generation,
        60
    ));
    let d4 = session.take_and_acknowledge_delta().expect("reopen-b");
    mirror.apply(&d4);
    let dialog_a = mirror.any_by_test_id("dialog-a")[0];
    let dialog_b = mirror.any_by_test_id("dialog-b")[0];
    let gen_a = mirror.nodes[&dialog_a].generation;
    let gen_b = mirror.nodes[&dialog_b].generation;
    assert!(session.dismiss_dialog(dialog_b, gen_b, true, 70));
    let d5 = session.take_and_acknowledge_delta().expect("close-b delta");
    mirror.apply(&d5);
    assert!(
        session.dismiss_dialog(dialog_a, gen_a, true, 80),
        "Sheet A is now topmost and dismissable"
    );
    let _ = session.take_and_acknowledge_delta();

    // 4. Re-open A and B, verify programmatic close_dialog_and_notify(A) still cascades B.
    let open_a = mirror.by_test_id("open-a").expect("open-a 3");
    assert!(session.press(
        mirror.revision,
        open_a,
        mirror.nodes[&open_a].generation,
        90
    ));
    let d6 = session.take_and_acknowledge_delta().expect("reopen-a 2");
    mirror.apply(&d6);
    let open_b = mirror.any_by_test_id("open-b")[0];
    assert!(session.press(
        mirror.revision,
        open_b,
        mirror.nodes[&open_b].generation,
        100
    ));
    let d7 = session.take_and_acknowledge_delta().expect("reopen-b 2");
    mirror.apply(&d7);
    let dialog_a = mirror.any_by_test_id("dialog-a")[0];
    assert!(session.close_dialog_and_notify(dialog_a, 110));
    let _ = session.take_and_acknowledge_delta();
    assert!(
        !session.dismiss_dialog(dialog_b, gen_b, true, 120),
        "programmatic close of Sheet A must still cascade stacked Sheet B"
    );
}

#[cfg(all(exact_native, exact_dialogs))]
#[test]
fn pending_dialog_presentation_blocks_activity_back_before_acknowledgment() {
    let mut session = boot_session(ROUTED_PENDING_DIALOG_APP);
    let d0 = session.take_and_acknowledge_delta().expect("initial delta");
    let mut mirror = Mirror::default();
    mirror.apply(&d0);

    let open_detail = mirror.by_test_id("open-detail").expect("open-detail");
    assert!(session.press(
        mirror.revision,
        open_detail,
        mirror.nodes[&open_detail].generation,
        10
    ));
    let d1 = session.take_and_acknowledge_delta().expect("detail delta");
    mirror.apply(&d1);
    let detail_visit = session.back_top_visit().expect("detail top visit");

    // 1. Imperative showModal("imp-sheet") with delta taken but acknowledgment withheld:
    //    `dialogs.open` is still empty while `in_flight` holds ShowModal. Activity Back must be refused.
    let open_imp = mirror.by_test_id("open-imp").expect("open-imp");
    assert!(session.press(
        mirror.revision,
        open_imp,
        mirror.nodes[&open_imp].generation,
        20
    ));
    let in_flight_imp = session.take_delta().expect("imperative dialog delta");
    mirror.apply(in_flight_imp);
    let exact_android::FlightState::InFlight {
        flight_seq: imp_seq,
        revision: imp_rev,
        generation: imp_gen,
        ..
    } = session.flight_state()
    else {
        panic!("expected InFlight delta");
    };
    assert!(
        !session.back_if_visit(detail_visit, 25),
        "fenced Back must refuse while imperative showModal is in flight before ack"
    );
    assert!(
        !session.back(26),
        "direct Back must refuse while imperative showModal is in flight before ack"
    );
    assert_eq!(session.back_top_visit(), Some(detail_visit));
    assert!(session.acknowledge_delta(imp_seq, imp_rev, imp_gen));
    while let Some(delta) = session.take_and_acknowledge_delta() {
        mirror.apply(&delta);
    }
    let imp_dialog = mirror.any_by_test_id("imp-dialog")[0];
    let imp_dialog_gen = mirror.nodes[&imp_dialog].generation;
    // 2. While `imp-dialog` is open, a deferred declarative `show-modal` for `decl-sheet` must
    //    refuse BOTH Activity Back AND light-dismiss on the older `imp-dialog`.
    let stack_decl = mirror.any_by_test_id("open-decl-from-imp")[0];
    assert!(session.press(
        mirror.revision,
        stack_decl,
        mirror.nodes[&stack_decl].generation,
        30
    ));
    assert!(!session.back_if_visit(detail_visit, 31));
    assert!(!session.back(32));
    assert!(
        !session.dismiss_dialog(imp_dialog, imp_dialog_gen, true, 33),
        "light-dismiss on lower open sheet must refuse while newer dialog is pending presentation"
    );
    while let Some(delta) = session.take_and_acknowledge_delta() {
        mirror.apply(&delta);
    }
    // 3. Declarative `command="close"` whose close handler pushes `/extra` emits a tail-only delta:
    //    `ENTR` must preserve `detail_visit` as `is_back_top` for the displayed snapshot until `/extra` lands.
    let close_decl = mirror.any_by_test_id("close-decl")[0];
    assert!(session.press(
        mirror.revision,
        close_decl,
        mirror.nodes[&close_decl].generation,
        50
    ));
    let tail_delta = session
        .take_and_acknowledge_delta()
        .expect("tail-only close delta");
    let tail_entries = decode_entr_from_delta(&tail_delta);
    assert!(
        tail_entries.iter().any(|e| e.visit == detail_visit && e.is_back_top),
        "tail-only delta after close-handler navigation must keep snapshot's top visit as is_back_top"
    );
    while let Some(delta) = session.take_and_acknowledge_delta() {
        mirror.apply(&delta);
    }
    assert!(session.close_dialog_and_notify(imp_dialog, 55));
    while let Some(delta) = session.take_and_acknowledge_delta() {
        mirror.apply(&delta);
    }
    let extra_visit = session
        .back_top_visit()
        .expect("Extra pushed by close handler");
    assert_ne!(extra_visit, detail_visit);
    assert!(session.back_if_visit(extra_visit, 60));
    assert_eq!(session.back_top_visit(), Some(detail_visit));
    assert!(session.back_if_visit(detail_visit, 70));
    assert_eq!(session.back_top_visit(), None);
}

#[cfg(all(exact_native, exact_dialogs))]
#[test]
fn due_timer_show_modal_blocks_fenced_and_direct_back_at_engine_dispatch() {
    const TIMER_MODAL_APP: &str = r##"
routes nav:
  home "/"
  detail "/detail"

component App:
  state armed = false
  action openDetailAndArm:
    nav = push(nav, "/detail")
    armed = true
  action openModalLater:
    armed = false
    showModal("due-sheet")
  task fireLater when armed:
    after(50, openModalLater)
  view:
    column width="100%" height="100%":
      main flex=1 min-height=0 width="100%":
        for e in stack(nav) key=e.id:
          column navigationKey=`${e.id}` position="absolute" inset=0:
            if e.name == "home":
              button press=openDetailAndArm testId="open-and-arm":
                text "Open Detail"
            else:
              text "Detail" testId="detail-text"
      dialog id="due-sheet" closedby="any" testId="due-dialog":
        column width="100%" height=200:
          text "Due Modal"
"##;

    let setup = || {
        let compiled = contract::compile(TIMER_MODAL_APP).expect("compile timer modal app");
        let plan = Plan::decode(&compiled.encode()).expect("decode plan");
        let mut engine = CoreEngine::new(
            plan,
            1,
            HostInputs {
                viewport: PHONE_VP,
                platform: Box::new(FixedPlatform),
                column: StyleColumn::Web,
            },
        )
        .expect("create CoreEngine");
        engine
            .select_dialog_commands()
            .expect("select dialog commands");
        engine.open("/").expect("open home");
        let mut snap = exact_scene::Snapshot::default();
        let _ = take_and_apply(&mut engine, &mut snap);

        let open_id = match engine
            .sync(Question::Find {
                test_id: "open-and-arm".into(),
            })
            .expect("find")
        {
            Answered::Node(Some(id)) => id,
            other => panic!("missing open-and-arm node: {other:?}"),
        };
        assert_eq!(engine.post(Event::Press { node: open_id }), Verdict::Queued);
        let _ = take_and_apply(&mut engine, &mut snap);
        let detail_visit = engine.back_top_visit().expect("Detail is live top");
        assert_eq!(
            engine.post(Event::Clock { by_ms: Some(60.0) }),
            Verdict::Queued
        );
        (engine, detail_visit)
    };

    // Fenced visit Back and Android direct fenced Back must drop when a due timer stages showModal.
    let (mut fenced, detail_visit) = setup();
    assert_eq!(fenced.post_back_fenced(Some(detail_visit)), Verdict::Queued);
    assert_eq!(fenced.run(), Verdict::Accepted);
    assert!(fenced.has_pending_dialog_show());
    assert_eq!(fenced.run(), Verdict::Dropped);
    assert_eq!(fenced.back_top_visit(), Some(detail_visit));

    let (mut direct, detail_visit_direct) = setup();
    assert_eq!(direct.post_back_fenced(None), Verdict::Queued);
    assert_eq!(direct.run(), Verdict::Accepted);
    assert!(direct.has_pending_dialog_show());
    assert_eq!(direct.run(), Verdict::Dropped);
    assert_eq!(direct.back_top_visit(), Some(detail_visit_direct));

    let (mut unfenced, _) = setup();
    assert_eq!(unfenced.post(Event::Back), Verdict::Queued);
    assert_eq!(unfenced.run(), Verdict::Accepted);
    assert!(unfenced.has_pending_dialog_show());
    assert_eq!(unfenced.run(), Verdict::Accepted);
    assert_eq!(unfenced.back_top_visit(), None);

    // Light-dismiss RequestClose fenced via fence_last_queued_for_dialog drops when a due timer
    // stages showModal before dispatch (preventing lower-sheet dismissal underneath a due sheet).
    let (mut dlg_fenced, _) = setup();
    let req = Event::Native {
        target: exact_scene::Target::new(2, 1, 1),
        kind: exact_scene::NativeEvent::RequestClose,
        request: 7,
        value: String::new(),
    };
    assert_eq!(dlg_fenced.post(req), Verdict::Queued);
    dlg_fenced.fence_last_queued_for_dialog();
    assert_eq!(dlg_fenced.run(), Verdict::Accepted);
    assert!(dlg_fenced.has_pending_dialog_show());
    assert_eq!(dlg_fenced.run(), Verdict::Dropped);
}

#[cfg(all(exact_native, not(exact_dialogs)))]
#[test]
fn routed_without_dialogs_enforces_back_guards() {
    let mut session = boot_session(PARITY_GUARDED_AND_MODAL_APP);
    let d0 = session.take_and_acknowledge_delta().expect("initial delta");
    let mut mirror = Mirror::default();
    mirror.apply(&d0);

    let open_guarded = mirror.by_test_id("open-guarded").expect("open-guarded");
    assert!(session.press(
        mirror.revision,
        open_guarded,
        mirror.nodes[&open_guarded].generation,
        10
    ));
    let d1 = session.take_and_acknowledge_delta().expect("guarded delta");
    mirror.apply(&d1);
    let entries = decode_entr_from_delta(&d1);
    let guarded_visit = session.back_top_visit().expect("guarded top visit");
    let top_row = entries
        .iter()
        .find(|e| e.visit == guarded_visit)
        .expect("guarded ENTR row");
    assert!(top_row.is_back_top && top_row.back_guarded);
    assert!(session.back_if_visit(guarded_visit, 20));
    assert_eq!(session.back_top_visit(), Some(guarded_visit));
}

#[cfg(exact_native)]
#[test]
fn rooted_depth_1_modal_does_not_enable_predictive_back() {
    let compiled = contract::compile(PARITY_GUARDED_AND_MODAL_APP).expect("compile modal app");
    let app = exact_android::window::AndroidApp::from_bytes(&compiled.encode())
        .expect("build AndroidApp");
    let mut session = Session::new_in_app(
        &app,
        9,
        false,
        true,
        "/modal",
        None,
        PHONE_VP,
        SafeAreaInsets::default(),
        FixedMeasure,
        || {},
    )
    .expect("boot rooted modal session");
    let d0 = session
        .take_and_acknowledge_delta()
        .expect("rooted modal delta");
    let entries = decode_entr_from_delta(&d0);
    assert_eq!(entries.len(), 1);
    assert_eq!(session.back_top_visit(), None);
    assert!(
        !entries[0].is_back_top && !exact_android::entries_delta::predictive_back_enabled(&entries)
    );
}

#[test]
fn android_predictive_back_structural_and_p9_isolation_contracts_hold() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let manifest =
        fs::read_to_string(root.join("app/src/main/AndroidManifest.xml")).expect("read manifest");
    let canvas_kt =
        fs::read_to_string(root.join("app/src/main/java/exact/android/ExactCanvasView.kt"))
            .expect("read ExactCanvasView.kt");
    let stub_kt =
        fs::read_to_string(root.join("app/src/main/java/exact/android/ExactPredictiveBackStub.kt"))
            .expect("read ExactPredictiveBackStub.kt");
    let dialog_kt =
        fs::read_to_string(root.join("app/src/main/java/exact/android/dialogs/ExactDialogHost.kt"))
            .expect("read dialogs/ExactDialogHost.kt");
    let dialog_stub_kt =
        fs::read_to_string(root.join("app/src/main/java/exact/android/ExactDialogHostStub.kt"))
            .expect("read ExactDialogHostStub.kt");
    let build_sh = fs::read_to_string(root.join("build.sh")).expect("read build.sh");

    // Manifest opt-in for Android 14+ predictive back animations.
    assert!(manifest.contains("android:enableOnBackInvokedCallback=\"true\""));

    // ExactCanvasView preserves the exact single inactive-route paint gate anchor at rest.
    assert_eq!(
        canvas_kt
            .matches("if (node.isCovered || (node.isDialogRoot && !allowDialogRoot)")
            .count(),
        1,
        "ExactCanvasView.kt must preserve the inactive-route paint gate anchor"
    );

    // P9 zero-cost stub isolation: unrouted apps never link route-stack predictive back classes,
    // and dialog-only apps link dialogs/ExactDialogHost.kt without depending on ExactPredictiveBack.
    assert!(stub_kt.contains("const val ENABLED: Boolean = false"));
    for forbidden in [
        "OnBackAnimationCallback",
        "BackEvent",
        "RenderNode",
        "Path(",
    ] {
        assert!(
            !stub_kt.contains(forbidden),
            "ExactPredictiveBackStub.kt must not reference `{forbidden}`"
        );
    }
    assert!(
        !dialog_kt.contains("ExactPredictiveBack"),
        "dialogs/ExactDialogHost.kt must be self-contained so dialog-only apps need no route predictive-back code"
    );
    assert!(build_sh.contains("--has-routes"));
    assert!(build_sh.contains("ExactPredictiveBackStub.kt"));
    assert!(build_sh.contains("predictiveback/*.kt"));

    // ExactDialogHostStub remains free of Android Dialog / AlertDialog / JNI references.
    for forbidden in ["AlertDialog", "android.app.Dialog", "DialogNative"] {
        assert!(!dialog_stub_kt.contains(forbidden));
    }

    // 1,500-line file cap on every predictive-back Kotlin file.
    for rel in [
        "app/src/main/java/exact/android/ExactActivity.kt",
        "app/src/main/java/exact/android/ExactCanvasView.kt",
        "app/src/main/java/exact/android/ExactFieldHost.kt",
        "app/src/main/java/exact/android/ExactPredictiveBackStub.kt",
        "app/src/main/java/exact/android/predictiveback/ExactPredictiveBack.kt",
        "app/src/main/java/exact/android/predictiveback/ExactPredictiveBackRenderer.kt",
        "app/src/main/java/exact/android/dialogs/ExactDialogHost.kt",
        "app/src/main/java/exact/android/dialogs/SheetPredictiveBackState.kt",
        "app/src/main/java/exact/android/ExactDialogHostStub.kt",
    ] {
        let content =
            fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"));
        let lines = content.lines().count();
        assert!(lines <= 1500, "{rel} has {lines} lines (cap 1500)");
    }
}

struct ParityCase {
    name: String,
    deltas: Vec<Vec<u8>>,
    expected_outgoing_visit: u64,
    expected_outgoing_node_id: u32,
    expected_back_guarded: bool,
    expected_incoming_node_ids: Vec<u32>,
}

/// Drive a real `Session` to a pushed state, capture every wire `delta_buf`, execute `session.back()`,
/// and derive the exact expected outgoing/incoming target from the engine's real Back transition.
fn capture_parity(
    name: &str,
    source: &str,
    vp: (f32, f32),
    button_sequence: &[&str],
    expect_guarded_refusal: bool,
) -> ParityCase {
    let mut session = boot_session_viewport(source, vp.0, vp.1);
    let mut deltas = Vec::new();
    let mut mirror = Mirror::default();
    let d0 = session.take_and_acknowledge_delta().expect("initial delta");
    mirror.apply(&d0);
    deltas.push(d0);

    let mut now = 10u64;
    for test_id in button_sequence {
        let id = mirror
            .by_test_id(test_id)
            .unwrap_or_else(|| panic!("{name}: missing button {test_id}"));
        let gen = mirror.nodes[&id].generation;
        assert!(session.press(mirror.revision, id, gen, now));
        now += 10;
        let delta = session
            .take_and_acknowledge_delta()
            .unwrap_or_else(|| panic!("{name}: missing delta after {test_id}"));
        mirror.apply(&delta);
        deltas.push(delta);
    }

    let before_entries = decode_entr_from_delta(deltas.last().unwrap());
    let before_covered: BTreeSet<u32> = before_entries
        .iter()
        .filter(|e| {
            mirror
                .nodes
                .get(&e.node_id)
                .is_some_and(|n| (n.flags & wire::COVERED) != 0)
        })
        .map(|e| e.node_id)
        .collect();
    let expected_top_visit = session
        .back_top_visit()
        .unwrap_or_else(|| panic!("{name}: expected poppable top visit"));
    let outgoing_row = before_entries
        .iter()
        .find(|e| e.visit == expected_top_visit)
        .unwrap_or_else(|| panic!("{name}: missing top entry for visit {expected_top_visit}"));
    assert!(
        outgoing_row.is_back_top,
        "{name}: ENTR wire row for top visit must carry is_back_top flag"
    );
    assert_eq!(
        before_entries.iter().filter(|e| e.is_back_top).count(),
        1,
        "{name}: exactly one ENTR row may carry is_back_top"
    );

    assert!(session.back(now));
    if let Some(after_delta) = session.take_and_acknowledge_delta() {
        mirror.apply(&after_delta);
    }
    let after_top = session.back_top_visit();
    if expect_guarded_refusal {
        assert!(
            outgoing_row.back_guarded,
            "{name}: guarded route MUST emit back_guarded == true on ENTR wire"
        );
        assert_eq!(
            after_top,
            Some(expected_top_visit),
            "{name}: guarded route MUST intercept and refuse Back without popping"
        );
    } else {
        assert_ne!(
            after_top,
            Some(expected_top_visit),
            "{name}: unguarded route MUST pop on Back"
        );
    }

    let mut incoming_ids = Vec::new();
    if after_top != Some(expected_top_visit) {
        for &node_id in &before_covered {
            if mirror
                .nodes
                .get(&node_id)
                .is_some_and(|n| (n.flags & wire::COVERED) == 0)
            {
                incoming_ids.push(node_id);
            }
        }
    }
    incoming_ids.sort_unstable();
    if expect_guarded_refusal {
        assert!(incoming_ids.is_empty());
    }
    ParityCase {
        name: name.to_string(),
        deltas,
        expected_outgoing_visit: outgoing_row.visit,
        expected_outgoing_node_id: outgoing_row.node_id,
        expected_back_guarded: outgoing_row.back_guarded,
        expected_incoming_node_ids: incoming_ids,
    }
}

fn write_parity_fixture(path: &Path, cases: &[ParityCase]) {
    let mut out = Vec::new();
    out.extend_from_slice(&(cases.len() as u32).to_le_bytes());
    for c in cases {
        let nb = c.name.as_bytes();
        out.extend_from_slice(&(nb.len() as u32).to_le_bytes());
        out.extend_from_slice(nb);
        out.extend_from_slice(&(c.deltas.len() as u32).to_le_bytes());
        for d in &c.deltas {
            out.extend_from_slice(&(d.len() as u32).to_le_bytes());
            out.extend_from_slice(d);
        }
        out.extend_from_slice(&c.expected_outgoing_visit.to_le_bytes());
        out.extend_from_slice(&c.expected_outgoing_node_id.to_le_bytes());
        out.push(u8::from(c.expected_back_guarded));
        out.extend_from_slice(&(c.expected_incoming_node_ids.len() as u32).to_le_bytes());
        for &id in &c.expected_incoming_node_ids {
            out.extend_from_slice(&id.to_le_bytes());
        }
    }
    fs::write(path, out).expect("write parity fixture");
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
#[ignore = "compiles stub, dialog-only, routed-without-dialogs, and full Android hybrid Kotlin graphs against Android SDK and executes PredictiveBackTest with real-engine P11 wire parity on JVM"]
fn android_predictive_back_jvm_compile_and_regressions() {
    assert!(
        cfg!(exact_native),
        "run with RUSTFLAGS='--cfg exact_native --cfg exact_dialogs' so CoreEngine back-guard enforcement is compiled"
    );
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let stage = TempDir::new("exact-pb-jvm");

    // Generate real engine wire parity cases (P11/P12) comparing Kotlin's resolveStackTarget
    // against live exact-core-engine deltas and actual Event::Back outcomes.
    let p = (390.0, 844.0);
    let parity_cases = vec![
        capture_parity(
            "push-detail",
            PARITY_GUARDED_AND_MODAL_APP,
            p,
            &["open-detail"],
            false,
        ),
        capture_parity(
            "push-3-deep",
            GUARDED_LOWER_STACK_APP,
            p,
            &["open-detail", "open-extra"],
            false,
        ),
        capture_parity(
            "guarded-top",
            PARITY_GUARDED_AND_MODAL_APP,
            p,
            &["open-guarded"],
            true,
        ),
        capture_parity(
            "outlet-guarded-top",
            PARITY_GUARDED_AND_MODAL_APP,
            p,
            &["open-outlet-guarded"],
            true,
        ),
        capture_parity(
            "modal-over-home",
            PARITY_GUARDED_AND_MODAL_APP,
            p,
            &["open-modal"],
            false,
        ),
        capture_parity(
            "modal-over-detail",
            PARITY_GUARDED_AND_MODAL_APP,
            p,
            &["open-detail", "open-modal-from-detail"],
            false,
        ),
        capture_parity(
            "nested-modal",
            PARITY_GUARDED_AND_MODAL_APP,
            p,
            &["open-modal", "open-nested-modal"],
            false,
        ),
        capture_parity(
            "tabbed-push-with-inactive-tab",
            PARITY_TABBED_APP,
            p,
            &["open-item", "tab-settings", "open-sub", "tab-inbox"],
            false,
        ),
        capture_parity(
            "wide-split-col1-push",
            PARITY_WIDE_SPLIT_APP,
            (840.0, 600.0),
            &["open-first", "open-next-7"],
            false,
        ),
    ];
    let parity_file = stage.path().join("engine-parity.bin");
    write_parity_fixture(&parity_file, &parity_cases);

    let script = r#"
set -euo pipefail
hybrid_root="$1"
stage="$2"
parity_file="$3"

case "$(uname -s)" in
    Linux) default_sdk="$HOME/Android/Sdk" ;;
    Darwin) default_sdk="$HOME/Library/Android/sdk" ;;
    *) echo "unsupported OS" >&2; exit 77 ;;
esac
sdk="${ANDROID_HOME:-$default_sdk}"
platform=$(ls -d "$sdk"/platforms/android-3[4-9] "$sdk"/platforms/android-[4-9][0-9] 2>/dev/null | sort -V | tail -1 || true)
android_jar="${platform:+$platform/android.jar}"
if [ -z "$android_jar" ] || [ ! -f "$android_jar" ]; then
    echo "API 34+ android.jar not found under $sdk/platforms (exit 77)" >&2
    exit 77
fi
if ! command -v java >/dev/null 2>&1 || ! command -v javac >/dev/null 2>&1; then
    echo "java/javac unavailable (exit 77)" >&2
    exit 77
fi

kotlinc="${KOTLINC:-/Applications/Android Studio.app/Contents/plugins/Kotlin/kotlinc/bin/kotlinc}"
if [ ! -x "$kotlinc" ] && [ -x "$HOME/.local/kotlinc/bin/kotlinc" ]; then
    kotlinc="$HOME/.local/kotlinc/bin/kotlinc"
fi
if [ ! -x "$kotlinc" ] && command -v kotlinc >/dev/null 2>&1; then
    kotlinc=$(command -v kotlinc)
fi
kotlin_compiler_jar=""
if [ ! -x "$kotlinc" ] && [ -d "$HOME/.gradle/caches/modules-2/files-2.1/org.jetbrains.kotlin/kotlin-compiler-embeddable" ]; then
    kotlin_compiler_jar=$(ls -1 "$HOME"/.gradle/caches/modules-2/files-2.1/org.jetbrains.kotlin/kotlin-compiler-embeddable/*/*/kotlin-compiler-embeddable-*.jar 2>/dev/null | sort -V | tail -1 || true)
fi
kotlin_stdlib="${KOTLIN_STDLIB:-/Applications/Android Studio.app/Contents/plugins/Kotlin/kotlinc/lib/kotlin-stdlib.jar}"
if [ ! -f "$kotlin_stdlib" ] && [ -x "$kotlinc" ]; then
    kdir=$(CDPATH= cd -- "$(dirname -- "$kotlinc")/.." && pwd)
    [ -f "$kdir/lib/kotlin-stdlib.jar" ] && kotlin_stdlib="$kdir/lib/kotlin-stdlib.jar"
fi
if [ ! -f "$kotlin_stdlib" ] && [ -d "$HOME/.gradle/caches/modules-2/files-2.1/org.jetbrains.kotlin/kotlin-stdlib" ]; then
    kotlin_stdlib=$(ls -1 "$HOME"/.gradle/caches/modules-2/files-2.1/org.jetbrains.kotlin/kotlin-stdlib/*/*/kotlin-stdlib-*.jar 2>/dev/null | grep -v -- "-sources\|-javadoc" | sort -V | tail -1 || true)
fi
if [ ! -f "$kotlin_stdlib" ] || { [ ! -x "$kotlinc" ] && [ -z "$kotlin_compiler_jar" ]; }; then
    echo "Kotlin compiler/stdlib unavailable (exit 77)" >&2
    exit 77
fi

run_kotlinc() {
    local out_dir="$1"
    shift
    local cp="$android_jar:$kotlin_stdlib:$out_dir"
    if [ -n "$kotlin_compiler_jar" ]; then
        local gradle_cache="$HOME/.gradle/caches/modules-2/files-2.1"
        local compiler_cp="$kotlin_compiler_jar:$kotlin_stdlib"
        for extra in \
            "$gradle_cache"/org.jetbrains.kotlinx/kotlinx-coroutines-core-jvm/*/*/kotlinx-coroutines-core-jvm-*.jar \
            "$gradle_cache"/org.jetbrains.kotlin/kotlin-script-runtime/*/*/kotlin-script-runtime-*.jar \
            "$gradle_cache"/org.jetbrains.kotlin/kotlin-reflect/*/*/kotlin-reflect-*.jar \
            "$gradle_cache"/org.jetbrains/annotations/*/*/annotations-*.jar; do
            [ -f "$extra" ] || continue
            case "$extra" in *-sources.jar|*-javadoc.jar) continue ;; esac
            compiler_cp="$compiler_cp:$extra"
        done
        java -cp "$compiler_cp" org.jetbrains.kotlin.cli.jvm.K2JVMCompiler \
            -jvm-target 17 -no-stdlib -no-reflect -classpath "$cp" -d "$out_dir" "$@"
    else
        "$kotlinc" -jvm-target 17 -no-reflect -classpath "$cp" -d "$out_dir" "$@"
    fi
}

java_dir="$hybrid_root/app/src/main/java/exact/android"

# 1. Compile zero-cost stub Kotlin graph (matching apps/hello --core).
mkdir -p "$stage/stub-classes"
stub_sources=()
for f in "$java_dir"/*.kt; do
    base=$(basename "$f")
    [ "$base" = "Tier2Shaper.kt" ] && continue
    stub_sources+=("$f")
done
run_kotlinc "$stage/stub-classes" "${stub_sources[@]}"

# 2. Compile dialog-only Kotlin graph (matching apps/apple-alerts and defect_dropped_back_or_dismissal_focus):
#    real dialogs/ExactDialogHost.kt + ExactPredictiveBackStub.kt (zero route predictive-back code).
mkdir -p "$stage/dialog-only-classes"
dialog_only_sources=()
for f in "$java_dir"/*.kt; do
    base=$(basename "$f")
    case "$base" in
        Tier2Shaper.kt|ExactDialogHostStub.kt) continue ;;
    esac
    dialog_only_sources+=("$f")
done
dialog_only_sources+=("$java_dir/dialogs/ExactDialogHost.kt" "$java_dir/dialogs/SheetPredictiveBackState.kt")
run_kotlinc "$stage/dialog-only-classes" "${dialog_only_sources[@]}"

# 2b. Compile routed-without-dialogs Kotlin graph (matching apps/notes --core):
#     real predictiveback/*.kt + ExactDialogHostStub.kt (zero dialog host code).
mkdir -p "$stage/routed-only-classes"
routed_only_sources=()
for f in "$java_dir"/*.kt; do
    base=$(basename "$f")
    case "$base" in
        Tier2Shaper.kt|ExactPredictiveBackStub.kt) continue ;;
    esac
    routed_only_sources+=("$f")
done
for f in "$java_dir/predictiveback/"*.kt; do
    routed_only_sources+=("$f")
done
run_kotlinc "$stage/routed-only-classes" "${routed_only_sources[@]}"

# 3. Compile full Kotlin graph (all opt-in hosts except world) + PredictiveBackTest.kt.
mkdir -p "$stage/full-classes"
full_sources=()
for f in "$java_dir"/*.kt; do
    base=$(basename "$f")
    case "$base" in
        ExactSymbolStub.kt|ImageStoreStub.kt|Tier2HostStub.kt|DeadlineWakeStub.kt|ExactVideoHostStub.kt|ExactFontRegistryStub.kt|ExactDialogHostStub.kt|ExactPredictiveBackStub.kt)
            continue
            ;;
    esac
    full_sources+=("$f")
done
full_sources+=(
    "$java_dir/clock/DeadlineWake.kt"
    "$java_dir/video/ExactVideoHost.kt"
    "$java_dir/dialogs/ExactDialogHost.kt"
    "$java_dir/dialogs/SheetPredictiveBackState.kt"
    "$java_dir/fonts/ExactFontRegistry.kt"
    "$java_dir/symbols/ExactSymbolRenderer.kt"
)
for f in "$java_dir/predictiveback/"*.kt "$java_dir/images/"*.kt "$java_dir/tier2/"*.kt; do
    full_sources+=("$f")
done
full_sources+=("$hybrid_root/tests/jvm/PredictiveBackTest.kt")
run_kotlinc "$stage/full-classes" "${full_sources[@]}"

# 4. Compile JVM graphics stubs and execute PredictiveBackTest with real engine wire parity cases.
mkdir -p "$stage/jvm-stubs"
stub_java=()
while IFS= read -r jf; do
    stub_java+=("$jf")
done < <(find "$hybrid_root/tests/jvm/stubs" -name '*.java' | sort)
if [ "${#stub_java[@]}" -gt 0 ]; then
    javac -source 17 -target 17 -cp "$android_jar" -d "$stage/jvm-stubs" "${stub_java[@]}"
fi
java -cp "$stage/full-classes:$stage/jvm-stubs:$kotlin_stdlib:$android_jar" exact.android.PredictiveBackTest "$parity_file"
"#;

    let out = Command::new("bash")
        .args(["-c", script, "pb-jvm"])
        .arg(&root)
        .arg(stage.path())
        .arg(&parity_file)
        .output()
        .expect("invoke bash for PredictiveBackTest");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.status.code() == Some(77) {
        eprintln!("Android SDK / Kotlin compiler unavailable (exit 77):\n{stderr}");
        std::process::exit(77);
    }
    assert!(
        out.status.success(),
        "PredictiveBackTest compile/run failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("PredictiveBackTest: all 9 suites passed"),
        "missing pass banner in stdout:\n{stdout}"
    );
}
