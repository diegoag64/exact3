//! LLP 1019 D1–D3/§5: declared fonts lower to plan identity, and every
//! portable refusal happens before a host can substitute a font.

use exact_kernel::Kernel;
use exact_plan::Value;
use exact_runner::{DataError, DataSource, Runner};

#[derive(Default)]
struct NoData;

impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
}

struct SelectedFont;
impl DataSource for SelectedFont {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        match source {
            "selectedFont" => Ok(Value::str("Menlo")),
            _ => Err(DataError::UnknownSource(source.into())),
        }
    }
}

#[test]
fn a_state_string_can_name_an_installed_family_at_runtime() {
    for source in [
        "state family = \"Arial\"",
        "resource family = selectedFont() as shape string",
    ] {
        let plan = contract::compile(&format!(
            "component App\n  {source}\n  view\n    text \"The quick brown fox\" font-family=family testId=\"sample\"\n"
        ))
        .unwrap();
        assert!(plan.nodes.iter().any(|node| node.bindings.iter().any(|id| {
            let binding = plan.binding(id);
            binding.kind == exact_plan::BindingKind::Style
                && binding.id == exact_kernel::StyleId::FontFamily as u16
        })));
    }
}

#[test]
fn runner_interns_a_runtime_family_above_plan_stacks() {
    let plan = contract::compile(
        "component App\n  state family = \"Arial\"\n  action pick(name: string)\n    family = name\n  view\n    text \"Mmmm\" font-family=family testId=\"sample\"\n",
    )
    .unwrap();
    let count = plan.stacks.len();
    let mut runner = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let family = |runner: &Runner<NoData>| {
        let kernel = runner.kernel();
        kernel
            .node_by_key(kernel.find_by_test_id("sample")[0])
            .unwrap()
            .style
            .font_family
    };
    assert_eq!(family(&runner) as usize, count);
    assert_eq!(runner.runtime_font_stacks(), vec!["Arial".to_string()]);
    let changed = runner
        .act("pick", vec![Value::str("Menlo, ui-monospace")])
        .unwrap();
    assert!(changed.layout_invalidated);
    assert_eq!(family(&runner) as usize, count + 1);
    assert_eq!(
        runner.runtime_font_stacks(),
        ["Arial", "Menlo, ui-monospace"]
    );
    runner.act("pick", vec![Value::str("Arial")]).unwrap();
    assert_eq!(family(&runner) as usize, count);
}

#[test]
fn invalid_runtime_family_values_leave_the_inherited_family() {
    let plan = contract::compile(
        "component App\n  state family = \"Menlo\"\n  action pick(name: string)\n    family = name\n  view\n    column font-family=\"serif\"\n      text \"child\" font-family=family testId=\"sample\"\n",
    ).unwrap();
    let mut runner = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let family = |runner: &Runner<NoData>| {
        let kernel = runner.kernel();
        let node = kernel
            .node_by_key(kernel.find_by_test_id("sample")[0])
            .unwrap();
        node.text_style().font_family
    };
    // Each is refused by the browser, or is a CSS-wide keyword that
    // inherits: the parent's `serif` (stack 4).
    for value in [
        "inherit",
        "unset",
        "revert",
        "revert-layer",
        "serif,,monospace",
        "Arial;",
        "Arial, 1x",
        "default",
        "serif Foo",
    ] {
        runner.act("pick", vec![Value::str("Menlo")]).unwrap();
        runner.act("pick", vec![Value::str(value)]).unwrap();
        assert_eq!(family(&runner), 4, "{value}");
    }
    assert_eq!(runner.runtime_font_stacks(), ["Menlo"]);
    // `initial` is the row's initial value, the kernel's family 0
    // (`system-ui`), not the parent's.
    runner.act("pick", vec![Value::str("initial")]).unwrap();
    assert_eq!(family(&runner), 0);
    assert_eq!(runner.runtime_font_stacks(), ["Menlo"]);
}

#[test]
fn an_optional_runtime_family_uses_its_inner_string() {
    let plan = contract::compile(
        "component App\n  state family = some(\"Menlo\")\n  view\n    text \"Mmmm\" font-family=family testId=\"sample\"\n",
    )
    .unwrap();
    let count = plan.stacks.len();
    let runner = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let kernel = runner.kernel();
    let sample = kernel
        .node_by_key(kernel.find_by_test_id("sample")[0])
        .unwrap();
    assert_eq!(sample.style.font_family as usize, count);
}

#[test]
fn a_data_source_family_is_interned_even_when_its_name_is_absent_from_source() {
    let plan = contract::compile(
        "component App\n  resource family = selectedFont() as shape string\n  view\n    text \"Mmmm\" font-family=family testId=\"sample\"\n",
    )
    .unwrap();
    let count = plan.stacks.len();
    let runner = Runner::boot(
        plan,
        SelectedFont,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let kernel = runner.kernel();
    let sample = kernel
        .node_by_key(kernel.find_by_test_id("sample")[0])
        .unwrap();
    assert_eq!(sample.style.font_family as usize, count);
    assert_eq!(runner.runtime_font_stacks(), ["Menlo"]);
}

#[test]
fn unsupported_css_generics_are_diagnosed_and_quoted_names_stay_local() {
    for name in ["cursive", "fantasy", "math", "emoji", "fangsong"] {
        let error = contract::compile(&format!(
            "component App\n  view\n    text \"x\" font-family=\"{name}, sans-serif\"\n"
        ))
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("CSS generic family") && error.contains("no native mapping"),
            "{error}"
        );
        contract::compile(&format!(
            "component App\n  view\n    text \"x\" font-family=\"'{name}', sans-serif\"\n"
        ))
        .unwrap();
    }
}

#[test]
fn literal_family_quotes_preserve_the_name_and_fallback() {
    for (family, name) in [
        (r#""O'Brien", serif"#, "O'Brien"),
        (r#""'Missing'", serif"#, "'Missing'"),
        (r#"'Say "hi" again', serif"#, r#"Say "hi" again"#),
    ] {
        let literal = serde_json::to_string(family).unwrap();
        let plan = contract::compile(&format!(
            "component App\n  view\n    text \"x\" testId=\"text\" font-family={literal}\n"
        ))
        .unwrap();
        let stack = exact_runner::bridge::plan_stack(&plan, family).unwrap();
        let members: Vec<_> = plan
            .stack(exact_plan::StacksId(stack.into()))
            .members
            .iter()
            .map(|id| {
                let member = plan.stack_member(id);
                (
                    member.kind,
                    member.family.map(|f| plan.str(plan.familie(f).name)),
                )
            })
            .collect();
        assert_eq!(
            members,
            [
                (exact_plan::StackMemberKind::Family, Some(name)),
                (exact_plan::StackMemberKind::Serif, None),
            ],
            "{family}"
        );
        let r = Runner::boot(
            plan,
            NoData,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let k = r.kernel();
        let node = k.node_by_key(k.find_by_test_id("text")[0]).unwrap();
        assert_eq!(node.style.font_family, stack, "{family}");
    }

    for family in [
        r#"'"Missing"', monospace"#,
        r#"'"Missing', monospace"#,
        r#"'Missing"', monospace"#,
        r#"'Say "hi"', serif"#,
    ] {
        let literal = serde_json::to_string(family).unwrap();
        let error = contract::compile(&format!(
            "component App\n  view\n    text \"x\" font-family={literal}\n"
        ))
        .unwrap_err();
        assert_eq!(error.id, "lower-font-family-list", "{error}");
        assert!(error.message.contains("quote"), "{error}");
    }
}

#[test]
fn css_quoted_commas_do_not_alias_lists_and_family_matching_ignores_case() {
    let plan = contract::compile("component App\n  view\n    column\n      text \"a\" font-family=\"'Comma, Family'\"\n      text \"b\" font-family=\"Comma, Family\"\n      text \"c\" font-family=\"Inter\"\n      text \"d\" font-family=\"inter\"\n").unwrap();
    assert_eq!(
        plan.families
            .iter()
            .filter(|f| plan.str(f.name) == "Inter")
            .count(),
        1
    );
    assert!(plan.stacks.iter().any(|s| s.members.len == 2
        && s.members
            .iter()
            .all(|id| plan.stack_member(id).kind == exact_plan::StackMemberKind::Family)));
    assert!(plan
        .families
        .iter()
        .any(|f| plan.str(f.name) == "Comma, Family"));
}

#[test]
fn font_variant_ligatures_reaches_text_and_fields_and_refuses_a_pair() {
    let source = "component App\n  state off = true\n  view\n    column\n      text \"a://b\" testId=\"text\" font-variant-ligatures=(off ? \"none\" : \"normal\")\n      input testId=\"field\" value=\"a://b\" font-variant-ligatures=\"no-contextual\" aria-label=\"Field\"\n";
    let plan = contract::compile(source).unwrap();
    let r = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let k = r.kernel();
    let style = |id: &str| {
        k.node_by_key(k.find_by_test_id(id)[0])
            .unwrap()
            .style
            .font_variant_ligatures
    };
    assert_eq!(
        style("text"),
        exact_kernel::FontVariantLigatures::bits("none").unwrap()
    );
    assert_eq!(
        style("field"),
        exact_kernel::FontVariantLigatures::NoContextual.keyword_bits()
    );
    let error = contract::compile(
        "component App\n  view\n    text \"1\" font-variant-ligatures=\"contextual no-contextual\"\n",
    )
    .unwrap_err();
    assert_eq!(error.id, "lower-attr-value");
    assert!(
        error.message.contains("at most one of each pair"),
        "{error}"
    );
}
