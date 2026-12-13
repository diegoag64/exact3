use super::*;

#[cfg(exact_canvas_images)]
#[test]
fn native_button_caption_keeps_the_symbol_and_title_fonts_separate() {
    let plan = compile(
        r#"
component App:
  state show = true
  action toggle:
    show = !show
  view:
    main:
      button press=toggle buttonStyle="filled" testId="trail":
        image (show ? "symbol:sf/map.fill" : "symbol:close") font-size=24 font-weight=700 testId="mark"
        text "Trail" font-size=14 font-weight=400 testId="title"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.set_native_button_sizing(true);
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let node = node_id(&mut engine, "trail");
    for turn in 0..3 {
        if turn != 0 {
            engine.post(exact_engine_api::Event::Press { node });
            assert_eq!(engine.run(), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
        }
        for (id, size, weight) in [("title", 14., 400), ("mark", 24., 700)] {
            let child = node_id(&mut engine, id);
            assert_eq!(
                scene.row::<exact_scene::Font>(child).map(|(f, _)| f.size),
                Some(size),
                "{id}"
            );
            assert_eq!(
                scene
                    .row::<exact_scene::TextStyle>(child)
                    .map(|(s, _)| s.weight),
                Some(weight),
                "{id}"
            );
        }
    }
}

#[test]
fn symbol_tint_belongs_to_the_native_button_face() {
    let plan = compile(
        r##"
component App:
  state show = true
  action toggle:
    show = !show
  view:
    main:
      button press=toggle aria-label="Toggle" testId="trail":
        image "symbol:sf/map.fill" -exact-tint-color=(show ? "light-dark(#ff0055, #00ff55)" : "#123456") testId="mark"
      button press=toggle aria-label="Close" color="light-dark(#aa0099, #004466)":
        image "symbol:close" testId="automatic"
      button press=toggle aria-label="Back":
        image "symbol:close" -exact-tint-color="currentcolor" testId="current"
      button press=toggle aria-label="Cancel" color="light-dark(#aa0099, #004466)":
        image "symbol:close" -exact-tint-color="currentcolor" testId="inherited"
      button press=toggle appearance="none" aria-label="Dismiss":
        image "symbol:close" color="#123456" -exact-tint-color="blue" testId="custom"
      image "symbol:close" color="#123456" -exact-tint-color="blue" testId="single"
"##,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.set_native_button_sizing(true);
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let node = node_id(&mut engine, "trail");
    for turn in 0..3 {
        if turn != 0 {
            engine.post(exact_engine_api::Event::Press { node });
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        sync_snapshot(&mut engine, &mut scene);
        let plain = Some([0x123456ff; 2]);
        let mark = if turn != 1 {
            Some([0xff0055ff, 0x00ff55ff])
        } else {
            plain
        };
        let (images, _) = engine.image_and_vector_rows().unwrap();
        for (id, tint) in [
            ("mark", mark),
            ("automatic", None),
            ("current", None),
            ("inherited", Some([0xaa0099ff, 0x004466ff])),
            ("single", plain),
            ("custom", plain),
        ] {
            let child = node_id(&mut engine, id);
            let image = images.iter().find(|i| i.node == child).unwrap();
            assert_eq!(image.tint, tint, "{id}");
            #[cfg(exact_canvas_images)]
            assert_eq!(
                scene
                    .row::<exact_scene::ImageStyle>(child)
                    .map(|(s, _)| (s.tint, [s.light, s.dark])),
                tint.map(|t| (1, t)),
                "{id}"
            );
        }
    }
}

#[test]
fn a_native_button_owns_its_only_conditional_region() {
    let plan = compile(
        r#"component App:
  state visible = true
  action toggle:
    visible = !visible
  view:
    row:
      button press=toggle testId="park":
        if visible:
          image "symbol:star-fill" testId="star"
        text "Park" font-size=14 testId="title"
      text "Next" testId="next"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.set_native_button_sizing(true);
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let node = node_id(&mut engine, "park");
    let generation = scene.item(node).unwrap().node.generation;
    let title = node_id(&mut engine, "title");
    let plain = node_frame(&mut engine, &scene, "park").2;
    for _ in 0..2 {
        let star = node_id(&mut engine, "star");
        let item = scene.item(node).unwrap();
        assert_eq!(item.node.generation, generation);
        assert_eq!(&item.children[..], &[star, title]);
        assert_eq!(node_frame(&mut engine, &scene, "star").2, 0.);
        let report = exact_image_api::ImageSize {
            session: scene.header.session,
            revision: scene.header.revision,
            node: star,
            generation: scene.item(star).unwrap().node.generation,
            source: "star.fill".into(),
            width: 112.,
            height: 40.,
        };
        assert_eq!(engine.image_sizes(&[report.clone()]), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_frame(&mut engine, &scene, "next").0, 112.);
        for hidden in [true, false] {
            assert_eq!(
                engine.post(exact_engine_api::Event::Press { node }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(node_id(&mut engine, "park"), node);
            assert_eq!(node_frame(&mut engine, &scene, "next").0, plain);
            if hidden {
                assert_eq!(&scene.item(node).unwrap().children[..], &[title]);
                assert!(scene.item(star).is_none());
            }
            assert_eq!(engine.image_sizes(&[report.clone()]), Verdict::Dropped);
        }
    }
}
