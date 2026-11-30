//! Differential reference oracle + Memory/SQLite equivalence, causal reordered
//! confirmation defense, pre-commit budget validation, missing-field index parity,
//! ordered follower-batch coalescing, fail-closed corruption refusal, overflow
//! admission freeze, and W10 index scaling tests (LLP 1192 D2).
use exact_store_api::{Batch, Durability, Operation, Store, StoreDirectory};
use exact_store_collection::*;
use exact_store_memory::Directories;
use exact_store_sqlite::SqliteDirectory;
use std::collections::BTreeMap;
use std::path::Path;

fn fields(pairs: &[(&str, &str)]) -> Fields {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn default_indexes() -> Vec<IndexSpec> {
    vec![
        IndexSpec {
            name: "by_title".into(),
            field: "title".into(),
        },
        IndexSpec {
            name: "by_tag".into(),
            field: "tag".into(),
        },
    ]
}

/// Independent naive in-memory reference model sharing ZERO code with `Collection`.
#[derive(Default)]
struct ReferenceModel {
    confirmed: BTreeMap<String, Fields>,
    outbox: Vec<(u64, OutboxOp)>,
    next_seq: u64,
    aliases: BTreeMap<String, String>,
    stable_ids: BTreeMap<String, String>,
    cursors: BTreeMap<String, Vec<u8>>,
}

impl ReferenceModel {
    fn new() -> Self {
        Self {
            next_seq: 1,
            ..Default::default()
        }
    }

    fn resolve(&self, id: &str) -> String {
        let mut cur = id;
        for _ in 0..32 {
            if let Some(n) = self.aliases.get(cur) {
                cur = n;
            } else {
                break;
            }
        }
        cur.to_string()
    }

    fn stable(&self, id: &str) -> String {
        self.stable_ids
            .get(id)
            .cloned()
            .unwrap_or_else(|| id.to_string())
    }

    fn upsert(&mut self, id: &str, f: Fields) {
        self.confirmed.insert(id.to_string(), f);
    }

    fn follower_batch(&mut self, cursor: &str, val: &[u8], changes: &[FollowerChange]) {
        for ch in changes {
            match ch {
                FollowerChange::Upsert { id, fields } => {
                    self.confirmed.insert(id.clone(), fields.clone());
                }
                FollowerChange::Remove { id } => {
                    self.confirmed.remove(id);
                }
            }
        }
        self.cursors.insert(cursor.to_string(), val.to_vec());
    }

    fn enqueue(&mut self, op: OutboxOp) -> u64 {
        let seq = self.next_seq;
        self.next_seq += 1;
        self.outbox.push((seq, op));
        seq
    }

    fn confirm(&mut self, seq: u64, server_id: Option<&str>, confirmed_fields: Option<Fields>) {
        let pos = self.outbox.iter().position(|(s, _)| *s == seq).unwrap();
        let (_, op) = self.outbox.remove(pos);
        match op {
            OutboxOp::Insert { temp_id, fields } => {
                let final_id = server_id.unwrap_or(&temp_id).to_string();
                let final_fields = confirmed_fields.unwrap_or(fields);
                self.confirmed.insert(final_id.clone(), final_fields);
                if final_id != temp_id {
                    let st = self.stable(&temp_id);
                    self.aliases.insert(temp_id, final_id.clone());
                    self.stable_ids.insert(final_id, st);
                }
            }
            OutboxOp::Patch { target_id, fields } => {
                let resolved = self.resolve(&target_id);
                let final_id = server_id.unwrap_or(&resolved).to_string();
                let mut merged = self.confirmed.get(&resolved).cloned().unwrap_or_default();
                if let Some(cf) = confirmed_fields {
                    merged = cf;
                } else {
                    for (k, v) in fields {
                        merged.insert(k, v);
                    }
                }
                if final_id != resolved {
                    self.confirmed.remove(&resolved);
                    let st = self.stable(&resolved);
                    self.aliases.insert(resolved, final_id.clone());
                    self.stable_ids.insert(final_id.clone(), st);
                }
                self.confirmed.insert(final_id, merged);
            }
            OutboxOp::Remove { target_id } => {
                let resolved = self.resolve(&target_id);
                let final_id = server_id.unwrap_or(&resolved).to_string();
                self.confirmed.remove(&final_id);
                self.stable_ids.remove(&final_id);
                self.aliases.retain(|_, v| v != &final_id);
            }
        }
    }

    fn effective_by_title(&self) -> Vec<Row> {
        let mut rows: BTreeMap<String, (Fields, bool)> = self
            .confirmed
            .iter()
            .map(|(k, v)| (k.clone(), (v.clone(), false)))
            .collect();
        for (_, op) in &self.outbox {
            match op {
                OutboxOp::Insert { temp_id, fields } => {
                    rows.insert(self.resolve(temp_id), (fields.clone(), true));
                }
                OutboxOp::Patch { target_id, fields } => {
                    let id = self.resolve(target_id);
                    if let Some((f, p)) = rows.get_mut(&id) {
                        for (k, v) in fields {
                            f.insert(k.clone(), v.clone());
                        }
                        *p = true;
                    }
                }
                OutboxOp::Remove { target_id } => {
                    rows.remove(&self.resolve(target_id));
                }
            }
        }
        let mut out: Vec<Row> = rows
            .into_iter()
            .map(|(id, (fields, pending))| Row {
                stable_id: self.stable(&id),
                id,
                fields,
                pending,
            })
            .collect();
        out.sort_by(|a, b| {
            let av = a.fields.get("title").map(String::as_str).unwrap_or("");
            let bv = b.fields.get("title").map(String::as_str).unwrap_or("");
            av.cmp(bv).then_with(|| a.id.cmp(&b.id))
        });
        out
    }
}

#[test]
fn differential_memory_sqlite_and_oracle_agree_across_restart_rekey_and_missing_fields() {
    let tmp = tempfile::tempdir().unwrap();
    let mem_dir = Directories::default();
    let sql_dir = SqliteDirectory;
    let mut mem = Collection::open(
        mem_dir.open(Path::new("m"), 1).unwrap(),
        default_indexes(),
        None,
    )
    .unwrap();
    let mut sql = Collection::open(
        sql_dir.open(tmp.path(), 1).unwrap(),
        default_indexes(),
        None,
    )
    .unwrap();
    let mut oracle = ReferenceModel::new();

    // 1. Confirmed upserts including NUL bytes, missing indexed field ("z-missing") vs explicit "" ("a-empty").
    for (id, f) in [
        ("row-1", fields(&[("title", "b\0zero"), ("tag", "work")])),
        ("row-2", fields(&[("title", "alpha"), ("tag", "home")])),
        ("z-missing", fields(&[("tag", "only-tag")])),
        ("a-empty", fields(&[("title", ""), ("tag", "empty-title")])),
    ] {
        mem.upsert_confirmed(id, f.clone(), Durability::Strict)
            .unwrap();
        sql.upsert_confirmed(id, f.clone(), Durability::Strict)
            .unwrap();
        oracle.upsert(id, f);
    }

    // Verify O(limit) indexed window agrees 100% with effective_rows on missing-field vs "" sorting!
    let expected = oracle.effective_by_title();
    let (mw, mt) = mem.window(Some("by_title"), 0, 10).unwrap();
    let (sw, st) = sql.window(Some("by_title"), 0, 10).unwrap();
    assert_eq!(mw, expected);
    assert_eq!(sw, expected);
    assert_eq!((mt, st), (expected.len(), expected.len()));
    assert_eq!(mw[0].id, "a-empty");
    assert_eq!(mw[1].id, "z-missing");

    // 2. Dependent optimistic ops: Insert(tmp-1) then Patch(tmp-1).
    let ins = OutboxOp::Insert {
        temp_id: "tmp-1".into(),
        fields: fields(&[("title", "Draft A"), ("tag", "work")]),
    };
    let pat = OutboxOp::Patch {
        target_id: "tmp-1".into(),
        fields: fields(&[("title", "Draft B")]),
    };
    let seq1_m = mem.enqueue_outbox(ins.clone(), Durability::Strict).unwrap();
    let seq1_s = sql.enqueue_outbox(ins.clone(), Durability::Strict).unwrap();
    let seq1_o = oracle.enqueue(ins);
    assert_eq!((seq1_m, seq1_s), (seq1_o, seq1_o));

    let seq2_m = mem.enqueue_outbox(pat.clone(), Durability::Strict).unwrap();
    let seq2_s = sql.enqueue_outbox(pat.clone(), Durability::Strict).unwrap();
    let seq2_o = oracle.enqueue(pat);
    assert_eq!((seq2_m, seq2_s), (seq2_o, seq2_o));

    // Reordered confirmation (confirming Patch BEFORE predecessor Insert) MUST be refused!
    assert_eq!(
        mem.confirm_outbox(seq2_m, None, None, Durability::Strict),
        Err(CollectionError::PredecessorPending {
            op_seq: seq2_m,
            predecessor_seq: seq1_m
        })
    );
    assert_eq!(
        sql.confirm_outbox(seq2_s, None, None, Durability::Strict),
        Err(CollectionError::PredecessorPending {
            op_seq: seq2_s,
            predecessor_seq: seq1_s
        })
    );

    // Confirm Insert (tmp-1 -> srv-99); dependent Patch(tmp-1) MUST still apply "Draft B"!
    mem.confirm_outbox(seq1_m, Some("srv-99"), None, Durability::Strict)
        .unwrap();
    sql.confirm_outbox(seq1_s, Some("srv-99"), None, Durability::Strict)
        .unwrap();
    oracle.confirm(seq1_o, Some("srv-99"), None);

    let expected = oracle.effective_by_title();
    assert_eq!(mem.effective_rows(Some("by_title")).unwrap(), expected);
    assert_eq!(sql.effective_rows(Some("by_title")).unwrap(), expected);
    let srv = expected.iter().find(|r| r.id == "srv-99").unwrap();
    assert_eq!(srv.stable_id, "tmp-1");
    assert_eq!(srv.fields.get("title").map(String::as_str), Some("Draft B"));
    assert!(srv.pending);

    // 3. Restart SQLite collection: stable_id, aliases, AND monotonic next_op_seq MUST survive!
    drop(sql);
    let mut sql = Collection::open(
        sql_dir.open(tmp.path(), 1).unwrap(),
        default_indexes(),
        None,
    )
    .unwrap();
    assert_eq!(sql.effective_rows(Some("by_title")).unwrap(), expected);

    // Confirm dependent Patch(tmp-1); now outbox is empty!
    mem.confirm_outbox(seq2_m, None, None, Durability::Strict)
        .unwrap();
    sql.confirm_outbox(seq2_s, None, None, Durability::Strict)
        .unwrap();
    oracle.confirm(seq2_o, None, None);

    // Reopen SQLite with empty outbox and enqueue Remove("srv-99"): op_seq MUST be 3,
    // and confirming Remove cleans up `a/tmp-1` so tmp-1 does not dangle!
    drop(sql);
    let mut sql = Collection::open(
        sql_dir.open(tmp.path(), 1).unwrap(),
        default_indexes(),
        None,
    )
    .unwrap();
    let rm = OutboxOp::Remove {
        target_id: "srv-99".into(),
    };
    let seq3_m = mem.enqueue_outbox(rm.clone(), Durability::Strict).unwrap();
    let seq3_s = sql.enqueue_outbox(rm.clone(), Durability::Strict).unwrap();
    let seq3_o = oracle.enqueue(rm);
    assert_eq!(seq3_s, 3);
    assert_eq!((seq3_m, seq3_s), (seq3_o, seq3_o));
    mem.confirm_outbox(seq3_m, None, None, Durability::Strict)
        .unwrap();
    sql.confirm_outbox(seq3_s, None, None, Durability::Strict)
        .unwrap();
    oracle.confirm(seq3_o, None, None);
    assert_eq!(sql.resolve_id("tmp-1").unwrap(), "tmp-1");

    // 4. Ordered follower batch coalescing: delete-then-reinsert AND insert-then-delete in ONE batch!
    let changes = [
        FollowerChange::Remove { id: "row-2".into() },
        FollowerChange::Upsert {
            id: "row-2".into(),
            fields: fields(&[("title", "reborn"), ("tag", "home")]),
        },
        FollowerChange::Upsert {
            id: "row-1".into(),
            fields: fields(&[("title", "mid"), ("tag", "work")]),
        },
        FollowerChange::Upsert {
            id: "row-1".into(),
            fields: fields(&[("title", "final"), ("tag", "done")]),
        },
        FollowerChange::Upsert {
            id: "ephemeral".into(),
            fields: fields(&[("title", "gone"), ("tag", "tmp")]),
        },
        FollowerChange::Remove {
            id: "ephemeral".into(),
        },
    ];
    mem.commit_follower_batch("sync", b"cur-2", &changes, Durability::Strict)
        .unwrap();
    sql.commit_follower_batch("sync", b"cur-2", &changes, Durability::Strict)
        .unwrap();
    oracle.follower_batch("sync", b"cur-2", &changes);

    let expected = oracle.effective_by_title();
    let (mw, mt) = mem.window(Some("by_title"), 0, 10).unwrap();
    let (sw, st) = sql.window(Some("by_title"), 0, 10).unwrap();
    assert_eq!(mw, expected);
    assert_eq!(sw, expected);
    assert_eq!((mt, st), (expected.len(), expected.len()));
    assert!(mw
        .iter()
        .any(|r| r.id == "row-2" && r.fields["title"] == "reborn"));
    assert_eq!(
        sql.follower_cursor("sync").unwrap(),
        Some(b"cur-2".to_vec())
    );
}

#[test]
fn seeded_pre_commit_budget_validation_and_corrupt_record_refusal() {
    let mem_dir = Directories::default();
    let store = mem_dir.open(Path::new("corrupt"), 1).unwrap();
    let mut col = Collection::open(store, default_indexes(), Some(4)).unwrap();

    // Oversized 4,097-byte ID is refused BEFORE commit (store remains completely clean).
    let oversized_id = "x".repeat(4_097);
    assert!(matches!(
        col.enqueue_outbox(
            OutboxOp::Insert {
                temp_id: oversized_id.clone(),
                fields: fields(&[("title", "bad")]),
            },
            Durability::Strict
        ),
        Err(CollectionError::Budget(_))
    ));
    assert!(matches!(
        col.upsert_confirmed(
            &oversized_id,
            fields(&[("title", "bad")]),
            Durability::Strict
        ),
        Err(CollectionError::Budget(_))
    ));
    assert_eq!(col.effective_rows(None).unwrap().len(), 0);

    col.upsert_confirmed("ok", fields(&[("title", "good")]), Durability::Strict)
        .unwrap();

    // Inject a corrupt confirmed record directly into the underlying store.
    let mut store = col.into_store();
    let batch = Batch::new([Operation::Put(
        b"c/bad".to_vec(),
        vec![0xff, 0xff, 0xff, 0xff],
    )])
    .unwrap();
    store.commit(&batch, Durability::Strict).unwrap();
    let col = Collection::open(store, default_indexes(), None).unwrap();

    assert!(col.effective_rows(None).is_err());
    assert!(col.window(None, 0, 10).is_err());
}

#[test]
fn seeded_resident_overflow_freezes_snapshot_and_refuses_further_growth() {
    let mem_dir = Directories::default();
    let store = mem_dir.open(Path::new("bounded"), 1).unwrap();
    let mut col = Collection::open(store, default_indexes(), Some(2)).unwrap();
    col.upsert_confirmed("1", fields(&[("title", "a")]), Durability::Strict)
        .unwrap();
    col.upsert_confirmed("2", fields(&[("title", "b")]), Durability::Strict)
        .unwrap();
    assert_eq!(col.resident_state(), ResidentState::Ready { count: 2 });
    let last_good = col.resident_snapshot().to_vec();

    col.upsert_confirmed("3", fields(&[("title", "c")]), Durability::Strict)
        .unwrap();
    assert!(matches!(
        col.resident_state(),
        ResidentState::Overflowed { bound: 2, .. }
    ));
    assert_eq!(col.resident_snapshot(), last_good.as_slice());
    assert!(matches!(
        col.resident_rows(),
        Err(CollectionError::Overflowed { bound: 2, .. })
    ));
    assert!(matches!(
        col.window(None, 0, 10),
        Err(CollectionError::Overflowed { bound: 2, .. })
    ));

    // Further growth while Overflowed is REFUSED BEFORE commit!
    assert!(matches!(
        col.upsert_confirmed("4", fields(&[("title", "d")]), Durability::Strict),
        Err(CollectionError::Overflowed { bound: 2, .. })
    ));
    assert!(matches!(
        col.enqueue_outbox(
            OutboxOp::Insert {
                temp_id: "t4".into(),
                fields: fields(&[("title", "e")]),
            },
            Durability::Strict,
        ),
        Err(CollectionError::Overflowed { bound: 2, .. })
    ));
    assert!(col.store().get(b"c/4").unwrap().is_none());
}

#[test]
fn seeded_rekey_canonicalizes_storage_and_moves_stable_mappings_without_leaking() {
    let tmp = tempfile::tempdir().unwrap();
    let sql_dir = SqliteDirectory;
    let budget = exact_engine_wire::DecodeBudget::default();
    let limits = CollectionLimits {
        max_pending_ops: 64,
        max_pending_bytes: budget.max_bytes,
        max_identity_entries: 3,
    };
    let mut col = Collection::open_with_limits(
        sql_dir.open(tmp.path(), 1).unwrap(),
        default_indexes(),
        None,
        budget,
        limits,
    )
    .unwrap();

    // Confirm t -> a, rekey a -> b, then remove b.
    let s1 = col
        .enqueue_outbox(
            OutboxOp::Insert {
                temp_id: "t".into(),
                fields: fields(&[("title", "v1")]),
            },
            Durability::Strict,
        )
        .unwrap();
    col.confirm_outbox(s1, Some("a"), None, Durability::Strict)
        .unwrap();
    let s2 = col
        .enqueue_outbox(
            OutboxOp::Patch {
                target_id: "t".into(),
                fields: fields(&[("title", "v2")]),
            },
            Durability::Strict,
        )
        .unwrap();
    col.confirm_outbox(s2, Some("b"), None, Durability::Strict)
        .unwrap();
    // Confirming another row to already-aliased `a` must write canonically to `c/b` (not split `c/a`).
    let s_alias = col
        .enqueue_outbox(
            OutboxOp::Insert {
                temp_id: "t-merge".into(),
                fields: fields(&[("title", "merged")]),
            },
            Durability::Strict,
        )
        .unwrap();
    col.confirm_outbox(s_alias, Some("a"), None, Durability::Strict)
        .unwrap();
    assert!(col.store().get(b"c/a").unwrap().is_none());
    assert!(col.store().get(b"c/b").unwrap().is_some());
    assert!(col.store().get(b"s/a").unwrap().is_none());
    assert_eq!(
        col.store().get(b"s/b").unwrap().as_deref(),
        Some(b"t".as_slice())
    );

    let s3 = col
        .enqueue_outbox(
            OutboxOp::Remove {
                target_id: "b".into(),
            },
            Durability::Strict,
        )
        .unwrap();
    col.confirm_outbox(s3, None, None, Durability::Strict)
        .unwrap();

    // Now confirm u -> c -> d -> e -> f (4 stable-id transitions > limit 3 if s/* leaked),
    // verifying stale s/<src> entries are removed and reopening stays within budget.
    let s4 = col
        .enqueue_outbox(
            OutboxOp::Insert {
                temp_id: "u".into(),
                fields: fields(&[("title", "u1")]),
            },
            Durability::Strict,
        )
        .unwrap();
    col.confirm_outbox(s4, Some("c"), None, Durability::Strict)
        .unwrap();
    let s5 = col
        .enqueue_outbox(
            OutboxOp::Patch {
                target_id: "u".into(),
                fields: fields(&[("title", "u2")]),
            },
            Durability::Strict,
        )
        .unwrap();
    col.confirm_outbox(s5, Some("d"), None, Durability::Strict)
        .unwrap();
    assert!(col.store().get(b"s/c").unwrap().is_none());
    assert!(col.store().get(b"s/d").unwrap().is_some());

    drop(col);
    let reopened = Collection::open_with_limits(
        sql_dir.open(tmp.path(), 1).unwrap(),
        default_indexes(),
        None,
        budget,
        limits,
    )
    .expect("moved stable mappings must not leak or prevent reopening");
    let rows = reopened.effective_rows(None).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, "d");
    assert_eq!(rows[0].stable_id, "u");

    // Verify Remove confirmation refuses a mismatched server_id instead of deleting victim,
    // direct writes resolve retired aliases, merge destination obeys causal order, and
    // merging into an existing implicit-stable-ID row preserves its identity.
    let mem_dir = Directories::default();
    let mut c2 = Collection::open(
        mem_dir.open(Path::new("r4-checks"), 1).unwrap(),
        default_indexes(),
        None,
    )
    .unwrap();
    c2.upsert_confirmed("victim", fields(&[("title", "keep")]), Durability::Strict)
        .unwrap();
    let rem_seq = c2
        .enqueue_outbox(
            OutboxOp::Remove {
                target_id: "temp-del".into(),
            },
            Durability::Strict,
        )
        .unwrap();
    assert!(matches!(
        c2.confirm_outbox(rem_seq, Some("victim"), None, Durability::Strict),
        Err(CollectionError::CorruptRecord(_))
    ));
    assert!(c2.store().get(b"c/victim").unwrap().is_some());

    // Merge into existing implicit-stable-ID row `victim`: first queue Patch(victim) then
    // Insert(t-dup); confirming Insert(t-dup) -> victim out of order MUST refuse PredecessorPending!
    let p_seq = c2
        .enqueue_outbox(
            OutboxOp::Patch {
                target_id: "victim".into(),
                fields: fields(&[("title", "patched")]),
            },
            Durability::Strict,
        )
        .unwrap();
    let ins_seq = c2
        .enqueue_outbox(
            OutboxOp::Insert {
                temp_id: "t-dup".into(),
                fields: fields(&[("title", "merged")]),
            },
            Durability::Strict,
        )
        .unwrap();
    assert!(matches!(
        c2.confirm_outbox(ins_seq, Some("victim"), None, Durability::Strict),
        Err(CollectionError::PredecessorPending { .. })
    ));
    c2.confirm_outbox(p_seq, None, None, Durability::Strict)
        .unwrap();
    c2.confirm_outbox(ins_seq, Some("victim"), None, Durability::Strict)
        .unwrap();
    // Existing implicit stable ID "victim" must NOT be overwritten with "t-dup".
    assert!(c2.store().get(b"s/victim").unwrap().is_none());
    // Direct upsert and follower batch via retired alias `t-dup` write canonically to `c/victim`.
    c2.upsert_confirmed(
        "t-dup",
        fields(&[("title", "via-alias")]),
        Durability::Strict,
    )
    .unwrap();
    assert!(c2.store().get(b"c/t-dup").unwrap().is_none());
    c2.commit_follower_batch(
        "cur",
        b"1",
        &[FollowerChange::Upsert {
            id: "t-dup".into(),
            fields: fields(&[("title", "follower-via-alias")]),
        }],
        Durability::Strict,
    )
    .unwrap();
    assert!(c2.store().get(b"c/t-dup").unwrap().is_none());
    let eff = c2.effective_rows(None).unwrap();
    assert_eq!(eff.len(), 1);
    assert_eq!(eff[0].id, "victim");
    assert_eq!(eff[0].stable_id, "victim");
    assert_eq!(
        eff[0].fields.get("title").map(String::as_str),
        Some("follower-via-alias")
    );

    // Follower deletion MUST reclaim retired aliases and stable IDs so a tight
    // max_identity_entries=1 budget never leaks after follower-driven removals.
    let mut c3 = Collection::open_with_limits(
        mem_dir.open(Path::new("r5-follower-reclaim"), 1).unwrap(),
        default_indexes(),
        None,
        budget,
        CollectionLimits {
            max_pending_ops: 16,
            max_pending_bytes: budget.max_bytes,
            max_identity_entries: 1,
        },
    )
    .unwrap();
    let seq1 = c3
        .enqueue_outbox(
            OutboxOp::Insert {
                temp_id: "t1".into(),
                fields: fields(&[("title", "one")]),
            },
            Durability::Strict,
        )
        .unwrap();
    c3.confirm_outbox(seq1, Some("s1"), None, Durability::Strict)
        .unwrap();
    c3.commit_follower_batch(
        "fcur",
        b"1",
        &[FollowerChange::Remove { id: "s1".into() }],
        Durability::Strict,
    )
    .unwrap();
    assert!(c3.store().get(b"a/t1").unwrap().is_none());
    assert!(c3.store().get(b"s/s1").unwrap().is_none());
    let seq2 = c3
        .enqueue_outbox(
            OutboxOp::Insert {
                temp_id: "t2".into(),
                fields: fields(&[("title", "two")]),
            },
            Durability::Strict,
        )
        .unwrap();
    c3.confirm_outbox(seq2, Some("s2"), None, Durability::Strict)
        .expect("follower removal must free identity budget for subsequent confirmations");

    // When a pending canonical-ID outbox op still references `s2`, follower removal of `s2`
    // MUST retain alias `t2 -> s2` and `s/s2` so a fresh Insert(t2) cannot collide on stable_id!
    let pending_patch = c3
        .enqueue_outbox(
            OutboxOp::Patch {
                target_id: "s2".into(),
                fields: fields(&[("title", "still-pending")]),
            },
            Durability::Strict,
        )
        .unwrap();
    c3.commit_follower_batch(
        "fcur",
        b"2",
        &[FollowerChange::Remove { id: "s2".into() }],
        Durability::Strict,
    )
    .unwrap();
    assert!(
        c3.store().get(b"a/t2").unwrap().is_some(),
        "alias must remain protected while a pending op references canonical s2"
    );
    assert!(
        c3.enqueue_outbox(
            OutboxOp::Insert {
                temp_id: "t2".into(),
                fields: fields(&[("title", "dup")]),
            },
            Durability::Strict,
        )
        .is_err(),
        "reusing temp_id t2 while pending s2 retains stable_id t2 must be refused"
    );
    c3.confirm_outbox(pending_patch, None, None, Durability::Strict)
        .unwrap();
}

#[test]
fn seeded_confirm_remove_preserves_identity_while_pending_ops_reference_row() {
    let tmp = tempfile::tempdir().unwrap();
    let sql_dir = SqliteDirectory;
    let mut col = Collection::open(
        sql_dir.open(tmp.path(), 1).unwrap(),
        default_indexes(),
        None,
    )
    .unwrap();

    // 1. Insert temp_id "t2" and confirm as canonical "s2" (a/t2 -> s2, s/s2 -> t2).
    let s1 = col
        .enqueue_outbox(
            OutboxOp::Insert {
                temp_id: "t2".into(),
                fields: fields(&[("title", "initial"), ("tag", "v1")]),
            },
            Durability::Strict,
        )
        .unwrap();
    col.confirm_outbox(s1, Some("s2"), None, Durability::Strict)
        .unwrap();

    // 2. Queue Remove("s2"), recreate Insert("s2"), and Patch("t2") using the retired alias.
    let s_rm = col
        .enqueue_outbox(
            OutboxOp::Remove {
                target_id: "s2".into(),
            },
            Durability::Strict,
        )
        .unwrap();
    let s_recreate = col
        .enqueue_outbox(
            OutboxOp::Insert {
                temp_id: "s2".into(),
                fields: fields(&[("title", "recreated")]),
            },
            Durability::Strict,
        )
        .unwrap();
    let s_patch = col
        .enqueue_outbox(
            OutboxOp::Patch {
                target_id: "t2".into(),
                fields: fields(&[("tag", "patched")]),
            },
            Durability::Strict,
        )
        .unwrap();

    // 3. Confirm Remove("s2"): confirmed row c/s2 is deleted, but a/t2 and s/s2 must stay
    //    intact because later pending ops still reference s2 and its alias t2.
    col.confirm_outbox(s_rm, None, None, Durability::Strict)
        .unwrap();
    assert!(col.store().get(b"c/s2").unwrap().is_none());
    assert_eq!(
        col.store().get(b"a/t2").unwrap().as_deref(),
        Some(b"s2".as_slice())
    );
    assert_eq!(
        col.store().get(b"s/s2").unwrap().as_deref(),
        Some(b"t2".as_slice())
    );
    assert_eq!(col.resolve_id("t2").unwrap(), "s2");

    // Reopen SQLite to confirm retained identity entries survive restart.
    drop(col);
    let mut col = Collection::open(
        sql_dir.open(tmp.path(), 1).unwrap(),
        default_indexes(),
        None,
    )
    .unwrap();

    let rows = col.effective_rows(None).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, "s2");
    assert_eq!(rows[0].stable_id, "t2");
    assert_eq!(rows[0].fields["title"], "recreated");
    assert_eq!(rows[0].fields["tag"], "patched");
    assert!(rows[0].pending);

    // Reusing retired temp_id "t2" must remain refused while surviving ops exist.
    assert!(matches!(
        col.enqueue_outbox(
            OutboxOp::Insert {
                temp_id: "t2".into(),
                fields: fields(&[("title", "collision")]),
            },
            Durability::Strict,
        ),
        Err(CollectionError::CorruptRecord(_))
    ));

    // Confirming recreate and alias patch writes canonically to c/s2 without creating c/t2.
    col.confirm_outbox(s_recreate, None, None, Durability::Strict)
        .unwrap();
    col.confirm_outbox(s_patch, None, None, Durability::Strict)
        .unwrap();
    assert!(col.store().get(b"c/t2").unwrap().is_none());
    let rows = col.effective_rows(None).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, "s2");
    assert_eq!(rows[0].stable_id, "t2");
    assert_eq!(rows[0].fields["title"], "recreated");
    assert_eq!(rows[0].fields["tag"], "patched");
    assert!(!rows[0].pending);

    // Also verify Remove when the ONLY surviving pending op references the retired alias "t2".
    let s_rm2 = col
        .enqueue_outbox(
            OutboxOp::Remove {
                target_id: "t2".into(),
            },
            Durability::Strict,
        )
        .unwrap();
    let s_patch2 = col
        .enqueue_outbox(
            OutboxOp::Patch {
                target_id: "t2".into(),
                fields: fields(&[("title", "after-rm")]),
            },
            Durability::Strict,
        )
        .unwrap();
    col.confirm_outbox(s_rm2, None, None, Durability::Strict)
        .unwrap();
    assert!(col.store().get(b"a/t2").unwrap().is_some());
    assert!(col.store().get(b"s/s2").unwrap().is_some());
    col.confirm_outbox(s_patch2, None, None, Durability::Strict)
        .unwrap();
    assert!(col.store().get(b"c/t2").unwrap().is_none());
    assert!(col.store().get(b"c/s2").unwrap().is_some());

    // Once no remaining pending ops reference s2 or t2, Remove reclaims identity entries.
    let s_final_rm = col
        .enqueue_outbox(
            OutboxOp::Remove {
                target_id: "s2".into(),
            },
            Durability::Strict,
        )
        .unwrap();
    col.confirm_outbox(s_final_rm, None, None, Durability::Strict)
        .unwrap();
    assert!(col.store().get(b"a/t2").unwrap().is_none());
    assert!(col.store().get(b"s/s2").unwrap().is_none());
    col.enqueue_outbox(
        OutboxOp::Insert {
            temp_id: "t2".into(),
            fields: fields(&[("title", "reused-after-reclaim")]),
        },
        Durability::Strict,
    )
    .expect("temp_id may be reused once all references are removed");
}

#[test]
fn w10_single_field_mutation_touches_only_mutated_index_at_10_and_1000_rows() {
    let run = |n: usize| {
        let mem_dir = Directories::default();
        let store = mem_dir.open(Path::new(&format!("w10-{n}")), 1).unwrap();
        let mut col = Collection::open(store, default_indexes(), None).unwrap();
        for i in 0..n {
            col.upsert_confirmed(
                &format!("row-{i:04}"),
                fields(&[("title", &format!("Title {i}")), ("tag", "same")]),
                Durability::Strict,
            )
            .unwrap();
        }
        col.upsert_confirmed(
            "row-0000",
            fields(&[("title", "Title 0 updated"), ("tag", "same")]),
            Durability::Strict,
        )
        .unwrap()
    };
    let m10 = run(10);
    let m1000 = run(1000);
    assert_eq!(m10.index_key_writes, 2);
    assert_eq!(m1000.index_key_writes, 2);
    assert_eq!(m10.row_key_writes, 1);
    assert_eq!(m1000.row_key_writes, 1);
}
