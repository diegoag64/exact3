use exact_game_clips::{
    Blending, Clip, ClipId, Fading, FrameClips, Library, Mode, Playback, Playing, Sampled, Space,
    SpaceId,
};
use exact_game_core::Curve;

fn library() -> Library {
    Library::new(
        [("a", 3), ("b", 7), ("c", 11)]
            .into_iter()
            .map(|(name, length)| Clip::build(name, length).finish().unwrap())
            .collect(),
        vec![Space::plane(
            "mix",
            &[
                ([0.0, 0.0], ClipId::of("a")),
                ([1.0, 0.0], ClipId::of("b")),
                ([0.0, 1.0], ClipId::of("c")),
            ],
            &[[0, 1, 2]],
        )],
    )
    .unwrap()
}

fn equal(captured: &FrameClips, phase: f32, named: Sampled<'_>) -> bool {
    let expected: Vec<_> = named
        .entries_fixed()
        .map(|(c, p, w)| (c.id().0, c.length(), p, w))
        .collect();
    let actual: Vec<_> = captured
        .at(phase)
        .map(|e| (e.id, e.length, e.position, e.weight))
        .collect();
    actual == expected
}

#[test]
fn frame_clocks_use_the_named_sampler_at_every_phase() {
    let library = library();
    for mode in [Mode::Once, Mode::Loop, Mode::PingPong] {
        for rate in [-262145, -65536, 0, 32769, 65536, 524288] {
            let mut playing = Playing::new(ClipId::of("a"), mode);
            playing.set_rate(rate);
            playing.seek(32768);
            let mut blend = Blending::new(SpaceId::of("mix"), [0.2, 0.3]);
            blend.set_mode(mode);
            blend.set_rate(rate);
            for _ in 0..8 {
                let a = FrameClips::read(&library, Playback::Playing(&playing));
                let b = FrameClips::read(&library, Playback::Blending(&blend));
                for phase in [0.0, 0.125, 0.5, 0.99998474, 1.0] {
                    assert!(equal(&a, phase, playing.sample(&library, phase)));
                    assert!(equal(&b, phase, blend.sample(&library, phase)));
                }
                playing.step(&library, &mut Vec::new());
                blend.step(&library, &mut Vec::new());
            }
        }
    }
}

#[test]
fn frame_fades_use_the_named_weights_inside_the_tick() {
    let library = library();
    let to = Playing::new(ClipId::of("b"), Mode::PingPong);
    for ease in [Curve::Linear, Curve::EaseInOut, Curve::Step] {
        for elapsed in [0, 1, 3, 4] {
            let fade = Fading {
                from: Playing::new(ClipId::of("a"), Mode::Loop),
                elapsed,
                ticks: 4,
                ease,
            };
            let captured = FrameClips::read(&library, Playback::Fading(&to, &fade));
            for phase in [0.0, 0.25, 0.5, 1.0] {
                assert!(equal(&captured, phase, fade.sample(&library, &to, phase)));
            }
        }
    }
}

#[test]
fn completed_and_paused_runs_stop_requesting_phases() {
    let library = library();
    let mut playing = Playing::new(ClipId::of("a"), Mode::Once);
    assert!(FrameClips::read(&library, Playback::Playing(&playing)).moving());
    for _ in 0..3 {
        playing.step(&library, &mut Vec::new());
    }
    assert!(!FrameClips::read(&library, Playback::Playing(&playing)).moving());
    playing.set_rate(-65536);
    assert!(FrameClips::read(&library, Playback::Playing(&playing)).moving());
    playing.set_rate(0);
    assert!(!FrameClips::read(&library, Playback::Playing(&playing)).moving());
    let mut blend = Blending::new(SpaceId::of("mix"), [0.2, 0.3]);
    blend.set_rate(0);
    assert!(!FrameClips::read(&library, Playback::Blending(&blend)).moving());
}

#[test]
#[cfg(debug_assertions)]
fn seeded_tick_positions_and_fade_weights_are_refused() {
    let library = library();
    let playing = Playing::new(ClipId::of("a"), Mode::Loop);
    let captured = FrameClips::read(&library, Playback::Playing(&playing));
    assert!(!equal(&captured, 0.0, playing.sample(&library, 0.5)));
    let mut stopped = playing;
    stopped.set_rate(0);
    let fade = Fading {
        from: stopped,
        elapsed: 1,
        ticks: 4,
        ease: Curve::Linear,
    };
    let mut to = Playing::new(ClipId::of("b"), Mode::Loop);
    to.set_rate(0);
    let captured = FrameClips::read(&library, Playback::Fading(&to, &fade));
    assert!(!equal(&captured, 0.0, fade.sample(&library, &to, 0.5)));
}
