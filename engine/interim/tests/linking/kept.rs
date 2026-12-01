//! The link check names the declared kept path absent from a core product (LLP 1162.000 D2),
//! and refuses a product that links its rule or its door.
use super::absent;

/// A declared source's kept answers: a plan with no `keep` row links none of the rule, the
/// image or the door.
pub const KEPT: &[&str] = &[
    "6runner13kept_declared",
    "20exact_engine_interim4kept",
    "11KeptAnswers",
    "12KeptDeclared",
    "16take_kept_writes",
];

#[test]
fn the_link_check_refuses_the_declared_kept_path() {
    let rule = "t _RNvMNtNtCs1_12exact_runner6runner13kept_declaredINtB4_6RunnerE9kept_hook";
    let door = "t _RNvXNtCs1_20exact_engine_interim4keptNtB2_7InteriumNtCs1_17exact_engine_api11KeptAnswers9open_kept";
    assert_eq!(absent(rule), Err(vec!["6runner13kept_declared"]));
    assert_eq!(
        absent(door),
        Err(vec!["20exact_engine_interim4kept", "11KeptAnswers"])
    );
}
