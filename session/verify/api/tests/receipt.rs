//! The receipt's construction rules, each beside the seed it refuses: evidence no stronger
//! than its walk, a counterexample only when replayed to the same state, every fact once.
use exact_session_verify_api::*;

fn walked(cut: u64, merge: Merge) -> Walked {
    Walked {
        roots: vec!["/".into()],
        depth: 2,
        budget: 10,
        states: 3,
        deepest: 2,
        events: 4,
        cut,
        merge,
        varied: vec![],
        fixed: vec![],
        elapsed_ms: 1,
    }
}

fn claims(facts: &[Fact]) -> Vec<Claim> {
    let unknown = |f: &Fact| Claim::unknown(*f, "an obligation".into(), String::new());
    facts.iter().map(unknown).collect()
}

#[test]
fn a_walk_that_merges_nothing_and_is_not_cut_is_exhaustive() {
    assert_eq!(Evidence::of(walked(0, Merge::Path)).kind(), "exhaustive");
}

#[test]
fn seeded_a_cut_or_merged_walk_is_only_tested() {
    assert_eq!(Evidence::of(walked(1, Merge::Path)).kind(), "tested");
    assert_eq!(Evidence::of(walked(0, Merge::Key)).kind(), "tested");
}

#[test]
fn seeded_a_counterexample_reaching_another_state_is_refused() {
    let c = Counterexample { inputs: vec!["open /".into()] };
    let same = c.clone().replayed(7, 7, "1.00".into(), vec!["open /".into()]);
    assert!(same.is_ok());
    let other = c.replayed(7, 8, "1.00".into(), vec!["open /".into()]);
    assert!(other.unwrap_err().contains("does not replay"));
}

#[test]
fn seeded_a_receipt_missing_or_repeating_a_fact_is_refused() {
    assert!(Receipt::new("app".into(), vec![], claims(&Fact::ALL)).is_ok());
    let missing = Receipt::new("app".into(), vec![], claims(&Fact::ALL[1..]));
    assert!(missing.unwrap_err().contains("0 claims of `no-runtime-error`"));
    let mut twice = Fact::ALL.to_vec();
    twice.push(Fact::Controls);
    let twice = Receipt::new("app".into(), vec![], claims(&twice));
    assert!(twice.unwrap_err().contains("2 claims of `controls`"));
}

#[test]
fn a_receipt_with_a_false_claim_is_not_verified() {
    let c = Counterexample { inputs: vec!["open /".into()] };
    let replayed = c.replayed(1, 1, "1.00".into(), vec!["open /".into()]).unwrap();
    let mut all = claims(&Fact::ALL[..4]);
    let evidence = Evidence::of(walked(0, Merge::Key));
    all.push(Claim::refuted(Fact::Controls, evidence, replayed, "x".into(), vec![]));
    all.extend(claims(&Fact::ALL[5..]));
    let r = Receipt::new("app".into(), vec![], all).unwrap();
    assert_eq!(r.verdict(), "not verified (hostless): 0 held, 1 false, 6 unknown");
    assert!(r.to_string().contains("controls: false, tested ("));
}
