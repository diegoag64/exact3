use exact_store_api::{
    Batch,
    Bound::{self, *},
    Durability::*,
    Operation, Range, Refusal, Store, StoreDirectory,
};
use exact_store_memory::Directories;
use serde_json::{json, Value};
use std::path::Path;

fn refused(error: Refusal) -> Value {
    match error {
        Refusal::KeyOutOfBounds { bytes } => json!({"kind": "KeyOutOfBounds", "bytes": bytes}),
        Refusal::ReservedKey => json!({"kind": "ReservedKey"}),
        Refusal::BatchOutOfBounds => json!({"kind": "BatchOutOfBounds"}),
        other => panic!("unexpected named refusal {other}"),
    }
}

fn bound(bound: Bound<&[u8]>) -> Value {
    match bound {
        Unbounded => json!([0]),
        Included(key) => json!([1, key]),
        Excluded(key) => json!([2, key]),
    }
}

fn main() {
    let dir = Directories::default();
    let mut store = dir.open(Path::new(""), 1).unwrap();
    let (a, prefix, b, c, absent) = (&[0][..], &[0, 0][..], &[128][..], &[255][..], &[99][..]);
    let maximum = &[255; exact_store_api::MAX_KEY_BYTES][..];
    let mut cases = Vec::new();
    let edits = [
        (c, Some(&[33][..])),
        (maximum, Some(&[44][..])),
        (a, Some(&[11][..])),
        (prefix, Some(&[][..])),
        (b, Some(&[55][..])),
        (b, Some(&[22][..])),
        (absent, None),
        (absent, Some(&[99][..])),
        (absent, None),
        (&[100][..], None),
    ];
    let batch = |edits: &[(&[u8], Option<&[u8]>)]| {
        Batch::new(edits.iter().map(|(key, value)| match value {
            Some(value) => Operation::Put(key.to_vec(), value.to_vec()),
            None => Operation::Delete(key.to_vec()),
        }))
    };
    store.commit(&batch(&edits).unwrap(), Strict).unwrap();
    cases.push(json!({"op": "commit", "strict": true, "edits": edits, "value": null}));

    for (lo, hi, reverse, limit, stop) in [
        (Unbounded, Unbounded, false, u32::MAX, None),
        (Unbounded, Unbounded, true, u32::MAX, None),
        (Included(prefix), Included(b), false, 9, None),
        (Excluded(a), Excluded(c), false, 9, None),
        (Included(b), Unbounded, true, 1, None),
        (Unbounded, Included(b), false, 2, None),
        (Unbounded, Excluded(b), true, 9, None),
        (Included(c), Included(c), false, 1, None),
        (Included(maximum), Included(maximum), true, 1, None),
        (Excluded(c), Included(c), false, 1, None),
        (Included(c), Included(a), false, 9, None),
        (Unbounded, Unbounded, false, 0, None),
        (Unbounded, Unbounded, false, 9, Some(1)),
        (Unbounded, Unbounded, true, 9, Some(2)),
    ] {
        let mut rows = Vec::new();
        store
            .range(
                Range {
                    lo,
                    hi,
                    limit: limit as usize,
                    reverse,
                },
                &mut |key, value| {
                    rows.push((key.to_vec(), value.to_vec()));
                    stop != Some(rows.len())
                },
            )
            .unwrap();
        cases.push(
            json!({"op": "range", "lo": bound(lo), "hi": bound(hi), "reverse": reverse,
            "limit": limit, "stopAfter": stop, "value": rows}),
        );
    }

    let reserved = exact_store_api::RESERVED_PREFIX;
    for key in [prefix, absent, &[100], &[], reserved] {
        let mut row = json!({"op": "get", "key": key});
        match store.get(key) {
            Ok(value) => row["value"] = json!(value),
            Err(error) => row["refusal"] = refused(error),
        }
        cases.push(row);
    }
    for keys in [&[c, absent, prefix, c, a][..], &[][..], &[a, &[][..]][..]] {
        let mut row = json!({"op": "get_many", "keys": keys});
        match store.get_many(keys) {
            Ok(value) => row["value"] = json!(value),
            Err(error) => row["refusal"] = refused(error),
        }
        cases.push(row);
    }
    for key in [&[][..], reserved, &[1; 1025][..]] {
        let edits = [(a, Some(&[77][..])), (key, None)];
        cases.push(json!({"op": "commit", "strict": true, "edits": edits,
            "refusal": refused(batch(&edits).unwrap_err())}));
        cases.push(json!({"op": "get", "key": a, "value": store.get(a).unwrap()}));
    }
    let edge = exact_store_api::MAX_BATCH_BYTES - 14;
    for length in [edge + 1, edge] {
        let large = vec![55; length];
        let mut row = json!({"op": "commit", "strict": true, "largeValue": length, "key": a});
        match batch(&[(a, Some(&large)), (a, None)]) {
            Ok(batch) => {
                store.commit(&batch, Strict).unwrap();
                row["value"] = Value::Null;
            }
            Err(error) => row["refusal"] = refused(error),
        }
        cases.push(row);
        cases.push(json!({"op": "get", "key": a, "value": store.get(a).unwrap()}));
    }
    store
        .commit(&batch(&[(b, None)]).unwrap(), Relaxed)
        .unwrap();
    cases.push(
        json!({"op": "commit", "strict": false, "edits": [(b, None::<&[u8]>)], "value": null}),
    );
    cases.push(json!({"op": "get", "key": b, "value": store.get(b).unwrap()}));
    store.commit(&Batch::default(), Strict).unwrap();
    cases.push(json!({"op": "commit", "strict": true, "edits": [], "value": null}));
    println!("{}", json!(cases));
}
