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
        exact_degraded: vec![],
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
    assert_eq!(Evidence::of(walked(0, Merge::ExactState)).kind(), "exhaustive");
    assert_eq!(Evidence::of(walked(1, Merge::ExactState)).kind(), "tested");
    let mut degraded = walked(0, Merge::ExactState);
    degraded.exact_degraded.push("opaque: seeded".into());
    assert_eq!(Evidence::of(degraded).kind(), "tested");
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
    assert_eq!(r.execution(), ExecutionOutcome::Failed);
    assert_eq!(r.coverage(), CoverageOutcome::Incomplete);
    assert!(!r.exit_ok());
    assert_eq!(r.verdict(), "not verified, incomplete (hostless): 0 held, 1 false, 6 unknown");
    assert!(r.to_string().contains("controls: false, tested ("));
}

#[test]
fn seeded_all_four_execution_coverage_combinations_are_honest() {
    let ev = Evidence::of(walked(0, Merge::Path));
    let held_all: Vec<Claim> =
        Fact::ALL.iter().map(|f| Claim::held(*f, ev.clone(), String::new(), vec![])).collect();
    // 1. ZeroDefects + Complete -> verified, exit_ok = true
    let r_vc = Receipt::new("app".into(), vec![], held_all.clone()).unwrap();
    assert_eq!(r_vc.execution(), ExecutionOutcome::ZeroDefects);
    assert_eq!(r_vc.coverage(), CoverageOutcome::Complete);
    assert!(r_vc.exit_ok());
    assert_eq!(r_vc.verdict(), "verified (hostless): 7 held, 0 false, 0 unknown");

    // 2. ZeroDefects + Incomplete -> NEVER says "verified", exit_ok = false
    let mut with_unknown = held_all.clone();
    with_unknown[0] = Claim::unknown(Fact::ALL[0], "unbounded loop".into(), String::new());
    let r_zi = Receipt::new("app".into(), vec![], with_unknown).unwrap();
    assert_eq!(r_zi.execution(), ExecutionOutcome::ZeroDefects);
    assert_eq!(r_zi.coverage(), CoverageOutcome::Incomplete);
    assert!(!r_zi.exit_ok());
    assert!(!r_zi.verdict().contains("verified"));
    assert_eq!(r_zi.verdict(), "incomplete (hostless): 6 held, 0 false, 1 unknown");

    // 3. Failed + Complete -> fully checked failure
    let c = Counterexample { inputs: vec!["open /".into()] };
    let replayed = c.replayed(1, 1, "1.00".into(), vec!["open /".into()]).unwrap();
    let mut with_false = held_all;
    with_false[0] = Claim::refuted(Fact::ALL[0], ev, replayed, "bug".into(), vec![]);
    let r_fc = Receipt::new("app".into(), vec![], with_false).unwrap();
    assert_eq!(r_fc.execution(), ExecutionOutcome::Failed);
    assert_eq!(r_fc.coverage(), CoverageOutcome::Complete);
    assert!(!r_fc.exit_ok());
    assert_eq!(r_fc.verdict(), "not verified (hostless): 6 held, 1 false, 0 unknown");
}
