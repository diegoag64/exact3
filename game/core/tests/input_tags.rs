use exact_game_core::*;
#[test]
fn input_tags_keep_the_released_wire_contract() {
    let events = [
        InputKind::Pressed("jump".into()),
        InputKind::Released("jump".into()),
        InputKind::Axis("move".into(), [0.0, 1.0]),
        InputKind::Pointer(Pointer {
            position: [0, 0],
            view_size: [64, 64],
            view: 0,
            phase: PointerPhase::Down,
            ray: None,
        }),
        InputKind::Arguments(vec![1]),
    ];
    for (tag, event) in events.iter().enumerate() {
        let bytes = data::encode(event);
        assert_eq!(&bytes[..4], &(tag as u32).to_le_bytes());
        assert_eq!(data::decode::<InputKind>(&bytes).unwrap(), *event);
    }
}
