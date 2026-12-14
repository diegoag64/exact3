use exact_gpu_device::*;

#[test]
fn only_a_fresh_private_attachment_can_leave_the_resource_table() {
    let mut table = ResourceTable::new(1, Capabilities::default());
    let texture = Handle::new(4, 1);
    let view = Handle::new(5, 1);
    let mut frame = Frame {
        bytes: vec![],
        commands: vec![
            Command::CreateTexture(
                texture,
                TextureDesc {
                    size: Size {
                        width: 2,
                        height: 2,
                    },
                    format: Format::Rgba8UnormSrgb,
                    layers: 0,
                    samples: SampleCount::One,
                    usage: TextureUsage::RENDER_ATTACHMENT,
                },
            ),
            Command::CreateTextureView(view, texture),
        ],
    };
    for _ in 0..3 {
        let mut delta = validate(&frame, &table).unwrap();
        assert!(delta.take_frame_attachment(Handle::new(5, 2)).is_err());
        assert_eq!(delta.take_frame_attachment(view).unwrap().0, texture);
        assert!(delta.take_frame_attachment(view).is_err());
        table.commit(delta);
    }
    frame
        .commands
        .push(Command::CreateTextureView(Handle::new(6, 1), texture));
    assert!(
        validate(&frame, &table)
            .unwrap()
            .take_frame_attachment(view)
            .is_err()
    );
    frame.commands.pop();
    if let Command::CreateTexture(_, d) = &mut frame.commands[0] {
        d.usage = d.usage | TextureUsage::TEXTURE_BINDING;
    }
    assert!(
        validate(&frame, &table)
            .unwrap()
            .take_frame_attachment(view)
            .is_err()
    );
    let delta = validate(&frame, &table).unwrap();
    table.commit(delta);
    assert!(validate(&frame, &table).is_err());
}
