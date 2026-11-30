use crate::*;
use exact_grants::Origin;
use exact_module_door::lease::HostCoordinatorRegistry;
use exact_module_door::{Binding, CallOrigin, ModuleDoor, PermissionState, SessionGrants};
use exact_module_doubles::{L1SessionHost, ReducerInput};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn durable_background_sync_and_transfers_survive_crash_relaunch_without_reemission() {
    schema().validate().unwrap();
    let mut grants = SessionGrants::default();
    grants.allow_capability("background.sync");
    grants.allow_capability("background.transfer");
    grants.allow_url_origin("net.fetch", Origin::new("https", "uploads.example", 443));

    let mut door = ModuleDoor::new(1, 1, Target::Ios, vec![schema()], grants, false).unwrap();
    door.bind_package(
        PACKAGE_ID,
        "default",
        Binding::Double,
        BTreeSet::from(["sync".into(), "transfer".into()]),
        true,
        PermissionState::Granted,
    )
    .unwrap();
    let mut coords = HostCoordinatorRegistry::default();
    let mut host = L1SessionHost::new(PACKAGE_ID, "default", Binding::Double, BackgroundReducer);

    // Register sync + unregisterSync.
    host.call(
        &mut door,
        &mut coords,
        "registerSync",
        BTreeMap::from([
            ("taskId".into(), json!("nightly-backup")),
            ("minIntervalMs".into(), json!(60_000)),
            ("unmetered".into(), json!(true)),
        ]),
        1,
        CallOrigin::App,
        false,
        true,
        None,
    )
    .unwrap();
    assert_eq!(
        registered_sync_ids(&host.state.durable).get("nightly-backup"),
        Some(&60_000)
    );

    // Enqueue durable transfer.
    let (ctx, _) = host
        .call(
            &mut door,
            &mut coords,
            "enqueueTransfer",
            BTreeMap::from([
                ("transferId".into(), json!("up-42")),
                ("url".into(), json!("https://uploads.example/blob/42")),
            ]),
            1,
            CallOrigin::App,
            false,
            true,
            None,
        )
        .unwrap();
    assert_eq!(host.durable_emitted.len(), 1);
    host.apply_input(
        &mut door,
        &mut coords,
        ReducerInput::DurableResult {
            durable_op_id: ctx.request_id,
            idempotency_key: "transfer:up-42".into(),
            ok: true,
            payload: json!({"bytesTransferred": 4096}),
        },
    )
    .unwrap();

    // Crash and relaunch: durable sync task and transfer receipt survive!
    host.crash_and_relaunch();
    assert!(registered_sync_ids(&host.state.durable).contains_key("nightly-backup"));
    assert_eq!(
        host.state.durable["completedTransfers"]["transfer:up-42"]["bytesTransferred"],
        json!(4096)
    );

    // Replay same transferId after crash -> idempotent, zero duplicate DurableIntent emission!
    let (_ctx2, _) = host
        .call(
            &mut door,
            &mut coords,
            "enqueueTransfer",
            BTreeMap::from([
                ("transferId".into(), json!("up-42")),
                ("url".into(), json!("https://uploads.example/blob/42")),
            ]),
            1,
            CallOrigin::App,
            false,
            true,
            None,
        )
        .unwrap();
    assert_eq!(host.durable_emitted.len(), 1);
}

#[test]
fn seeded_redirect_hop_outside_net_fetch_grant_is_refused() {
    let mut grants = SessionGrants::default();
    grants.allow_url_origin("net.fetch", Origin::new("https", "api.example", 443));
    grants.allow_url_origin("net.fetch", Origin::new("https", "cdn.example", 443));

    assert!(validate_redirect_chain(
        &grants,
        &["https://api.example/file", "https://cdn.example/blob"]
    )
    .is_ok());

    // Seeded redirect attack: hop 1 escapes to ungranted origin -> refused!
    let err = validate_redirect_chain(
        &grants,
        &["https://api.example/file", "https://attacker.example/steal"],
    )
    .unwrap_err();
    assert!(
        matches!(err, BackgroundError::RedirectGrantDenied { hop: 1, .. }),
        "{err:?}"
    );
}
