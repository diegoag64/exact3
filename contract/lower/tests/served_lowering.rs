//! A collection served by a declared source: what lowers, what is refused, and what
//! does not move for a program that declares none.
use contract_lower::{lower_with_collection_port, LowerError, LoweredPlan};
use exact_plan::collection::{Admission, CollectionPlan, KEY_ASCENDING, SERVED};
use exact_plan::TypeKind;

/// The served twin of the origin Notes: a product list whose rows come from `products()`.
const PRODUCTS: &str = r#"shape Product
  id: number
  title: string
source products() as shape Product[]
  url "https://products.example/items"
collection items: Product key id from products()
  order (id)
component App
  view
    column
      if failed(items)
        text "Products are unavailable." role="status"
      if current(items)
        text "Ready" testId="ready"
      list virtualized=true height=384 estimated-item-height=48 testId="items"
        for item in items
          row height=48 testId=`row-${item.id}`
            text item.title
"#;

fn lower(source: &str) -> Result<LoweredPlan, Vec<LowerError>> {
    let file = contract_syntax::parse(source).unwrap();
    let checked = contract_types::check(&file, contract_lower::tags::style).unwrap();
    let analysis = contract_analyze::check(&checked).unwrap();
    lower_with_collection_port(&checked, &analysis, None)
}

fn selected(source: &str) -> (CollectionPlan, Vec<u8>) {
    let LoweredPlan::Collection(plan, bytes) = lower(source).unwrap() else {
        panic!("a collection declaration must select an envelope");
    };
    let opened = CollectionPlan::decode(&bytes, Admission::Open).unwrap();
    assert_eq!(opened, plan);
    (opened, bytes)
}

/// Each origin corpus envelope's length, frame digest and SHA-256 prefix, pinned before
/// a served collection was declarable: a program with no served collection keeps its
/// envelope's bytes and digest.
const ORIGIN_ENVELOPES: &str = "\
origin-collection 2574 0xa37941eec83b5cef 2f5df89363d15e0c
origin-collection-set 2574 0xa37941eec83b5cef 09fe4c1ff70b5d2c
";

fn origin_envelope_rows() -> String {
    use sha2::{Digest, Sha256};
    let mut rows = String::new();
    for name in ["origin-collection", "origin-collection-set"] {
        let path = format!("{}/../corpus/{name}.contract", env!("CARGO_MANIFEST_DIR"));
        let (_, bytes) = selected(&std::fs::read_to_string(path).unwrap());
        let frame = u64::from_le_bytes(bytes[4..12].try_into().unwrap());
        let hash = Sha256::digest(&bytes);
        let prefix: String = hash[..8].iter().map(|b| format!("{b:02x}")).collect();
        rows.push_str(&format!("{name} {} {frame:#018x} {prefix}\n", bytes.len()));
    }
    rows
}

#[test]
fn origin_envelopes_do_not_move_beside_a_served_authority() {
    let rows = origin_envelope_rows();
    print!("{rows}");
    assert_eq!(rows, ORIGIN_ENVELOPES);
}

#[test]
fn a_served_declaration_lowers_with_its_source() {
    let (opened, bytes) = selected(PRODUCTS);
    let (plan, decl) = (opened.plan(), opened.declaration());
    assert_eq!(decl.authority, SERVED);
    assert_eq!(decl.order, [KEY_ASCENDING]);
    assert!(decl.sites.is_empty());
    let source = decl
        .served
        .expect("a served declaration names its source")
        .source;
    let row = &plan.fetches[source.0 as usize];
    assert_eq!(
        plan.str(plan.sources[row.source.0 as usize].name),
        "products"
    );
    assert_eq!(plan.str(row.url), "https://products.example/items");
    assert_eq!(plan.type_(plan.field(decl.key).ty).kind, TypeKind::Number);
    let frame = u64::from_le_bytes(bytes[4..12].try_into().unwrap());
    assert_eq!(frame, exact_plan::collection::SERVED_DIGEST);
}

/// The first refusal any pass gives `source`, by id and line, or none.
fn refusal(source: &str) -> Option<(&'static str, u32, String)> {
    let at = |id, span: contract_syntax::Span, message: String| Some((id, span.line, message));
    let file = match contract_syntax::parse(source) {
        Ok(file) => file,
        Err(e) => return at(e.id, e.span, e.message),
    };
    let checked = match contract_types::check(&file, contract_lower::tags::style) {
        Ok(checked) => checked,
        Err(e) => return at(e.id, e.span, e.message),
    };
    let analysis = match contract_analyze::check(&checked) {
        Ok(analysis) => analysis,
        Err(e) => return at(e.id, e.span, e.message),
    };
    match lower_with_collection_port(&checked, &analysis, None) {
        Ok(_) => None,
        Err(errors) => {
            let e = &errors[0];
            at(e.id, e.span, e.message.clone())
        }
    }
}

/// `PRODUCTS` with each `(from, to)` replacing text that occurs exactly once.
fn edited(edits: &[(&str, &str)]) -> String {
    let mut source = PRODUCTS.to_owned();
    for (from, to) in edits {
        assert_eq!(source.matches(from).count(), 1, "{from:?} once");
        source = source.replacen(from, to, 1);
    }
    source
}

/// The check: `source` is refused with `id` at `line`.
fn refused_at(source: &str, id: &str, line: u32) -> Result<(), String> {
    match refusal(source) {
        Some((got, at, _)) if got == id && at == line => Ok(()),
        other => Err(format!("{other:?}, not {id} at line {line}")),
    }
}

const ORDER: &str = "  order (id)\n";
const VIEW: &str = "  view\n";

#[test]
fn the_declaration_is_admitted() {
    assert_eq!(refusal(PRODUCTS), None);
}

#[test]
fn a_fields_path_is_refused_at_its_line() {
    let source = edited(&[(ORDER, "  order (id)\n  title from \"/name/first\"\n")]);
    assert_eq!(
        refused_at(&source, "lower-collection-field-path", 8),
        Ok(())
    );
}

#[test]
fn a_next_page_is_refused_at_its_line() {
    let source = edited(&[(ORDER, "  next \"/next\"\n  order (id)\n")]);
    assert_eq!(refused_at(&source, "lower-collection-next", 7), Ok(()));
    let on_source = edited(&[(
        "  url \"https://products.example/items\"\n",
        "  url \"https://products.example/items\"\n  next \"/next\"\n",
    )]);
    assert_eq!(refused_at(&on_source, "lower-collection-next", 6), Ok(()));
}

#[test]
fn order_served_is_refused_at_the_order() {
    let source = edited(&[(ORDER, "  order served\n")]);
    assert_eq!(
        refused_at(&source, "syntax-collection-order-key", 7),
        Ok(())
    );
}

#[test]
fn refreshing_a_served_collection_is_refused_at_the_statement() {
    let source = edited(&[(VIEW, "  action again\n    refresh items\n  view\n")]);
    assert_eq!(refused_at(&source, "lower-collection-refresh", 10), Ok(()));
}

/// A mutation's `refreshes` naming the collection is refused at the name, as naming any
/// name that is not a resource is.
#[test]
fn a_mutation_refreshing_a_served_collection_is_refused_at_the_name() {
    let source = edited(&[(
        VIEW,
        "  mutation saved as shape Product refreshes items\n  view\n",
    )]);
    assert_eq!(
        refused_at(&source, "type-refreshes-not-resource", 9),
        Ok(())
    );
}

#[test]
fn a_key_that_is_optional_or_no_field_is_refused_at_the_key() {
    let optional = edited(&[("  id: number\n", "  id: option<number>\n")]);
    assert_eq!(refused_at(&optional, "lower-collection-key", 6), Ok(()));
    let absent = edited(&[("key id from", "key sku from"), (ORDER, "  order (sku)\n")]);
    assert_eq!(refused_at(&absent, "lower-collection-key", 6), Ok(()));
}

#[test]
fn a_write_to_a_served_collection_is_refused_at_the_write() {
    let source = edited(&[(
        VIEW,
        "  action add\n    write items.add(Product(title=\"x\"))\n  view\n",
    )]);
    assert_eq!(
        refused_at(&source, "lower-collection-served-write", 10),
        Ok(())
    );
}

#[test]
fn a_second_collection_or_an_origin_beside_it_is_refused_at_the_second() {
    let origin = edited(&[(
        ORDER,
        "  order (id)\nshape Note\n  id: string\ncollection notes: Note key id origin\n  order (id)\n",
    )]);
    assert_eq!(refused_at(&origin, "lower-collection-source", 10), Ok(()));
    let unknown = edited(&[("from products()", "from catalog()")]);
    assert_eq!(refused_at(&unknown, "lower-collection-source", 6), Ok(()));
}

#[test]
fn a_source_with_arguments_is_refused_at_the_call() {
    let source = edited(&[("from products()", "from products(1)")]);
    assert_eq!(refused_at(&source, "lower-collection-argument", 6), Ok(()));
}

#[test]
fn a_second_read_of_the_rows_is_refused_at_the_read() {
    let source = edited(&[(
        "      list virtualized=true",
        "      text `${items.length}`\n      list virtualized=true",
    )]);
    let refused = refusal(&source).expect("refused");
    assert_eq!(
        (refused.0, refused.1),
        ("type-collection-window", 15),
        "{refused:?}"
    );
}

#[test]
fn a_nested_record_or_list_field_is_refused_at_the_field() {
    let nested = edited(&[("  title: string\n", "  title: string\n  tags: string[]\n")]);
    assert_eq!(refused_at(&nested, "lower-collection-shape", 4), Ok(()));
    let record = edited(&[(
        "  title: string\n",
        "  title: string\n  price: Price\nshape Price\n  amount: number\n",
    )]);
    assert_eq!(refused_at(&record, "lower-collection-shape", 4), Ok(()));
}

/// The formatter keeps the declaration as written.
#[test]
fn the_formatter_keeps_a_served_declaration() {
    assert_eq!(contract_syntax::fmt::format(PRODUCTS).unwrap(), PRODUCTS);
}

/// A string enum and an id are outside this slice's served fields: each is refused at the
/// field.
#[test]
fn an_enum_or_id_field_is_refused_at_the_field() {
    let enumerated = edited(&[(
        "  title: string\n",
        "  title: string\n  mood: enum<\"calm\", \"loud\">\n",
    )]);
    assert_eq!(refused_at(&enumerated, "lower-collection-shape", 4), Ok(()));
    let id = edited(&[(
        "  title: string\n",
        "  title: string\n  owner: Id<Person>\nshape Person\n  id: string\n",
    )]);
    assert_eq!(refused_at(&id, "lower-collection-shape", 4), Ok(()));
}

/// Seed: a real write to the collection, which the check sees refused when the
/// collection is served, with the served authority taken away (its key a string, so the
/// origin admits it): the write is admitted and the check fails on it.
#[test]
fn seeded_admitted_form_fails_the_check() {
    let written = edited(&[
        ("  id: number\n", "  id: string\n"),
        (
            VIEW,
            "  action add\n    write items.add(Product(title=\"x\"))\n  view\n",
        ),
    ]);
    assert_eq!(
        refused_at(&written, "lower-collection-served-write", 10),
        Ok(())
    );
    let seeded = written.replace("key id from products()", "key id origin");
    assert_ne!(seeded, written, "the authority is replaced");
    let refused = refused_at(&seeded, "lower-collection-served-write", 10).unwrap_err();
    assert!(refused.starts_with("None,"), "admitted: {refused}");
}

/// A served source's pointer reads the rows through object members: one with a token that
/// could index an array is refused at the collection's source, by name, and one through
/// members lowers.
#[test]
fn a_pointer_through_an_array_is_refused_at_the_source() {
    let url = "  url \"https://products.example/items\"\n";
    let pointed = |pointer: &str| {
        let query = "  graphql \"query { items { id title } }\"\n";
        edited(&[(url, &format!("{url}{query}  pointer \"{pointer}\"\n"))])
    };
    for pointer in ["/0", "/data/0/items", "/12"] {
        let source = pointed(pointer);
        assert_eq!(
            refused_at(&source, "lower-collection-pointer", 8),
            Ok(()),
            "{pointer}"
        );
    }
    assert!(refusal(&pointed("/data/items")).is_none());
}
