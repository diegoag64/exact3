use super::*;

#[test]
fn single_flight_purchase_empty_list_guard_and_tvos_support_work() {
    let s = schema();
    s.validate().unwrap();
    // Explicitly verifies `tvos` support is enabled in schema (LLP 1172.008.000 §3.7).
    assert!(s.providers[0]
        .targets
        .iter()
        .any(|t| t.target == Target::Tvos && t.supported));

    let mut sess = PurchasesSession::default();
    sess.seed_catalog(vec![ProductInfo {
        id: "pro.yearly".into(),
        display_price: "$49.99".into(),
        currency_code: "USD".into(),
        kind: ProductKind::AutoRenewableSubscription,
    }]);

    // Empty product list returns immediately with zero RPC calls.
    assert!(sess.query_products(&[]).unwrap().is_empty());
    assert_eq!(sess.query_rpc_count(), 0);

    let list = sess.query_products(&["pro.yearly", "pro.yearly"]).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(sess.query_rpc_count(), 1);

    sess.begin_purchase(1, "pro.yearly").unwrap();
    let tx = sess.finish_purchase(1, "storekit-tx-100").unwrap();
    assert!(tx.acknowledged && tx.active_entitlement);
    assert_eq!(sess.active_entitlements().len(), 1);
}

#[test]
fn seeded_refuses_concurrent_purchase_unknown_product_and_post_destroy() {
    let mut sess = PurchasesSession::default();
    sess.seed_catalog(vec![ProductInfo {
        id: "pro.monthly".into(),
        display_price: "$4.99".into(),
        currency_code: "USD".into(),
        kind: ProductKind::AutoRenewableSubscription,
    }]);

    assert_eq!(
        sess.begin_purchase(1, "nonexistent"),
        Err(PurchasesError::UnknownProduct("nonexistent".into()))
    );

    sess.begin_purchase(1, "pro.monthly").unwrap();
    assert_eq!(
        sess.begin_purchase(2, "pro.monthly"),
        Err(PurchasesError::Busy)
    );

    sess.destroy();
    assert_eq!(
        sess.query_products(&["pro.monthly"]),
        Err(PurchasesError::Destroyed)
    );
}
