//! The served engine's check (W1, W10), with the real `decode_bound` and the store's source
//! plan: a reply of n rows becomes one replace of n rows, each row's fields in the shape's
//! declared order whatever order the reply's members are in, a number key exact and an
//! absent option null; the body is read once, its numbers scanned once and its rows
//! converted once, at 32, 256 and 2,048 rows. A refused reply releases nothing. Seeds: the
//! converter run twice, a record's fields yielded in another order, a replace per row.
//! Beside it: a source with a kept secret is refused at admission by name, the request is
//! journaled as the runner journals one, and it is cancelled at close.

use super::development_tests::{compiled_from, present};
use super::served::Seed;
use super::*;
use std::time::Instant;

pub(super) const PRODUCTS: &str = r#"shape Product
  id: number
  title: string
  sale: bool
  stock: option<number>
  rating: option<number>
source products() as shape Product[]
  url "https://products.example/items"
collection items: Product key id from products()
  order (id)
component Products
  view
    column
      list virtualized=true height=384 estimated-item-height=48 testId="items"
        for item in items
          row height=48 testId=`row-${item.id}`
            text item.title
"#;

fn origin() -> Origin {
    Origin {
        app_id: "dev.exact.products".into(),
        epoch: 1,
        draws: Draws::Live(Box::new(|| [1; 16])),
    }
}

/// An opened engine over `source`, its served piece seeded with `seed`.
fn opened(source: &str, seed: Seed) -> Result<(tempfile::TempDir, Collecting), String> {
    let (dir, app) = compiled_from(source);
    let mut engine = Collecting::compiled(&app, 7, origin())?;
    engine.served.as_mut().expect("served").seed = seed;
    engine.open("/").map_err(|e| format!("{e:?}"))?;
    present(&mut engine);
    Ok((dir, engine))
}

/// The one request the engine releases: the source's.
fn request(engine: &mut Collecting) -> Work<Capability> {
    let [work] = <[_; 1]>::try_from(engine.take_work()).expect("one request");
    assert!(matches!(work.capability, Capability::Source(_)));
    assert_eq!(
        (work.method.as_str(), work.url.as_str()),
        ("GET", "https://products.example/items")
    );
    work
}

fn ok(body: &[u8]) -> Reply {
    Reply::Response {
        status: 200,
        headers: vec![],
        body: body.to_vec(),
    }
}

/// `n` rows in descending key order, each with its members in another order than the
/// shape declares; every odd row has a stock, and every row a rating unlike its stock.
/// The number lexemes it holds.
fn reply(n: usize) -> (Vec<u8>, u64) {
    let rows: Vec<String> = (1..=n)
        .rev()
        .map(|i| {
            let stock = match i % 2 {
                1 => format!("{}", i * 10),
                _ => "null".into(),
            };
            format!(
                r#"{{"stock":{stock},"rating":{},"title":"Product {i}","sale":{},"id":{i}}}"#,
                i % 7 + 1,
                i % 3 == 0
            )
        })
        .collect();
    let numbers = (2 * n + n.div_ceil(2)) as u64;
    (format!("[{}]", rows.join(",")).into_bytes(), numbers)
}

/// The row the reply's `i`th product must become.
fn row(i: usize) -> Vec<records::Value> {
    use records::Value::*;
    vec![
        Signed(i as i64),
        Text(format!("Product {i}")),
        Boolean(i % 3 == 0),
        match i % 2 {
            1 => Number((i * 10) as f64),
            _ => Null,
        },
        Number((i % 7 + 1) as f64),
    ]
}

/// The check: one reply of `n` rows read, scanned and converted once, released as one
/// replace of its rows in reply order with their fields in declared order. Its counts.
fn law(seed: Seed, n: usize) -> Result<ServedCounts, String> {
    let (_dir, mut engine) = opened(PRODUCTS, seed)?;
    let work = request(&mut engine);
    let (body, numbers) = reply(n);
    let started = Instant::now();
    let verdict = engine.deliver(&work.capability, ok(&body));
    let replaces: Vec<_> = (engine.take_collection_work().into_iter())
        .filter_map(|work| match work.op {
            CollectionOp::Replace { rows } => Some(rows),
            _ => None,
        })
        .collect();
    let elapsed = started.elapsed();
    let counts = engine.served_counts().expect("served");
    println!("n={n} bytes={} {counts:?} {elapsed:?}", body.len());
    let expected = ServedCounts {
        requests: 1,
        bytes: body.len() as u64,
        numbers,
        reread: 0,
        converted: n,
        replaces: 1,
        replaced_rows: n,
    };
    if verdict != Verdict::Accepted || counts != expected {
        return Err(format!("{verdict:?}: {counts:?}, not {expected:?}"));
    }
    let [rows] = <[_; 1]>::try_from(replaces).map_err(|r| format!("{} replaces", r.len()))?;
    let fields: Vec<_> = rows.into_iter().map(|row| row.fields).collect();
    let wanted: Vec<_> = (1..=n).rev().map(row).collect();
    (fields == wanted)
        .then_some(counts)
        .ok_or_else(|| "the rows are not the reply's in declared field order".into())
}

#[test]
fn a_served_reply_is_read_once_and_released_as_one_replace() {
    for n in [32, 256, 2048] {
        assert_eq!(law(Seed::None, n).map(|c| c.converted), Ok(n));
    }
}

#[test]
fn seeded_conversion_twice_fails_the_law() {
    for n in [32, 256, 2048] {
        assert!(law(Seed::ConvertTwice, n).is_err_and(|e| e.contains("converted")));
    }
}

#[test]
fn seeded_fields_in_another_order_fail_the_law() {
    // The stock and the rating, both `option<number>`, change places: every row converts,
    // and the law fails at the order of its fields.
    let refused = law(Seed::FieldsReordered, 32).unwrap_err();
    assert!(refused.contains("declared field order"), "{refused}");
}

#[test]
fn seeded_replace_per_row_fails_the_law() {
    assert!(law(Seed::ReplacePerRow, 32).is_err_and(|e| e.contains("replaces")));
}

/// The refusal check: a reply whose second row lacks its title releases no replace and
/// converts nothing, and the runner's origin state takes the refusal as its own turn.
fn refused_releases_nothing(seed: Seed) -> Result<(), String> {
    let (_dir, mut engine) = opened(PRODUCTS, seed)?;
    let work = request(&mut engine);
    let body = br#"[{"id":1,"title":"Product 1","sale":false},{"id":2,"sale":true}]"#;
    let verdict = engine.deliver(&work.capability, ok(body));
    let released = engine.take_collection_work();
    let replaces = (released.iter())
        .filter(|work| matches!(work.op, CollectionOp::Replace { .. }))
        .count();
    let counts = engine.served_counts().unwrap();
    let journal: Vec<_> = engine.runner().unwrap().journal().collect();
    let told = (journal.iter()).any(|line| line.contains("collection source refused"));
    match (verdict, replaces, counts.converted, told) {
        (Verdict::Accepted, 0, 0, true) => Ok(()),
        other => Err(format!("{other:?}")),
    }
}

#[test]
fn a_refused_reply_releases_nothing() {
    assert_eq!(refused_releases_nothing(Seed::None), Ok(()));
}

#[test]
fn seeded_page_staged_before_conversion_fails_the_check() {
    let refused = refused_releases_nothing(Seed::StagedBeforeConvert).unwrap_err();
    assert!(refused.contains("Accepted, 1, 0"), "{refused}");
}

/// The request is journaled as the runner journals a request it enqueues, and a reply to
/// it is taken once.
#[test]
fn the_request_is_journaled_and_its_reply_taken_once() {
    let (_dir, mut engine) = opened(PRODUCTS, Seed::None).unwrap();
    let work = request(&mut engine);
    let ticket = <Collecting as Engine>::info(&work.capability).ticket;
    let line = format!("request {ticket} (items): GET https://products.example/items");
    let journal: Vec<_> = engine.runner().unwrap().journal().collect();
    assert!(journal.iter().any(|l| l.ends_with(&line)), "{journal:?}");
    let (body, _) = reply(2);
    assert_eq!(
        engine.deliver(&work.capability, ok(&body)),
        Verdict::Accepted
    );
    assert_eq!(
        engine.deliver(&work.capability, ok(&body)),
        Verdict::Consumed
    );
    assert!(engine.take_work().is_empty(), "asked once");
}

/// At close the request is cancelled: its ticket is given to the carrier to stop, and a
/// reply after close is answered cancelled and changes nothing.
#[test]
fn the_request_is_cancelled_at_close() {
    let (_dir, mut engine) = opened(PRODUCTS, Seed::None).unwrap();
    let work = request(&mut engine);
    let ticket = <Collecting as Engine>::info(&work.capability).ticket;
    engine.close_served();
    assert_eq!(engine.take_cancelled(), [ticket]);
    let (body, _) = reply(2);
    assert_eq!(
        engine.deliver(&work.capability, ok(&body)),
        Verdict::Cancelled
    );
    assert_eq!(engine.served_counts().unwrap().converted, 0);
    assert!(engine
        .take_collection_work()
        .iter()
        .all(|w| w.op.kind() != CollectionKind::Replace));
}

/// A source that names a kept secret is refused when the engine is built, by the
/// collection's and the source's names.
#[test]
fn a_source_with_a_kept_secret_is_refused_at_admission() {
    let source = PRODUCTS.replace(
        "  url \"https://products.example/items\"\n",
        "  url \"https://products.example/items\"\n  header \"Authorization\" \"Bearer {secret:shop.token}\"\n",
    );
    assert_ne!(source, PRODUCTS, "the header is added");
    let (_dir, app) = compiled_from(&source);
    let refused = Collecting::compiled(&app, 7, origin())
        .err()
        .expect("refused");
    assert!(
        refused.contains("\"items\"") && refused.contains("`products`"),
        "{refused}"
    );
    assert!(refused.contains("secret"), "{refused}");
}
