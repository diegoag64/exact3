use super::*;

// Each row's example parses to that form alone, with its word written where the parser reads it.
fn census(rows: &[(ServedForm, &str)]) -> Vec<String> {
    let mut failures = Vec::new();
    for &(form, example) in rows {
        match crate::parse(example) {
            Err(error) => failures.push(format!("{form:?}: {}", error.message)),
            Ok(file) => {
                let forms = file.collections()[0].forms();
                if forms != [form] || !example.contains(form.word()) {
                    failures.push(format!("{form:?}: its example uses {forms:?}"));
                }
            }
        }
    }
    failures
}

#[test]
fn served_form_census() {
    let rows: Vec<_> = (ServedForm::ALL.iter())
        .map(|&form| (form, form.example()))
        .collect();
    assert_eq!(census(&rows), Vec::<String>::new());
    // A new form is a new row: the count moves with its example.
    assert_eq!(rows.len(), 3);
    let flat = "collection items: Item key id from get()\n  order (id)\n";
    assert_eq!(crate::parse(flat).unwrap().collections()[0].forms(), []);
}

#[test]
fn seeded_a_row_whose_example_is_not_its_form_alone_fails_the_census() {
    let both = "collection items: Item key id from get()\n  order served\n  name from \"/a\"\n";
    let origin = "collection items: Item key id origin\n  order served\n";
    let rows = [
        (ServedForm::MappedField, both),
        (ServedForm::ServedOrder, origin),
    ];
    assert_eq!(
        census(&rows),
        [
            "MappedField: its example uses [ServedOrder, MappedField]",
            "ServedOrder: order the collection by its key: `order (id)`",
        ]
    );
}

#[test]
fn a_keyword_names_a_field_in_every_served_form() {
    let source = "collection items: Item key (if, id) from get()\n  order (if, id)\n  if from \"/meta/value\"\n";
    let decl = crate::parse(source).unwrap().collections()[0].clone();
    assert_eq!(
        decl.forms(),
        [ServedForm::CompositeKey, ServedForm::MappedField]
    );
    assert_eq!(
        (decl.order.as_str(), decl.field_paths[0].field.as_str()),
        ("if", "if")
    );
}

#[test]
fn a_field_mapped_twice_is_refused_at_its_second_mapping() {
    let source = "collection items: Item key id from get()\n  order (id)\n  name from \"/a\"\n  label from \"/b\"\n  name from \"/c\"\n";
    let error = crate::parse(source).unwrap_err();
    assert_eq!(error.id, "syntax-duplicate-declaration");
    assert!(
        error
            .message
            .starts_with("collection field path `name` is declared twice; first declared at 3:"),
        "{}",
        error.message
    );
    assert_eq!(error.span.line, 5, "{error:?}");
}
