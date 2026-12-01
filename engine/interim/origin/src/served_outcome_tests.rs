//! What a served reply's outcome leaves, beside the law in `served_tests`: a number key
//! the view cannot hold exactly is refused at convert and nothing is released; the
//! failure codes and reasons are the ordinary declared source's for the same reply; a
//! recorded delivery is admitted before it is saved and journaled under the source's
//! ticket; the running plan is the plan a recompile gives, so a bounded list beside the
//! collection opens and a style trace of a shown row succeeds.

use super::development_tests::{compiled_from, present};
use super::served::Seed;
use super::served_tests::PRODUCTS;
use super::*;

fn origin() -> Origin {
    Origin {
        app_id: "dev.exact.products".into(),
        epoch: 1,
        draws: Draws::Live(Box::new(|| [1; 16])),
    }
}

fn opened(source: &str) -> (tempfile::TempDir, Collecting) {
    let (dir, app) = compiled_from(source);
    let mut engine = Collecting::compiled(&app, 7, origin()).expect("the app opens");
    engine.served.as_mut().expect("served").seed = Seed::None;
    engine.open("/").expect("open");
    present(&mut engine);
    (dir, engine)
}

fn source_work(engine: &mut Collecting) -> Work<Capability> {
    let [work] = <[_; 1]>::try_from(engine.take_work()).expect("one request");
    work
}

fn ok(body: &[u8]) -> Reply {
    Reply::Response {
        status: 200,
        headers: vec![],
        body: body.to_vec(),
    }
}

/// The replaces `engine` releases, as their rows.
fn replaces(engine: &mut Collecting) -> Vec<Vec<Row>> {
    (engine.take_collection_work().into_iter())
        .filter_map(|work| match work.op {
            CollectionOp::Replace { rows } => Some(rows),
            _ => None,
        })
        .collect()
}

/// `failure(items)` as (code, message, reason), when set.
fn failure(engine: &Collecting) -> Option<(String, String, String)> {
    let runner = engine.runner().expect("open");
    match runner.slot("#collection:failure:items") {
        Some(Value::Option(Some(record))) => match &**record {
            Value::Record(fields) => {
                let text = |i: usize| fields[i].as_str().unwrap_or_default().to_owned();
                Some((text(0), text(1), text(2)))
            }
            other => panic!("a failure record: {other:?}"),
        },
        _ => None,
    }
}

/// A key of magnitude 2^53 or more is refused at convert: no replace is released and the
/// failure names the row and `InexactNumber`; one of magnitude 2^53 - 1 is served exactly.
#[test]
fn a_number_key_past_two_to_the_fifty_three_is_inexact() {
    for key in [
        "9007199254740992",
        "9007199254740993",
        "-9007199254740992",
        "-9007199254740993",
    ] {
        let (_dir, mut engine) = opened(PRODUCTS);
        let work = source_work(&mut engine);
        let body = format!(r#"[{{"id":{key},"title":"a","sale":false}}]"#);
        engine.deliver(&work.capability, ok(body.as_bytes()));
        assert!(replaces(&mut engine).is_empty(), "{key}: nothing released");
        let (code, message, reason) = failure(&engine).expect("refused");
        assert_eq!((code.as_str(), reason.as_str()), ("shape", "InexactNumber"));
        assert!(message.contains("row 1 field `id`"), "{message}");
    }
    for key in [9007199254740991i64, -9007199254740991] {
        let (_dir, mut engine) = opened(PRODUCTS);
        let work = source_work(&mut engine);
        let body = format!(r#"[{{"id":{key},"title":"a","sale":false}}]"#);
        engine.deliver(&work.capability, ok(body.as_bytes()));
        let [rows] = <[_; 1]>::try_from(replaces(&mut engine)).expect("one replace");
        assert_eq!(rows[0].fields[0], records::Value::Signed(key));
        assert_eq!(failure(&engine), None);
    }
}

/// The same replies down the served road and the ordinary declared source's road give the
/// same code and reason. The served road may add the row and field to the message.
#[test]
fn failure_codes_and_reasons_equal_the_ordinary_roads() {
    let response = |status: u16, body: &str| Reply::Response {
        status,
        headers: vec![],
        body: body.as_bytes().to_vec(),
    };
    let graphql = PRODUCTS.replace(
        "  url \"https://products.example/items\"\n",
        "  url \"https://products.example/items\"\n  graphql \"query { items { id title sale stock } }\"\n  pointer \"/data/items\"\n",
    );
    assert_ne!(graphql, PRODUCTS, "the query is added");
    let cases = [
        ("non-2xx", response(503, "busy")),
        (
            "network",
            Reply::Failed {
                kind: exact_engine_api::FailureKind::Network,
                message: "no route".into(),
            },
        ),
        ("malformed", response(200, "[{")),
        (
            "graphql errors",
            response(
                200,
                r#"{"errors":[{"message":"denied","extensions":{"code":"FORBIDDEN"}}]}"#,
            ),
        ),
        ("missing field", response(200, r#"[{"id":1,"sale":false}]"#)),
        (
            "wrong type",
            response(200, r#"[{"id":1,"title":5,"sale":false}]"#),
        ),
        (
            "over the maximum",
            response(
                200,
                r#"[{"id":1,"title":"a","sale":false},{"id":2,"title":"b","sale":false}]"#,
            ),
        ),
    ];
    let mut differ = Vec::new();
    for (name, reply) in cases {
        let source = match name {
            "graphql errors" => graphql.as_str(),
            _ => PRODUCTS,
        };
        let (_dir, mut engine) = match name {
            "over the maximum" => bounded(1),
            _ => opened(source),
        };
        let work = source_work(&mut engine);
        let ordinary = {
            let plan = engine.runner().unwrap().plan();
            let row = plan.fetch_named("products").unwrap();
            let ty = plan.sources[row.source.0 as usize].ty;
            let outcome = match http(reply.clone()) {
                Ok(outcome) => outcome,
                Err(why) => panic!("{name}: {why}"),
            };
            match exact_runner::runner::decode_source_reply(plan, ty, "products", outcome) {
                Err(DataError::Failed(code, _, reason)) => (code.name().to_owned(), reason),
                other => panic!("{name}: the ordinary road refuses it: {other:?}"),
            }
        };
        let body = match &reply {
            Reply::Response { body, .. } => body.len() as u64,
            _ => 0,
        };
        engine.deliver(&work.capability, reply);
        // The second reading, only of a refused reply the bound decoder did not take, is at
        // most the body, once.
        let counts = engine.served_counts().unwrap();
        assert!(
            counts.reread <= body && counts.bytes <= body,
            "{name}: {counts:?}"
        );
        println!("{name}: {body} body bytes, {counts:?}");
        let (code, _, reason) = failure(&engine).expect("refused");
        if (code.clone(), reason.clone()) != ordinary {
            differ.push(format!(
                "{name}: served {code}/{reason:?}, ordinary {ordinary:?}"
            ));
        }
    }
    assert!(differ.is_empty(), "{differ:#?}");
}

/// The fixture with its source's list declared at most `maximum` rows: a plan the compiler
/// does not emit for a served source, made by hand.
fn bounded(maximum: u32) -> (tempfile::TempDir, Collecting) {
    struct Fixed;
    impl exact_engine_api::Platform for Fixed {
        fn measure(&self, _: &str, size: f32, _: f32) -> exact_engine_api::Metrics {
            exact_engine_api::Metrics {
                width: 40.,
                height: size,
                baseline: size,
            }
        }
    }
    let (dir, app) = compiled_from(PRODUCTS);
    let (mut plan, decl) = (app.plan.plan().clone(), app.plan.declaration().clone());
    let source = plan.fetches[0].source.0 as usize;
    let list = plan.type_(plan.sources[source].ty).clone();
    plan.types.push(list);
    let none = exact_plan::ListMaximaRow { maximum: 0 };
    plan.list_maxima.resize(plan.types.len(), none);
    plan.list_maxima.last_mut().unwrap().maximum = maximum;
    plan.sources[source].ty = TypesId(plan.types.len() as u32 - 1);
    let bytes = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
    let viewport = exact_engine_api::Viewport {
        width: 390.,
        height: 384.,
        font: 16.,
    };
    let links = exact_engine_interim::Links::ALL;
    let engine = Collecting::new(&bytes, 7, Box::new(Fixed), viewport, links, origin());
    let mut engine = engine.unwrap();
    engine.open("/").expect("open");
    present(&mut engine);
    (dir, engine)
}

/// A recorded delivery is admitted before the session saves its reply: a second delivery of
/// the source's reply is refused before `admitted` runs, as the ordinary engine refuses
/// one. A call's answer to the source's HTTP request is `ReplyRefused`.
#[test]
fn a_recorded_delivery_is_admitted_before_it_is_saved() {
    let (_dir, mut engine) = opened(PRODUCTS);
    let work = source_work(&mut engine);
    let body = br#"[{"id":1,"title":"a","sale":false}]"#;
    let mut saved = 0;
    let first = engine.deliver_recorded(&work.capability, ok(body), |_| saved += 1);
    assert_eq!((first, saved), (Ok(Verdict::Accepted), 1));
    let second = engine.deliver_recorded(&work.capability, ok(body), |_| saved += 1);
    assert_eq!((second, saved), (Err(Verdict::Consumed), 1));

    let (_dir, mut engine) = opened(PRODUCTS);
    let work = source_work(&mut engine);
    let called = Reply::Called(Ok(vec![]));
    assert_eq!(
        engine.deliver(&work.capability, called),
        Verdict::ReplyRefused
    );
}

/// The source's successful reply is a turn of its own ticket, so a session journals the
/// reply with it even when nothing else moves.
#[test]
fn a_successful_reply_is_a_turn_of_the_sources_ticket() {
    let (_dir, mut engine) = opened(PRODUCTS);
    let work = source_work(&mut engine);
    let ticket = <Collecting as Engine>::info(&work.capability).ticket;
    let from = engine.turns(0).len() as u64;
    let body = br#"[{"id":1,"title":"a","sale":false}]"#;
    assert_eq!(
        engine.deliver(&work.capability, ok(body)),
        Verdict::Accepted
    );
    let turns = engine.turns(from);
    assert!(
        (turns.iter()).any(|turn| turn.cause == Cause::Deliver(ticket)),
        "{turns:?}"
    );
}

/// A bounded list beside the served collection: the app opens, and its rows show.
#[test]
fn a_bounded_list_beside_a_served_collection_opens() {
    let source = PRODUCTS.replace(
        "component Products\n",
        "component Products\n  state samples: number[4] = [1, 2]\n",
    );
    let source = source.replace(
        "    column\n",
        "    column\n      for s, i in samples key=i\n        text `${s}`\n",
    );
    assert_eq!(source.matches("samples").count(), 2, "both anchors matched");
    let (_dir, app) = compiled_from(&source);
    let engine = Collecting::compiled(&app, 7, origin());
    assert!(engine.is_ok(), "{:?}", engine.err());
}

/// A style trace of a shown row of an unchanged app succeeds: the running plan's bytes
/// are what a recompile gives.
#[test]
fn a_style_trace_of_a_shown_row_succeeds() {
    let (_dir, mut engine) = opened(PRODUCTS);
    let node = match engine.sync(Question::Find {
        test_id: "items".into(),
    }) {
        Ok(Answered::Node(Some(node))) => node,
        other => panic!("the list: {other:?}"),
    };
    let trace = engine.style_trace(node, "height");
    assert!(trace.is_ok(), "{:?}", trace.err());
}

/// A row of many declared fields (W10, a limit outside this change): the shared JSON
/// decoder finds each member's place by comparing its name with the declared names in
/// order, so a row of w fields in declared order takes w(w + 1)/2 name comparisons,
/// 20,100 at 200. The decode time per row is recorded at w = 25, 50, 100 and 200; the
/// growth is the decoder's, which this change calls and does not change.
#[test]
fn a_wide_row_is_decoded_and_its_name_comparisons_are_stated() {
    let rows = 64;
    let mut readings = Vec::new();
    for width in [25usize, 50, 100, 200] {
        let fields: String = (1..width).map(|i| format!("  f{i}: number\n")).collect();
        let source = PRODUCTS.replace(
            "  id: number\n  title: string\n  sale: bool\n  stock: option<number>\n  rating: option<number>\n",
            &format!("  id: number\n{fields}"),
        );
        assert_ne!(source, PRODUCTS, "the shape is replaced");
        let source = source.replace("text item.title", "text `${item.id}`");
        let (_dir, mut engine) = opened(&source);
        let work = source_work(&mut engine);
        let body: Vec<String> = (0..rows)
            .map(|r| {
                let members: String = (1..width).map(|i| format!(",\"f{i}\":{i}")).collect();
                format!("{{\"id\":{r}{members}}}")
            })
            .collect();
        let body = format!("[{}]", body.join(","));
        let started = std::time::Instant::now();
        assert_eq!(
            engine.deliver(&work.capability, ok(body.as_bytes())),
            Verdict::Accepted
        );
        let elapsed = started.elapsed() / rows as u32;
        let [replaced] = <[_; 1]>::try_from(replaces(&mut engine)).expect("one replace");
        assert_eq!(replaced.len(), rows);
        let comparisons = width * (width + 1) / 2;
        readings.push(format!(
            "w={width}: {comparisons} name comparisons a row, {elapsed:?} a row"
        ));
    }
    println!("{readings:#?}");
}
