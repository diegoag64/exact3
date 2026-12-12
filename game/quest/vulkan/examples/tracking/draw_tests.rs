use super::*;

#[test]
fn direct_resolve_reuses_private_targets_and_renews_the_runtime_view() {
    let camera = || {
        ViewMath::frustum(
            exact_game_core::math::Pose::IDENTITY,
            [-1., 1., -1., 1.],
            0.035,
            [640, 640],
        )
        .unwrap()
    };
    let format = Format::Bgra8UnormSrgb;
    for first in [true, false] {
        let frame = multiview(
            ShaderKey([0; 32]),
            [camera(), camera()],
            &[],
            first,
            Output::Direct(format, SampleCount::Four),
        );
        let mut targets = Vec::new();
        let mut pass = None;
        for command in &frame.commands {
            match command {
                CreateTexture(h, d) => targets.push((h.index, d.samples, d.format)),
                CreateRenderPipeline(_, d) => assert_eq!(d.samples, SampleCount::Four),
                BeginRenderPass(p) => pass = Some(p),
                Present { .. } => panic!("unexpected presentation draw"),
                _ => {}
            }
        }
        let pass = pass.unwrap();
        let color = &pass.colors[0];
        let output = color.resolve.unwrap();
        assert_eq!(color.store, Store::Discard);
        assert_eq!(pass.depth.as_ref().unwrap().store, Store::Discard);
        let mut expected = vec![(output.index, SampleCount::One, format)];
        if first {
            expected.push((
                pass.depth.as_ref().unwrap().view.index,
                SampleCount::Four,
                Format::Depth32Float,
            ));
            expected.push((color.view.index, SampleCount::Four, format));
        }
        assert_eq!(targets, expected);
    }
}
