use super::*;

#[test]
fn push_transcript_stream_bounded_audio_ring_and_destroy_work() {
    schema().validate().unwrap();
    let mut rec = SpeechRecognitionSession::new(2, 16);
    rec.start_task(1, RecognitionSource::AudioTrackPipe, "en-US", Some(33))
        .unwrap();
    rec.push_audio_frame(vec![1, 2]).unwrap();
    rec.push_audio_frame(vec![3, 4]).unwrap();
    rec.push_audio_frame(vec![5, 6]).unwrap();
    assert_eq!(rec.buffered_frames(), 2);

    rec.emit_transcript("hello", false, "en-US").unwrap();
    rec.emit_transcript("hello world", true, "en-US").unwrap();
    let segs = rec.drain_transcripts();
    assert_eq!(segs.len(), 2);
    assert!(segs[1].is_final);

    rec.destroy();
    assert_eq!(rec.active_task_count(), 0);
    assert_eq!(rec.buffered_frames(), 0);
}

#[test]
fn seeded_refuses_android_pipe_below_api_33_concurrent_task_and_post_destroy() {
    let mut rec = SpeechRecognitionSession::new(4, 16);
    assert_eq!(
        rec.start_task(1, RecognitionSource::AudioTrackPipe, "en-US", Some(31)),
        Err(SpeechRecognitionError::AndroidPipeRequiresApi33(31))
    );
    rec.start_task(1, RecognitionSource::Microphone, "en-US", None)
        .unwrap();
    assert_eq!(
        rec.start_task(2, RecognitionSource::Microphone, "en-US", None),
        Err(SpeechRecognitionError::AlreadyListening)
    );
    rec.destroy();
    assert_eq!(
        rec.emit_transcript("late", true, "en-US"),
        Err(SpeechRecognitionError::Destroyed)
    );
}
