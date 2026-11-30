use contract_syntax::{parse, File};

const DECL: &str = "shape Note\n  id: string\n  title: string\ncollection notes: Note key id origin\n  order (id)\n";

fn app(body: &str) -> File {
    parse(&format!("{DECL}component Notes\n{body}")).unwrap()
}

#[test]
fn origin_result_name_binds_at_the_write() {
    let file = app(
        "  action save\n    write saved = notes.put(Note(id=\"a\", title=\"b\"))\n  view\n    text \"ok\"\n",
    );
    let checked = contract_types::check(&file, |_| false)
        .map_err(|e| e.to_string())
        .unwrap();
    let component = &checked.expanded.root;
    let scope = checked
        .types
        .component_scope(component, &checked.types.components[0]);
    let site = component.actions[0].body[0].span();
    assert_eq!(
        scope.status_ref("saved", component.view[0].span(), &checked.types.shapes),
        Some(contract_types::StatusRef::Write(site))
    );
}

#[test]
fn origin_status_reads_type() {
    use contract_types::Ty;
    let file = app(
        "  action save\n    write saved = notes.put(Note(id=\"a\", title=\"b\"))\n  derive busy = pending(notes) or pending(saved)\n  derive ready = current(notes)\n  derive bad = failed(notes) or failed(saved)\n  derive collectionError = failure(notes)\n  derive writeError = failure(saved)\n  view\n    text \"ok\"\n",
    );
    let checked = contract_types::check(&file, |_| false).unwrap();
    let failure = Ty::Option(Box::new(Ty::Record("Failure".into())));
    assert_eq!(
        checked.types.components[0].derives,
        [Ty::Bool, Ty::Bool, Ty::Bool, failure.clone(), failure]
    );

    let invalid = app(
        "  action save\n    write saved = notes.put(Note(id=\"a\", title=\"b\"))\n  derive ready = current(saved)\n  view\n    text \"ok\"\n",
    );
    let error = contract_types::check(&invalid, |_| false).err().unwrap();
    assert_eq!(
        (
            error.id,
            error.span.line,
            error.span.col,
            error.span.end_col
        ),
        ("type-current-argument", 9, 26, 31)
    );
    assert!(error.message.contains("pending(saved)"));
}

#[test]
fn origin_direct_for_uses_the_declared_key() {
    const WINDOW: &str = "    list virtualized=true height=384 estimated-item-height=48\n      for n in notes\n        text n.title\n";
    let file = app(&format!("  view\n{WINDOW}"));
    let checked = contract_types::check(&file, |_| false).unwrap();
    let [contract_syntax::Node::Element { children, .. }] = checked.expanded.root.view.as_slice()
    else {
        panic!("expected list");
    };
    let [contract_syntax::Node::Each { key, .. }] = children.as_slice() else {
        panic!("expected direct for");
    };
    assert!(matches!(key, contract_syntax::Expr::Member(_, field, _) if field == "id"));

    for (view, line) in [
        ("    text notes\n".to_owned(), 8),
        (WINDOW.replace("virtualized=true", "virtualized=false"), 9),
        (WINDOW.replace("height=384", "height=(384 + 0)"), 9),
        (format!("{WINDOW}{WINDOW}"), 12),
    ] {
        let invalid = app(&format!("  view\n{view}"));
        let error = contract_types::check(&invalid, |_| false).err().unwrap();
        assert_eq!(
            (error.id, error.span.line),
            ("type-collection-window", line)
        );
        assert!(error.message.contains("one windowed list"));
    }
    let shadowed = app(&format!(
        "  state notes = [Note(id=\"a\", title=\"b\")]\n  view\n{WINDOW}"
    ));
    let error = contract_types::check(&shadowed, |_| false).err().unwrap();
    assert_eq!(error.id, "type-collection-window");
    assert!(error.message.contains("shadowing `notes`"));

    let forward = parse(&format!(
        "component Notes\n  view\n{}{DECL}",
        WINDOW
            .replace("for n in notes", "for notes in notes")
            .replace("text n.title", "text notes.title"),
    ))
    .unwrap();
    assert!(contract_types::check(&forward, |_| false).is_ok());
}

#[test]
fn origin_refusals_are_located() {
    const VIEW: &str = "  view\n    text \"ok\"\n";
    let empty = format!("{DECL}component Notes\n{VIEW}");
    let action = |params: &str, statements: &str| {
        format!("{DECL}component Notes\n  action edit{params}\n{statements}{VIEW}")
    };
    for (source, id, line, token, message) in [
        (
            empty.replace("id origin", "id replica"),
            "syntax-collection-authority",
            4,
            "replica",
            "requires `origin`",
        ),
        (
            empty.replace("id origin", "id shared"),
            "syntax-collection-authority",
            4,
            "shared",
            "requires `origin`",
        ),
        (
            empty.replace("  order (id)", "  order (id)\n  order (id)"),
            "syntax-duplicate-declaration",
            6,
            "order",
            "declared twice",
        ),
        (
            empty.replace("order (id)", "order (title)"),
            "syntax-collection-order-key",
            5,
            "title",
            "order (id)",
        ),
        (
            empty.replace("  id: string\n", ""),
            "type-collection-key",
            3,
            "id",
            "id: string",
        ),
        (
            empty.replace("id: string", "id: number"),
            "type-collection-key",
            4,
            "id",
            "id: string",
        ),
        (
            action("", "    write notes.add(Note(id=\"a\", title=\"b\"))\n"),
            "type-write-add-key",
            8,
            "id",
            "omit it",
        ),
        (
            action("", "    write notes.put(Note(id=\"a\"))\n"),
            "type-record-missing",
            8,
            "Note(",
            "`title`",
        ),
        (
            format!("{DECL}component Notes\n  write notes.remove(\"a\")\n{VIEW}"),
            "syntax-write-outside-action",
            7,
            "write",
            "inside an action",
        ),
        (
            action("", "    write notes.remove(\"a\") then done else report\n"),
            "syntax-write-continuation",
            8,
            "then",
            "read a named write",
        ),
        (
            action("", "    write unknown.remove(\"a\")\n"),
            "type-write-target",
            8,
            "unknown",
            "declare the collection in the file",
        ),
        (
            action("", "    write notes.remove(1)\n"),
            "type-write-remove-key",
            8,
            "1",
            "string key",
        ),
        (
            action("(saved: string)", "    write saved = notes.remove(saved)\n"),
            "type-write-result-name",
            8,
            "saved",
            "already visible",
        ),
        (
            action(
                "",
                "    write saved = notes.remove(\"a\")\n    write saved = notes.remove(\"b\")\n",
            ),
            "type-write-result-name",
            9,
            "saved",
            "already names a write",
        ),
    ] {
        let (found, span, text) = match parse(&source) {
            Err(e) => (e.id, e.span, e.message),
            Ok(file) => {
                let e = contract_types::check(&file, |_| false)
                    .err()
                    .expect("expected refusal");
                (e.id, e.span, e.message)
            }
        };
        assert_eq!((found, span.line), (id, line), "{source}\n{text}");
        let authored = source.lines().nth(line as usize - 1).unwrap();
        let col = authored.find(token).unwrap() as u32 + 1;
        assert_eq!(
            span,
            contract_syntax::Span::at(line, col, col + token.trim_end_matches('(').len() as u32, 0),
            "{text}"
        );
        assert!(text.contains(message), "{text}");
    }
}

#[test]
fn contextual_collection_words_keep_their_old_roles() {
    let file = parse(
        "shape collection\n  key: string\nfn origin(key: string): string = key\ncomponent App\n  state order = collection(key=origin(\"a\"))\n  action write(v: string)\n    order = collection(key=v)\n  action run\n    write(order.key)\n  view\n    text order.key\n",
    )
    .unwrap();
    assert!(file.collections().is_empty());
    assert!(contract_types::check(&file, |_| false).is_ok());

    let file = parse(
        "component App\n  state write = false\n  action run\n    write = write and true\n  view\n    text write testId=\"value\"\n",
    )
    .unwrap();
    assert!(contract_types::check(&file, |_| false).is_ok());
}

fn refusal(file: &File) -> contract_types::TypeError {
    contract_types::check(file, |_| false)
        .err()
        .expect("expected a refusal")
}

const SAVE: &str = "    write saved = notes.remove(\"a\")\n";
const VIEW: &str = "  view\n    text \"ok\"\n";
const WINDOW: &str = "    list virtualized=true height=384 estimated-item-height=48\n      for n in notes\n        text n.title\n";

#[test]
fn origin_window_refuses_a_second_component_instance() {
    for placements in [
        "    Rows()
    Rows()
"
        .to_owned(),
        "    Wrapper()
    Wrapper()
component Wrapper
  view
    Rows()
"
        .to_owned(),
    ] {
        let file = app(&format!(
            "  view
{placements}component Rows
  view
{WINDOW}"
        ));
        let error = refusal(&file);
        assert_eq!(error.id, "type-collection-window");
        let name = placements
            .lines()
            .next()
            .unwrap()
            .trim()
            .trim_end_matches("()");
        assert_eq!(
            (error.span.line, error.span.col, error.span.end_col),
            (9, 5, 5 + name.len() as u32)
        );
        assert!(error.message.contains("8:5"), "{error}");
    }
    let single = app(&format!(
        "  view
    if true
      Rows()
component Rows
  view
{WINDOW}"
    ));
    assert!(contract_types::check(&single, |_| false).is_ok());
}

#[test]
fn origin_window_refuses_placement_in_a_repeat() {
    let file = app(&format!("  view\n    for index in [1, 2] key=index\n      if index > 0\n        Rows()\ncomponent Rows\n  view\n{WINDOW}"));
    let error = refusal(&file);
    assert_eq!(error.id, "type-collection-window");
    assert_eq!((error.span.line, error.span.col), (10, 9));
}

#[test]
fn origin_window_refuses_two_conditional_placements() {
    let file = app(&format!("  state first = true\n  state second = true\n  view\n    if first\n      Rows()\n    if second\n      Rows()\ncomponent Rows\n  view\n{WINDOW}"));
    let error = refusal(&file);
    assert_eq!(error.id, "type-collection-window");
    assert_eq!((error.span.line, error.span.col), (13, 7));
    assert!(error.message.contains("11:7"), "{error}");
}

#[test]
fn origin_result_refuses_later_local_bindings() {
    for (body, line, col) in [
        (format!("  action edit\n{SAVE}    let saved = \"x\"\n{VIEW}"), 9, 9),
        (format!("  action edit\n{SAVE}    if true\n      let saved = \"x\"\n{VIEW}"), 10, 11),
        (format!("  action edit\n{SAVE}    let saved = \"x\"\n    if pending(saved)\n      print(saved)\n{VIEW}"), 9, 9),
        (format!("  action edit\n{SAVE}  view\n{}", WINDOW.replace("for n in notes", "for saved in notes").replace("text n.title", "text pending(saved)")), 11, 11),
    ] {
        let error = refusal(&app(&body));
        assert_eq!((error.id, error.span), (
            "type-write-result-name",
            contract_syntax::Span::at(line, col, col + 5, 0),
        ), "{body}\n{error}");
    }
}

#[test]
fn origin_add_requires_a_constructor_without_a_key() {
    for arg in [
        "Note(existing, title=\"changed\")",
        "existing",
        "makeNote()",
        "true ? existing : existing",
        "Note(id=\"a\", title=\"b\")",
    ] {
        let source = format!("{DECL}fn makeNote(): Note = Note(id=\"a\", title=\"b\")\ncomponent Notes\n  action edit(existing: Note)\n    write notes.add({arg})\n{VIEW}");
        let file = parse(&source).unwrap();
        let error = refusal(&file);
        assert_eq!(error.id, "type-write-add-key", "{arg}: {error}");
        assert_eq!(error.span.line, 9);
        assert!(error.message.contains("`put`"), "{arg}: {error}");
    }
}

#[test]
fn origin_write_names_the_declaration_that_shadows_its_target() {
    for (component, action, write_line, col, kind, declaration) in [
        ("  state notes = \"\"\n", "  action edit\n    write notes.remove(\"a\")\n", 9, 11, "state", "7:9"),
        ("", "  action edit(notes: string)\n    write notes.remove(\"a\")\n", 8, 11, "parameter", "7:15"),
        ("", "  action edit\n    let notes = \"\"\n    write notes.remove(\"a\")\n", 9, 11, "local", "8:9"),
        ("", "  action edit\n    match some(\"a\")\n      case some(notes)\n        write notes.remove(\"a\")\n      case none\n        print(\"none\")\n", 10, 15, "local", "9:17"),
    ] {
        let error = refusal(&app(&format!("{component}{action}{VIEW}")));
        assert_eq!((error.id, error.span), ("type-write-target", contract_syntax::Span::at(write_line, col, col + 5, 0)));
        assert!(error.message.contains(&format!("{kind} `notes` at {declaration} hides the collection `notes`")), "{error}");
    }
}
