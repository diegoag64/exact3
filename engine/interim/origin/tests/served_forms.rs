//! Each served form opens through the constructors a product calls, with the links its build
//! emits (`exact_core_link::emit_collection`): `Collecting::new_selected`, and the styled
//! `Collecting::from_styled_selected` the Apple origin host calls. Each takes the source's
//! reply, has its one replace acknowledged, reads the stored rows back and presents them in
//! the collection's order. `Collecting::new`, which opens with the flat links, refuses each by
//! name, as the styled constructor does given the flat links.
#![allow(dead_code)]
include!("fixtures/served_host.rs");

use exact_engine_api::{Measurement, StyledPlatform};
use exact_engine_interim::{Links, ReplyEntry, SelectedLinks};
use exact_engine_origin::{CollectionLinks, OriginSource};

/// The links a test opens with, beside the expression that names them.
macro_rules! emitted {
    ($links:expr) => {
        (stringify!($links), $links)
    };
}

struct Styled;
impl StyledPlatform for Styled {
    fn measure(&self, request: &Measurement<'_>) -> Metrics {
        let size = request.runs.first().map_or(17., |run| run.style.font_size);
        Metrics {
            width: 40.,
            height: size,
            baseline: size,
        }
    }
}

fn registry() -> SelectedLinks<OriginSource> {
    SelectedLinks::from_registry(
        Links::ALL.into(),
        Some(ReplyEntry::LINKED),
        Some(SelectedLinks::SEEK),
        Some(SelectedLinks::LIST_FEEDBACK),
    )
}

const VIEW: &str = r#"component Products
  view
    column
      list virtualized=true height=384 estimated-item-height=48 testId="items"
        for item in items
          row height=48 testId=`row-${item.id}`
            text item.title
"#;

const PRODUCTS: &str = r#"shape Product
  id: number
  title: string
source products() as shape Product[]
  url "https://products.example/items"
collection items: Product key id from products()
"#;

#[test]
fn each_served_form_opens_and_presents_its_rows_through_the_product_constructors() {
    let mapped = format!("{PRODUCTS}  order (id)\n  title from \"/name\"\n{VIEW}");
    let served = format!("{PRODUCTS}  order served\n{VIEW}");
    let composite = r#"shape Item
  org: string
  id: number
  title: string
source items() as shape Item[]
  url "https://items.example/feed"
collection items: Item key (org, id) from items()
  order (org, id)
component Items
  view
    column
      list virtualized=true height=384 estimated-item-height=48 testId="items"
        for item in items
          row height=48 testId=`row-${item.org}-${item.id}`
            text item.title
"#;
    let by_org = br#"[{"org":"b","id":1,"title":"b1"},{"org":"a","id":2,"title":"a2"},{"org":"a","id":1,"title":"a1"}]"#;
    let cases = [
        (
            mapped,
            emitted!(exact_engine_origin::CollectionLinks::FLAT.with_mapped_fields()),
            BODY,
            1,
            vec![("row-1", "one"), ("row-2", "two")],
        ),
        (
            composite.to_owned(),
            emitted!(exact_engine_origin::CollectionLinks::FLAT.with_composite_window()),
            by_org.as_slice(),
            2,
            vec![("row-a-1", "a1"), ("row-a-2", "a2"), ("row-b-1", "b1")],
        ),
        (
            served,
            emitted!(exact_engine_origin::CollectionLinks::FLAT.with_served_order()),
            BODY,
            1,
            vec![("row-2", "second"), ("row-1", "first")],
        ),
    ];
    for (source, (expression, collection), body, title, shown) in cases {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.contract");
        std::fs::write(&path, &source).unwrap();
        let compiled = contract::compile_path_collection_mapped(&path).unwrap();
        let generated = exact_core_link::emit_collection(&compiled.plan);
        let spaced = |text: &str| text.split_whitespace().collect::<String>();
        assert_eq!(spaced(&generated), spaced(expression), "{source}");
        let envelope = &compiled.envelope;
        let read = CollectionPlan::decode_extended;
        let plain = Collecting::new_selected(
            envelope,
            7,
            Box::new(Fixed),
            DEFAULT_VIEWPORT,
            links().into(),
            collection,
            origin(),
        );
        run(plain, envelope, read, body, title, &shown);
        let styled = |collection| {
            Collecting::from_styled_selected::<true>(
                envelope,
                7,
                Box::new(Styled),
                DEFAULT_VIEWPORT,
                registry(),
                collection,
                origin(),
            )
        };
        run(styled(collection), envelope, read, body, title, &shown);
        let named = "regenerate its product links from the admitted plan";
        let flat = Collecting::new(
            envelope,
            7,
            Box::new(Fixed),
            DEFAULT_VIEWPORT,
            links(),
            origin(),
        );
        assert!(
            flat.as_ref().is_err_and(|why| why.contains(named)),
            "{:?}",
            flat.as_ref().err()
        );
        let flat = styled(CollectionLinks::FLAT);
        assert!(
            flat.as_ref().is_err_and(|why| why.contains(named)),
            "{:?}",
            flat.as_ref().err()
        );
    }
}
