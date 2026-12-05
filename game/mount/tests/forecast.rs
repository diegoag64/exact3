use exact_game_mount::{Forecast, FrameExecutor, FrameHost, NoticeWake, Wait};
use exact_gpu_device::{
    Command, Device, Format, Frame, Handle, Kind, PresentTarget, Presentation, Recorder, ReplyBody,
    SampleCount, Size, SubmissionId, SurfaceId, TextureDesc, TextureUsage,
};

#[test]
fn a_command_only_refusal_is_due_without_a_display_update() {
    let mut forecast = Forecast::new(1_000_000.try_into().unwrap()).unwrap();
    let mut recorder = Recorder::new(7, Default::default());
    let wake = NoticeWake::default();
    wake.bind();
    let id = SubmissionId(1);
    recorder.submit(
        id,
        &Frame {
            commands: vec![Command::Destroy(Kind::Buffer, Handle::new(0, 7))],
            bytes: vec![],
        },
    );
    let deadline = forecast.poll_by(&recorder).expect("refusal must be due");
    assert!(deadline <= forecast.now().0);
    assert!(matches!(
        forecast.wait(&wake, Some(deadline), 0).unwrap(),
        Wait::Deadline
    ));
    let [reply] = recorder
        .poll()
        .try_into()
        .unwrap_or_else(|replies| panic!("one refusal expected, got {replies:?}"));
    assert_eq!(reply.submission, id);
    assert!(matches!(reply.body, ReplyBody::Refused(_)));
    assert!(recorder.frames().is_empty());
    assert_eq!(forecast.poll_by(&recorder), None);
}

#[test]
fn a_recorded_picture_is_skipped_when_hidden_and_not_reported_when_shown() {
    let mut forecast = Forecast::new(1_000_000.try_into().unwrap()).unwrap();
    let mut recorder = Recorder::new(7, Default::default());
    let surface = forecast.attach(&mut recorder, &(), [1, 1]).unwrap();
    let earlier = SurfaceId(surface.0 + 1);
    recorder.attach(earlier);
    let texture = Handle::new(0, 7);
    recorder.submit(
        SubmissionId(1),
        &Frame {
            commands: vec![Command::CreateTexture(
                texture,
                TextureDesc {
                    size: Size {
                        width: 1,
                        height: 1,
                    },
                    format: Format::Rgba8Unorm,
                    usage: TextureUsage::RENDER_ATTACHMENT,
                    samples: SampleCount::One,
                    layers: 0,
                },
            )],
            bytes: vec![],
        },
    );
    let frame = Frame {
        commands: [earlier, earlier, surface]
            .map(|surface| Command::Present {
                target: PresentTarget::Surface { surface, texture },
            })
            .to_vec(),
        bytes: vec![],
    };
    assert_eq!(recorder.poll()[0].body, ReplyBody::Committed);
    for (submission, shown, expected) in [
        (2, false, Presentation::PresentSkipped),
        (3, true, Presentation::NotReported),
    ] {
        forecast.visible(&mut recorder, shown).unwrap();
        let id = SubmissionId(submission);
        recorder.submit(id, &frame);
        let replies = recorder.poll();
        assert!(replies
            .iter()
            .all(|r| r.submission == id && r.generation == 7));
        let mut bodies = vec![ReplyBody::Committed, ReplyBody::Presentation(expected)];
        #[cfg(not(target_arch = "wasm32"))]
        if !shown {
            bodies.extend([earlier, surface].map(|surface| ReplyBody::PresentSkipped { surface }));
        }
        assert_eq!(
            replies.into_iter().map(|r| r.body).collect::<Vec<_>>(),
            bodies
        );
    }
}
