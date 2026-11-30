use super::*;

#[test]
fn tvos_enabled_rate_curve_eviction_and_safe_unicode_slicing_work() {
    let s = schema();
    s.validate().unwrap();
    assert!(s.providers[0]
        .targets
        .iter()
        .any(|t| t.target == Target::Tvos && t.supported));

    assert!((w3c_rate_to_apple_rate(1.0).unwrap() - 0.5).abs() < 0.001);
    assert_eq!(safe_word_slice("héllo 🌍 world", 6, 1), "🌍");
    assert_eq!(safe_word_slice("short", 99, 10), "");

    let mut synth = SpeechSynthesisSession::default();
    let u1 = synth
        .speak("Hello", 1.0, Some("com.google.android.tts".into()))
        .unwrap();
    let u2 = synth.speak("World", 1.5, None).unwrap();
    assert_eq!(synth.active_count(), 2);
    assert!(synth.on_did_finish(u1));
    assert_eq!(synth.active_count(), 1);
    synth.destroy();
    assert_eq!(synth.active_count(), 0);
    assert_eq!(synth.cancelled_events(), &[u2]);
}

#[test]
fn seeded_refuses_empty_text_bad_rate_and_post_destroy() {
    let mut synth = SpeechSynthesisSession::default();
    assert_eq!(
        synth.speak("   ", 1.0, None),
        Err(SpeechSynthesisError::EmptyText)
    );
    assert_eq!(
        synth.speak("hi", 99.0, None),
        Err(SpeechSynthesisError::InvalidRate)
    );
    synth.destroy();
    assert_eq!(
        synth.speak("hi", 1.0, None),
        Err(SpeechSynthesisError::Destroyed)
    );
}
