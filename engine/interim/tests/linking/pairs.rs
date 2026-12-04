use super::*;

/// Row pairs (LLP 1078): only a plan with a list takes, records or publishes them, so a core
/// construction links none of these.
pub(super) const PAIRING: &[&str] = &[
    "6kernel8replaced",
    "6runner5pairs",
    "10collection4pair",
    "8receipts5pairs",
    "14publish_paired",
];

/// The check refuses a product that links the kernel's pair ring or the runner's pairing.
#[test]
fn the_link_check_refuses_row_pairing() {
    let ring = "t __RNvXs_NtNtCs2_12exact_kernel6kernel8replacedNtB4_8ReplacedNtNtCs3_4core3any3Any7type_id";
    let take = "t __RNvMNtNtCs1_12exact_runner6runner5pairsINtB2_6RunnerpE10take_pairs";
    assert_eq!(
        absent(&format!("{ring}\n{take}")),
        Err(vec!["6kernel8replaced", "6runner5pairs"])
    );
}

#[test]
fn drop_glue_is_not_linked_code_and_a_module_function_is() {
    let glue = "t __RNvMs6_NtCs6_5alloc2rcINtB5_2RcDNtNtCs1_12exact_runner8geometry14InlineGeometryEL_E9drop_slowCs4_8contract";
    assert_eq!(absent(glue), Ok(()));
    let code = "t __RNvNtCs1_12exact_runner8geometry7measure";
    assert_eq!(
        absent(&format!("{glue}\n{code}")),
        Err(vec!["exact_runner8geometry"])
    );
}
