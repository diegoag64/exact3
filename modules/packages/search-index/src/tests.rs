use super::*;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;

#[test]
fn mirror_indexes_ranks_prefix_queries_and_removes() {
    let mut mirror = SearchMirror::default();
    mirror
        .upsert(SearchDocument {
            id: "doc-1".into(),
            title: "Train Schedule".into(),
            body: "Express departures from Palo Alto".into(),
            keywords: vec!["transit".into()],
            route: "/schedule".into(),
        })
        .unwrap();
    mirror
        .upsert(SearchDocument {
            id: "doc-2".into(),
            title: "Palo Alto Cafe".into(),
            body: "Coffee near the train station".into(),
            keywords: vec![],
            route: "/cafe".into(),
        })
        .unwrap();

    let hits = mirror.query("train", 10);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].id, "doc-1");

    assert!(mirror.remove("doc-1"));
    assert_eq!(mirror.query("train", 10).len(), 1);
}

#[test]
fn seeded_empty_id_refused_and_reducer_pure() {
    schema().validate().unwrap();
    let mut mirror = SearchMirror::default();
    assert!(mirror
        .upsert(SearchDocument {
            id: " ".into(),
            title: "Bad".into(),
            body: String::new(),
            keywords: vec![],
            route: "/ok".into(),
        })
        .is_err());

    let env = StepEnv {
        now_ms: 0,
        target: Target::Ios,
        provider: "default".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let mut args = BTreeMap::new();
    args.insert("id".into(), json!("d1"));
    let sched: Vec<_> = vec![
        ReducerInput::Call {
            request_id: 1,
            operation: "indexDocuments".into(),
            args,
        },
        ReducerInput::Call {
            request_id: 2,
            operation: "search".into(),
            args: BTreeMap::new(),
        },
    ]
    .into_iter()
    .map(|i| (env.clone(), i))
    .collect();
    verify_reducer_purity(&SearchIndexReducer, &sched, 0).unwrap();
}
