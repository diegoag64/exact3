#![cfg(exact_native)]
use exact_kernel::Kernel;
use exact_runner::Runner;
use exact_scene::*;
fn tables(attributes: &str) -> Result<Tables, String> {
    let source =
        format!("component App\n  view\n    input aria-label=\"Field\" value=\"\" {attributes}\n");
    let plan = contract::compile(&source).unwrap();
    let runner = Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap();
    walk(runner.kernel(), &Facts::default())
}
#[test]
fn fields_carry_every_trait_and_refuse_tokens_without_a_platform_meaning() {
    // An added field requires operations here instead of disappearing from acceptance.
    let FieldHints {
        node: _,
        capitalization: _,
        keyboard: _,
        returnkey: _,
        content: _,
        correction_off: _,
        spelling_off: _,
        secure: _,
        coloured: _,
        light: _,
        dark: _,
        placeholder_offset: _,
        placeholder_count: _,
    } = FieldHints::default();
    let t=tables("placeholder=\"Name\" autocapitalize=\"words\" autocomplete=\"section-account shipping name\" enterkeyhint=\"send\" inputmode=\"decimal\"").unwrap();
    let (r, text) = t.sides.fields.values().next().unwrap();
    assert_eq!(text, "Name");
    assert_eq!(r.capitalization, field_capitalization("words").unwrap());
    assert_eq!(r.content, field_content("name").unwrap());
    assert_eq!(r.returnkey, field_returnkey("send").unwrap());
    assert_eq!(r.keyboard, field_keyboard("decimal").unwrap());
    for value in ["country", "tel-local", "impp", "transaction-amount", "photo"] {
        assert!(tables(&format!("autocomplete=\"{value}\"")).unwrap_err().contains(value));
    }
    assert!(tables("enterkeyhint=\"previous\"").unwrap_err().contains("previous"));
    let t = tables("autocomplete=\"off\"").unwrap();
    let r = t.sides.fields.values().next().unwrap().0;
    assert_eq!((r.content, r.correction_off, r.spelling_off), (0, 1, 1));
    let t = tables("").unwrap();
    let (r, text) = t.sides.fields.values().next().unwrap();
    assert_eq!((r.content, r.correction_off, r.spelling_off), (0, 0, 0));
    assert!(text.is_empty());
}
