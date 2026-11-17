//! Development counters; no release publication links this instrument.
pub(crate) fn instrument(runtime: &str) -> Result<String, String> {
    crate::active::events::replace_once(
        runtime,
        "function turn(body){",
        "function turn(body){$work.turns++;",
    )
}
#[test]
fn seeded_turn_counter_requires_one_hook() {
    for source in ["absent", "function turn(body){function turn(body){"] {
        assert!(instrument(source).is_err());
    }
    assert!(instrument("function turn(body){").is_ok());
}

pub(crate) fn number(source: &str) -> Result<String, String> {
    crate::active::events::replace_once(source, "$num=s=>{", "$num=s=>{$work.parses++;")
}
#[test]
fn seeded_number_counter_requires_one_hook() {
    assert!(number("missing").is_err());
    assert!(number("$num=s=>{$num=s=>{").is_err());
    assert!(number("const $num=s=>{return s};")
        .unwrap()
        .contains("$work.parses++"));
}

pub(crate) fn rows(source: &str) -> Result<String, String> {
    crate::active::events::replace_once(
        source,
        "rows.flatMap(v=>{",
        "rows.flatMap(v=>{$work.rowVisits++;",
    )
}
#[test]
fn seeded_row_counter_requires_one_hook() {
    for source in ["absent", "rows.flatMap(v=>{rows.flatMap(v=>{"] {
        assert!(rows(source).is_err());
    }
    assert!(rows("rows.flatMap(v=>{")
        .unwrap()
        .contains("$work.rowVisits++"));
}
