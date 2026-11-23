use exact_gpu_device::*;
#[test]
fn recorder_replies_identify_committed_and_refused_submissions() {
    let mut device = Recorder::new(4, Capabilities::default());
    let frame = Frame {
        commands: vec![],
        bytes: vec![],
    };
    device.submit(SubmissionId(19), &frame);
    device.submit(
        SubmissionId(3),
        &Frame {
            commands: vec![Command::EndRenderPass],
            bytes: vec![],
        },
    );
    device.submit(SubmissionId(8), &frame);
    let replies = device.poll();
    assert_eq!(
        replies
            .iter()
            .map(|r| (r.submission, r.generation))
            .collect::<Vec<_>>(),
        [
            (SubmissionId(19), 4),
            (SubmissionId(3), 4),
            (SubmissionId(8), 4)
        ]
    );
    assert!(matches!(replies[0].body, ReplyBody::Committed));
    assert!(matches!(
        replies[1].body,
        ReplyBody::Refused(Refusal {
            command_index: 0u32,
            ..
        })
    ));
    assert!(matches!(replies[2].body, ReplyBody::Committed));
    assert!(device.poll().is_empty());
}
