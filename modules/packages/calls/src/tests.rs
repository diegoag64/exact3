use super::*;

#[test]
fn native_call_authority_mute_endpoint_switch_and_destroy_cleanup_work() {
    schema().validate().unwrap();
    let mut calls = CallsSession::default();
    calls
        .on_os_incoming_reported("call-1", "+15550100")
        .unwrap();
    calls
        .on_os_state_confirmed("call-1", NativeCallState::Active)
        .unwrap();
    calls.set_call_muted("call-1", true).unwrap();
    calls
        .set_audio_endpoint("call-1", AudioEndpoint::Speaker)
        .unwrap();
    let rec = calls.get("call-1").unwrap();
    assert!(rec.muted && rec.audio_endpoint == AudioEndpoint::Speaker);

    calls.destroy();
    assert_eq!(calls.active_calls(), 0);
    assert_eq!(calls.ended_on_destroy(), &["call-1".to_string()]);
}

#[test]
fn seeded_refuses_unknown_call_and_post_destroy_operations() {
    let mut calls = CallsSession::default();
    assert_eq!(
        calls.set_call_muted("ghost", true),
        Err(CallsError::UnknownCall("ghost".into()))
    );
    calls.destroy();
    assert_eq!(
        calls.on_os_incoming_reported("c2", "h"),
        Err(CallsError::Destroyed)
    );
}
