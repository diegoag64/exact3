use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use syn::{Item, TraitItem, Visibility};

type Methods = BTreeMap<String, Vec<String>>;

fn declarations(items: &[Item], methods: &mut Methods) {
    for item in items {
        match item {
            Item::Trait(item) if matches!(item.vis, Visibility::Public(_)) => {
                // The engine calls Platform to measure. The carrier does not drive it.
                if item.ident == "Platform" {
                    continue;
                }
                let names = item.items.iter().filter_map(|member| {
                    if let TraitItem::Fn(method) = member {
                        Some(method.sig.ident.to_string())
                    } else {
                        None
                    }
                });
                assert!(
                    methods
                        .insert(item.ident.to_string(), names.collect())
                        .is_none(),
                    "duplicate trait name {}",
                    item.ident
                );
            }
            Item::Mod(item) => {
                if let Some((_, items)) = &item.content {
                    declarations(items, methods);
                }
            }
            _ => {}
        }
    }
}

fn sources(dir: &Path, methods: &mut Methods, added_method: bool) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, methods, added_method);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let source = fs::read_to_string(&path).unwrap();
            let mut file = syn::parse_file(&source).unwrap_or_else(|error| {
                panic!("parse {}: {error}", path.display());
            });
            if added_method && path.file_name().unwrap() == "lib.rs" {
                let mut engines: Vec<_> = file
                    .items
                    .iter_mut()
                    .filter_map(|item| match item {
                        Item::Trait(item) if item.ident == "Engine" => Some(item),
                        _ => None,
                    })
                    .collect();
                let [engine] = engines.as_mut_slice() else {
                    panic!("one Engine declaration");
                };
                engine.items.push(syn::parse_quote!(
                    fn unmapped_for_census(&mut self);
                ));
            }
            declarations(&file.items, methods);
        }
    }
}

fn inventory(added_method: bool) -> Methods {
    let mut methods = BTreeMap::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine/api/src"),
        &mut methods,
        added_method,
    );
    methods
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum StepKind {
    OpenFixture,
    PressAdmission,
    ShownAdmission,
    CaptureShown,
    RunInput,
    AgentBarrier,
    DeliverReply,
    TakeCalls,
    TakeHttp,
    TakeCancelled,
    InspectCapability,
    TakeRevision,
    AcknowledgeRevision,
    ReadTurns,
    InstallLiveClock,
    ReadDeadline,
    CaptureArm,
    PostWake,
    Resize,
}

enum Coverage {
    Step(StepKind),
    Awaited(&'static str),
}

use Coverage::{Awaited, Step};
use StepKind::*;

// Steps include the carrier operations performed around a model command.
const MAPPING: &[(&str, Coverage)] = &[
    ("Engine::info", Step(InspectCapability)),
    ("Engine::post", Step(PressAdmission)),
    (
        "Engine::post_worker",
        Awaited("the worker tests exercise the timed and untimed mailbox"),
    ),
    ("Engine::run", Step(RunInput)),
    ("Engine::sync", Step(AgentBarrier)),
    ("Engine::deliver", Step(DeliverReply)),
    (
        "Engine::replay_delivery",
        Awaited("session journal replay tests drive this entry"),
    ),
    ("Engine::take_work", Step(TakeHttp)),
    ("Engine::take_cancelled", Step(TakeCancelled)),
    ("Engine::resize", Step(Resize)),
    (
        "Engine::resize_recorded",
        Awaited("session journal replay tests drive this entry"),
    ),
    ("Engine::acknowledge", Step(AcknowledgeRevision)),
    (
        "Engine::refuse",
        Awaited("the explorer does not reject a publication in flight"),
    ),
    ("Engine::take_revision", Step(TakeRevision)),
    ("Engine::open", Step(OpenFixture)),
    (
        "Engine::url",
        Awaited("fixtures open one route and do not query its canonical URL"),
    ),
    ("Engine::turns", Step(ReadTurns)),
    ("ShownInputs::shown_identity", Step(CaptureShown)),
    ("ShownInputs::post_shown", Step(ShownAdmission)),
    ("Deadlines::live_clock", Step(InstallLiveClock)),
    ("Deadlines::deadline", Step(ReadDeadline)),
    ("Deadlines::armed_deadline", Step(CaptureArm)),
    ("Deadlines::post_deadline", Step(PostWake)),
    ("Calls::take_calls", Step(TakeCalls)),
    (
        "DialogCommands::acknowledge_dialogs",
        Awaited("the explorer applies no dialog commands"),
    ),
    (
        "DialogCommands::set_presented_dialogs",
        Awaited("the explorer presents no dialogs"),
    ),
    (
        "InsetViewport::resize_with_insets",
        Awaited("no fixture reports safe area insets"),
    ),
    ("Draws::take_draws", Awaited("no drawing request carrier")),
    (
        "Draws::take_draw_retirements",
        Awaited("no retained draw requests to retire"),
    ),
    (
        "Draws::draw_failure",
        Awaited("no fixture submits a failed drawing"),
    ),
    (
        "Draws::take_canvas_revision",
        Awaited("no Canvas publication carrier"),
    ),
    (
        "Draws::acknowledge_canvas",
        Awaited("no applied Canvas publication to acknowledge"),
    ),
    (
        "Draws::refuse_canvas",
        Awaited("no Canvas publication in flight to refuse"),
    ),
    (
        "ImageObservations::image_sizes",
        Awaited("no image-size observation carrier"),
    ),
];

fn compare(methods: &Methods, mapping: &[(&str, Coverage)]) -> Vec<String> {
    let mut remaining = BTreeMap::new();
    for (trait_name, names) in methods {
        for method in names {
            remaining.insert(format!("{trait_name}::{method}"), ());
        }
    }
    let mut errors = Vec::new();
    let mut steps = BTreeSet::new();
    for (method, coverage) in mapping {
        if remaining.remove(*method).is_none() {
            errors.push(format!("{method}: duplicate mapping or undeclared method"));
        }
        match coverage {
            Step(step) if !steps.insert(*step) => {
                errors.push(format!("{method}: step {step:?} already mapped"));
            }
            Awaited(reason) if reason.trim().is_empty() => {
                errors.push(format!("{method}: explain why the step is awaited"));
            }
            Step(_) | Awaited(_) => {}
        }
    }
    errors.extend(
        remaining
            .keys()
            .map(|method| format!("{method}: missing step mapping or named exception")),
    );
    errors
}

#[test]
fn host_methods_have_exact_step_coverage() {
    let methods = inventory(false);
    for (name, items) in &methods {
        println!("{name}: {}", items.len());
    }
    for (name, coverage) in MAPPING {
        match coverage {
            Step(step) => println!("{name} = {step:?}"),
            Awaited(reason) => println!("not yet a step: {name}: {reason}"),
        }
    }
    println!(
        "{} methods, {} mapped steps",
        methods.values().map(Vec::len).sum::<usize>(),
        MAPPING
            .iter()
            .filter(|(_, coverage)| matches!(coverage, Step(_)))
            .count()
    );
    let errors = compare(&methods, MAPPING);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn census_refuses_an_added_method_and_a_removed_mapping() {
    let added = compare(&inventory(true), MAPPING);
    assert_eq!(
        added,
        ["Engine::unmapped_for_census: missing step mapping or named exception"]
    );
    println!("added method refused: {}", added[0]);

    let missing = compare(&inventory(false), &MAPPING[1..]);
    assert_eq!(
        missing,
        [format!(
            "{}: missing step mapping or named exception",
            MAPPING[0].0
        )]
    );
    println!("removed mapping refused: {}", missing[0]);
}
