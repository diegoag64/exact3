use super::*;

fn remount(bytes: &[u8], fault: Option<interim::RestoreFault>) -> Host {
    Host::mount_with(
        |args, kept, now| interim::construct(args, kept, now, fault),
        "{}",
        Some(bytes),
        Format::Rgba8Unorm,
        WallTime(0),
    )
    .unwrap()
}

fn key() -> E {
    E::Key {
        code: 32,
        down: true,
    }
}

row!(
    pending_posts_survive_a_zero_tick_interrupt_and_remount,
    seeded_mount_drops_pending_posts,
    "pending posts",
    |bad| {
        let mut h = Host::new();
        h.post(3, "set 9").unwrap();
        h.post(1, "set 2").unwrap();
        h.post(3, "set 11").unwrap();
        assert_eq!(h.frame(clock(0, 0, P)).unwrap().0.inputs.admitted, 0);
        h.world().state(Event::Interrupt, WallTime(0)).unwrap();
        let kept = h.world().save(WallTime(0)).unwrap();
        let mut loaded = Host::mount("{}", (!bad).then_some(&kept), Format::Rgba8Unorm).unwrap();
        loaded.frame(clock(0, 0, P)).unwrap();
        loaded.frame(clock(P, P, P)).unwrap();
        assert_eq!(text(&mut loaded), value(11), "pending posts");
    }
);

row!(
    save_releases_applied_and_waiting_device_holds,
    seeded_press_restored_after_save,
    "physical hold",
    |bad| {
        for deferred in [false, true] {
            let mut h = Host::mount(r#"{"start":4}"#, None, Format::Rgba8Unorm).unwrap();
            h.frame(clock(0, 0, P)).unwrap();
            h.event(0, key());
            if !deferred {
                h.frame(clock(P, P, P)).unwrap();
            }
            let kept = h.world().save(WallTime(0)).unwrap();
            let mut loaded = remount(&kept, bad.then_some(interim::RestoreFault::Held));
            loaded.frame(clock(P, P, P)).unwrap();
            for drive in [&mut h, &mut loaded] {
                drive.frame(clock(2 * P, 2 * P, P)).unwrap();
                assert_eq!(
                    text(drive),
                    value(if deferred { 4 } else { 5 }),
                    "physical hold"
                );
                drive.event(2 * P, key());
                drive.frame(clock(3 * P, 3 * P, P)).unwrap();
                assert_eq!(text(drive), value(if deferred { 5 } else { 6 }));
            }
        }
    }
);

fn blank() -> Frame {
    Frame {
        commands: vec![],
        bytes: vec![],
    }
}
row!(
    interrupt_after_take_allows_submit_then_stops_the_next_update,
    seeded_interrupt_discards_taken_frame,
    "submit before interrupt",
    |bad| {
        let mut h = Host::new();
        if bad {
            h.fault = Some(Fault::DiscardOnNotice);
        }
        let clock = clock(0, 0, P);
        let taken = h
            .update(clock, |pending| {
                pending.push(Notice::Interrupt(true, WallTime(1)))
            })
            .unwrap()
            .unwrap();
        assert!(taken.0.picture.is_some());
        assert_eq!(h.serial, 1, "submit before interrupt");
        assert!(
            !h.interrupted
                && matches!(h.pending.as_slice(), [Notice::Interrupt(true, WallTime(1))])
        );
        assert!(h
            .update(clock, |_| panic!("asked for a background frame"))
            .unwrap()
            .is_none());
        h.pending.push(Notice::Interrupt(false, WallTime(3)));
        assert!(h
            .update(clock, |_| {})
            .unwrap()
            .unwrap()
            .0
            .picture
            .is_some());
        assert_eq!(h.serial, 2);
    }
);

row!(
    resize_after_take_pins_the_old_picture_until_the_next_update,
    seeded_resize_discards_taken_frame,
    "submit before resize",
    |bad| {
        let mut h = Host::new();
        if bad {
            h.fault = Some(Fault::DiscardOnNotice);
        }
        let resized = ViewFacts {
            scale: 3.,
            ..facts()
        };
        let (first, old) = h
            .update(clock(0, 0, P), |pending| {
                pending.push(Notice::Size(resized))
            })
            .unwrap()
            .unwrap();
        assert_eq!(h.serial, 1, "submit before resize");
        assert!(matches!(h.pending.as_slice(), [Notice::Size(facts)] if *facts == resized));
        let (second, new) = h.frame(clock(P, P, P)).unwrap();
        for ((answer, frame), width) in [((first, old), 128), ((second, new), 192)] {
            assert!(frame.commands.iter().any(|cmd| matches!(cmd, Command::CreateTexture(h,d) if Some(*h)==answer.picture && d.size.width == width)));
            assert!(matches!(
                frame.commands.last(),
                Some(Command::Present { .. })
            ));
        }
        assert_ne!(first.picture, second.picture);
        assert_eq!(h.serial, 2);
    }
);

row!(
    two_uploads_are_submitted_before_the_first_picture,
    seeded_upload_missing,
    "upload submitted",
    |bad| {
        let mut h = Host::mount(r#"{"uploads":2}"#, None, Format::Rgba8Unorm).unwrap();
        for serial in 1..=2 {
            if bad {
                h.fault = Some(Fault::SkipUpload);
            }
            let (a, f) = h.frame(clock(0, 0, P)).unwrap();
            assert!(
                a.picture.is_none() && a.next == Next::Frame && h.serial == serial,
                "upload submitted"
            );
            let writes: Vec<_> = f
                .commands
                .iter()
                .filter_map(|cmd| match cmd {
                    Command::WriteTexture(_, rect, range, ..) => {
                        Some((rect.y, rect.height, range.length))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(
                writes,
                [(4 * (serial as u32 - 1), 4, 128)],
                "tile rows uploaded"
            );
            assert_eq!(f.bytes.len(), 128);
            assert!(!f
                .commands
                .iter()
                .any(|c| matches!(c, Command::Present { .. })));
        }
        assert!(h.frame(clock(P, P, P)).unwrap().0.picture.is_some());
        assert_eq!(h.serial, 3);
    }
);

row!(
    hide_preserves_controller_connection_changes,
    seeded_connection_dropped,
    "pending connection",
    |bad| {
        let mut h = Host::new();
        h.frame(clock(0, 0, P)).unwrap();
        if !bad {
            h.event(0, E::Join(4));
        }
        h.world().state(Event::Hide, WallTime(1)).unwrap();
        h.world().state(Event::Show, WallTime(2)).unwrap();
        let button = Input::Device {
            at: HostTime(3),
            event: E::PadButton { pad: 4, button: 7 },
        };
        h.admit(button).expect("pending connection");
        h.frame(clock(0, 0, P)).unwrap();
        h.frame(clock(P, P, P)).unwrap();
        assert_eq!(text(&mut h), value(7));
        h.event(P, E::Leave(4));
        h.world().state(Event::Hide, WallTime(4)).unwrap();
        h.event(P, E::Join(5));
        h.world().state(Event::Show, WallTime(5)).unwrap();
        h.event(P, E::PadButton { pad: 5, button: 9 });
        h.frame(clock(P, P, P)).unwrap();
        h.frame(clock(2 * P, 2 * P, P)).unwrap();
        assert_eq!(text(&mut h), value(9));
    }
);

row!(
    rest_waits_for_a_tick_to_record_sleep,
    seeded_resume_uses_display_clock,
    "pending duration",
    |bad| {
        let mut w = interim::Interim::new(r#"{"start":0}"#).unwrap();
        w.shaders(Format::Rgba8Unorm, 1, &mut |_| Ok(())).unwrap();
        w.view(facts()).unwrap();
        w.tape = Some(vec![]);
        w.frame(clock(0, 0, P), &mut blank()).unwrap();
        w.state(Event::Interrupt, WallTime(8)).unwrap();
        w.state(
            Event::Restore,
            WallTime(if bad { 8 } else { 86_400_000_000_008 }),
        )
        .unwrap();
        assert_ne!(
            w.frame(clock(0, 0, P), &mut blank()).unwrap().next,
            Next::Rest,
            "pending duration"
        );
        assert_eq!(
            w.frame(clock(P, P, P), &mut blank()).unwrap().next,
            Next::Rest
        );
        assert_eq!(
            w.tape.as_ref().unwrap()[0].away,
            Some(86_400_000_000_000),
            "pending duration"
        );
    }
);

#[test]
fn nonintegral_periods_use_the_simulation_rate() {
    for hz in [60u64, 90, 120] {
        for k in 1..=4u8 {
            for boundary in 1..=u64::from(k) + 1 {
                let edge = boundary * 1_000_000_000 / hz;
                for age in edge - 1..=edge + 2 {
                    let left = (1..=k).rev().find(|i| {
                        u128::from(age) * u128::from(hz) < u128::from(k - i + 1) * 1_000_000_000
                    });
                    let p = place(
                        HostTime(age),
                        u32::try_from(hz).unwrap().try_into().unwrap(),
                        k,
                        HostTime(0),
                    )
                    .unwrap();
                    assert_eq!(
                        (p.offset, p.clamped),
                        (left.unwrap_or(1), left.is_none()),
                        "fractional period at {hz} Hz, {age} ns"
                    );
                }
            }
        }
    }
}

#[test]
fn subpixel_and_oversize_sides_follow_the_session() {
    for (width, expected) in [
        (0.25, None),
        (0.5, Some(1)),
        (8192.49, Some(8192)),
        (8192.5, None),
    ] {
        let facts = ViewFacts {
            points: [width, 1.],
            scale: 1.,
            ..facts()
        };
        assert_eq!(facts.pixels().ok().map(|p| p[0]), expected);
    }
}

// The world message protocol's vectors, copied from the decoder's own tests in
// runner/src/runner/world_origin.rs (`a_mark_reads_as_its_origin_and_never_as_the_apps`):
// a case added there is added here.
#[test]
fn marks_match_the_runner_vectors() {
    for (input, expected) in [
        ("\u{1}origin:tool\u{1}buzz", Some((Origin::Tool, "buzz"))),
        ("\u{1}origin:wake\u{1}", Some((Origin::Wake, ""))),
        ("\u{1}origin:app\u{1}x", Some((Origin::Device, "x"))),
        ("\u{1}origin:root\u{1}x", Some((Origin::Device, "x"))),
        ("buzz", None),
        ("\u{1}origin:tool", None),
    ] {
        assert_eq!(
            Origin::read(input),
            expected.unwrap_or((Origin::App, input))
        );
    }
}

#[test]
fn refused_second_tick_reports_only_the_committed_first_batch() {
    let mut q = InputQueue::<u8>::default();
    for (at, event) in [(19, 2), (0, 1), (30, 3)] {
        q.admit(Input::Device {
            at: HostTime(at),
            event,
        })
        .unwrap();
    }
    let mut ran = vec![];
    let failed = q
        .run(
            HostTime(30),
            100_000_000.try_into().unwrap(),
            3,
            |tick, _| {
                if tick == 2 {
                    return Err(Refusal("fixture tick refused".into()));
                }
                ran.push(tick);
                Ok(())
            },
        )
        .unwrap_err();
    assert_eq!(ran, [1]);
    assert_eq!(
        failed.inputs,
        Counts {
            admitted: 1,
            clamped: 1
        },
        "failed tick counted"
    );
    assert!(q.snapshot().is_err());
    assert!(q
        .admit(Input::Focus {
            at: HostTime(0),
            focused: true
        })
        .is_err());
    assert!(q
        .run(HostTime(30), 1.try_into().unwrap(), 1, |_, _| panic!(
            "terminal tick retried"
        ))
        .is_err());
}

#[test]
fn first_poll_delivers_valid_value_with_oversize_label_refusal() {
    let mut world = interim::Interim::new(r#"{"start":0}"#).unwrap();
    world
        .shaders(Format::Rgba8Unorm, 7, &mut |_| Ok(()))
        .unwrap();
    world.view(facts()).unwrap();
    world.label = Some("ø".repeat(2049));
    assert_eq!(
        world.frame(clock(0, 0, P), &mut blank()).unwrap().next,
        Next::Rest
    );
    let mut out = String::new();
    let answer = world.record(&mut out).unwrap();
    assert!(answer.refused[0].0.contains("label"));
    assert_eq!(answer.sequence, Some(1), "accepted snapshot");
    assert_eq!(out, value(0));
    world.label = Some("x\"\n".into());
    assert_eq!(world.record(&mut out).unwrap().sequence, Some(2));
    assert!(out.ends_with(r#","label":"x\"\u000a"}"#));
    let retained = out.clone();
    world.label = Some("ø".repeat(2049));
    let answer = world.record(&mut out).unwrap();
    assert_eq!(answer.sequence, None);
    assert_eq!(answer.refused.len(), 1);
    assert_eq!(out, retained);
    assert!(world.record(&mut out).unwrap().refused.is_empty());
}

row!(
    hidden_frames_preserve_saved_tick,
    seeded_hidden_tick_only,
    "saved tick",
    |bad| {
        let mut w = interim::Interim::new("{}").unwrap();
        w.shaders(Format::Rgba8Unorm, 7, &mut |_| Ok(())).unwrap();
        w.view(facts()).unwrap();
        w.state(Event::Hide, WallTime(0)).unwrap();
        let before = w.save(WallTime(0)).unwrap();
        w.tick_while_hidden = bad;
        let a = w.frame(clock(100 * P, 100 * P, P), &mut blank()).unwrap();
        assert!(a.picture.is_none() && a.next == Next::Rest && a.inputs.admitted == 0);
        assert_eq!(
            w.save(WallTime(0)).unwrap()[2..10],
            before[2..10],
            "saved tick"
        );
    }
);

#[test]
fn a_remount_records_the_open_absence_once_on_its_first_tick() {
    let mut h = Host::mount(r#"{"start":0}"#, None, Format::Rgba8Unorm).unwrap();
    h.frame(clock(0, 0, P)).unwrap();
    h.world().state(Event::Hide, WallTime(2)).unwrap();
    h.world().state(Event::Interrupt, WallTime(3)).unwrap();
    let kept = h.world().save(WallTime(4)).unwrap();
    let mut loaded = Host::mount_at("{}", Some(&kept), Format::Rgba8Unorm, WallTime(100)).unwrap();
    assert_ne!(loaded.frame(clock(0, 0, P)).unwrap().0.next, Next::Rest);
    // Another save before that tick must retain both intervals.
    let again = loaded.world().save(WallTime(103)).unwrap();
    let mut w = interim::Interim::new("{}").unwrap();
    assert!(w.load(&again, WallTime(107)));
    w.shaders(Format::Rgba8Unorm, 7, &mut |_| Ok(())).unwrap();
    w.view(facts()).unwrap();
    w.tape = Some(vec![]);
    w.frame(clock(0, 0, P), &mut blank()).unwrap();
    w.admit(Input::Post {
        at: HostTime(0),
        text: "set 1",
    })
    .unwrap();
    w.frame(clock(2 * P, 2 * P, P), &mut blank()).unwrap();
    let tape = w.tape.unwrap();
    assert_eq!(
        tape.iter().map(|t| t.away).collect::<Vec<_>>(),
        [Some(102), None]
    );
}

#[test]
fn restored_posts_keep_their_order_and_only_new_input_owes_a_stamp() {
    let mut h = Host::new();
    h.post(3, "set 5").unwrap();
    h.post(1, "\u{1}origin:tool\u{1}set 4").unwrap();
    h.post(3, "set 6").unwrap();
    let kept = h.world().save(WallTime(0)).unwrap();
    let mut loaded = Host::mount("{}", Some(&kept), Format::Rgba8Unorm).unwrap();
    let kept = loaded.world().save(WallTime(0)).unwrap();
    loaded = Host::mount("{}", Some(&kept), Format::Rgba8Unorm).unwrap();
    loaded.frame(clock(0, 0, P)).unwrap();
    let answer = loaded.frame(clock(P, P, P)).unwrap().0;
    assert_eq!(answer.inputs, Counts::default());
    assert_eq!(
        text(&mut loaded),
        r#"{"value":6,"contact":null,"origin":"Tool"}"#
    );
    let mut live = Host::mount("{}", Some(&kept), Format::Rgba8Unorm).unwrap();
    live.post(0, "set 9").unwrap();
    live.frame(clock(0, 0, P)).unwrap();
    assert_eq!(live.frame(clock(P, P, P)).unwrap().0.inputs.admitted, 1);
    assert_eq!(
        text(&mut live),
        r#"{"value":9,"contact":null,"origin":"Tool"}"#
    );
}

#[test]
fn a_corrupt_post_snapshot_sets_aside_the_entire_envelope() {
    let mut h = Host::mount(r#"{"start":47}"#, None, Format::Rgba8Unorm).unwrap();
    h.post(0, "ø").unwrap();
    let saved = h.world().save(WallTime(0)).unwrap();
    let mut invalid: Vec<_> = (0..saved.len()).map(|end| saved[..end].to_vec()).collect();
    let header = &saved[..saved.len() - 7];
    for tail in [
        vec![65],
        vec![1, 9, 0, 0, 0, 1],
        vec![1, 1, 0, 0, 0, 255],
        vec![0, 0],
    ] {
        invalid.push([header, &tail].concat());
    }
    let mut tail = vec![2];
    for n in [MAX_POST_BYTES, 1] {
        tail.extend((n as u32).to_le_bytes());
        tail.resize(tail.len() + n, b'a');
    }
    invalid.push([header, &tail].concat());
    for bytes in invalid {
        let mut fresh = Host::mount("{}", Some(&bytes), Format::Rgba8Unorm).unwrap();
        assert_eq!(fresh.aside, Some(bytes));
        assert_eq!(text(&mut fresh), "{}");
    }
}

#[test]
fn a_legacy_save_drops_its_held_key_and_contact() {
    let mut legacy = b"Q1".to_vec();
    legacy.extend(1u64.to_le_bytes());
    legacy.extend(7i32.to_le_bytes());
    legacy.extend([1, 1, 1, 1, 3, 0, 0, 3]);
    let mut h = Host::mount("{}", Some(&legacy), Format::Rgba8Unorm).unwrap();
    assert!(h.aside.is_none());
    h.frame(clock(0, 0, P)).unwrap();
    h.frame(clock(P, P, P)).unwrap();
    assert_eq!(text(&mut h), value(7));
}

#[test]
fn a_refused_tick_ends_the_frame_with_completed_counts() {
    let mut h = Host::new();
    h.frame(clock(0, 0, P)).unwrap();
    h.post(2 * P, "refuse-tick").unwrap();
    h.post(0, "set 1").unwrap();
    h.post(3 * P, "set 3").unwrap();
    let failed = h
        .world()
        .frame(clock(3 * P, 3 * P, P), &mut blank())
        .expect_err("terminal refusal");
    assert_eq!(
        failed.inputs,
        Counts {
            admitted: 1,
            clamped: 1
        }
    );
    assert!(failed.why.0.contains("retire"));
    assert!(h.world().save(WallTime(1)).is_err());
}

#[test]
fn restored_queue_preserves_every_mark_and_tie_before_live_input() {
    let marked = "\u{1}origin:wake\u{1}two";
    let mut q = InputQueue::<()>::default();
    for (stamp, text) in [(30, "three"), (20, marked), (20, "also two"), (0, "")] {
        q.admit(Input::Post {
            at: HostTime(stamp),
            text,
        })
        .unwrap();
    }
    let mut restored = InputQueue::<()>::restore(&q.snapshot().unwrap()).unwrap();
    restored
        .admit(Input::Post {
            at: HostTime(0),
            text: "live",
        })
        .unwrap();
    let mut messages = vec![];
    let counts = restored
        .run(HostTime(0), 60.try_into().unwrap(), 2, |tick, batch| {
            for (_, msg) in batch {
                let Message::Post(text) = msg else {
                    panic!("expected saved text");
                };
                messages.push((tick, text.to_string()));
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(
        counts,
        Counts {
            admitted: 1,
            clamped: 0
        }
    );
    assert_eq!(
        messages,
        [
            (1, ""),
            (1, marked),
            (1, "also two"),
            (1, "three"),
            (2, "live")
        ]
        .map(|(t, s)| (t, s.into()))
    );
}

#[test]
fn restored_posts_share_both_admission_limits() {
    let mut q = InputQueue::<()>::default();
    for i in 0..MAX_INPUTS {
        q.admit(Input::Post {
            at: HostTime(i as u64),
            text: "",
        })
        .unwrap();
    }
    let mut loaded = InputQueue::<()>::restore(&q.snapshot().unwrap()).unwrap();
    assert!(loaded
        .admit(Input::Post {
            at: HostTime(0),
            text: ""
        })
        .is_err());
    let mut q = InputQueue::<()>::default();
    q.admit(Input::Post {
        at: HostTime(0),
        text: &"ø".repeat(MAX_POST_BYTES / 2),
    })
    .unwrap();
    let mut loaded = InputQueue::<()>::restore(&q.snapshot().unwrap()).unwrap();
    assert!(loaded
        .admit(Input::Post {
            at: HostTime(0),
            text: "a"
        })
        .is_err());
}

#[test]
fn detaching_releases_an_applied_key_before_any_save() {
    let mut w = interim::Interim::new("{}").unwrap();
    w.shaders(Format::Rgba8Unorm, 7, &mut |_| Ok(())).unwrap();
    w.view(facts()).unwrap();
    w.admit(Input::Device {
        at: HostTime(0),
        event: key(),
    })
    .unwrap();
    w.frame(clock(0, 0, P), &mut blank()).unwrap();
    w.frame(clock(P, P, P), &mut blank()).unwrap();
    assert!(w.play.held);
    w.state(Event::Detach, WallTime(0)).unwrap();
    assert!(!w.play.held);
}

#[test]
fn an_empty_rest_reading_preserves_submitted_resources() {
    let mut h = Host::mount(r#"{"start":0}"#, None, Format::Rgba8Unorm).unwrap();
    h.frame(clock(0, 0, P)).unwrap();
    assert!(h.frame(clock(P, P, P)).unwrap().1.commands.is_empty());
    assert_eq!(h.serial, 1);
    h.post(P, "set 2").unwrap();
    h.frame(clock(P, P, P)).unwrap();
    h.frame(clock(2 * P, 2 * P, P)).unwrap();
    assert_eq!(text(&mut h), value(2));
}

#[test]
fn a_writer_cannot_grow_past_the_record_bound_or_swallow_its_refusal() {
    use std::fmt::Write;
    let mut r = Record::default();
    let chunk = "a".repeat(40_000);
    let mut out = String::new();
    assert_eq!(
        r.write(1, "label", &mut out, |w| {
            w.write_str(&chunk)?;
            w.write_str(&chunk[..25_000])
        })
        .unwrap(),
        Some(1)
    );
    assert!((65_000..=MAX_RECORD_BYTES).contains(&out.capacity()));
    assert!(r
        .write(2, "label", &mut out, |w| {
            w.write_str(&chunk)?;
            assert!(w.write_str(&chunk).is_err());
            Ok(())
        })
        .unwrap_err()
        .0
        .contains("label"));
    assert_eq!(out.len(), 65_000);
}

row!(
    a_physical_sample_arriving_while_hidden_is_acknowledged_released,
    seeded_hidden_sample_retried_after_show,
    "released sample",
    |bad| {
        for (stop, resume) in [
            (Event::Hide, Event::Show),
            (Event::Interrupt, Event::Restore),
        ] {
            let mut h = Host::new();
            h.frame(clock(0, 0, P)).unwrap();
            h.world().state(stop, WallTime(1)).unwrap();
            let samples = [
                key(),
                E::Contact {
                    id: 2,
                    phase: interim::Phase::Began,
                    place: [3, 4],
                },
            ];
            if !bad {
                for sample in samples.clone() {
                    h.event(P, sample);
                }
            }
            h.world().state(resume, WallTime(2)).unwrap();
            if bad {
                for sample in samples {
                    h.event(P, sample);
                }
            }
            h.frame(clock(P, P, P)).unwrap();
            assert_eq!(
                h.frame(clock(2 * P, 2 * P, P)).unwrap().0.inputs.admitted,
                2
            );
            assert_eq!(text(&mut h), "{}", "released sample");
        }
    }
);

#[test]
fn a_remount_keeps_connection_and_focus_without_restoring_a_hold() {
    let mut h = Host::new();
    h.frame(clock(0, 0, P)).unwrap();
    h.event(0, E::Join(4));
    h.admit(Input::Focus {
        at: HostTime(0),
        focused: false,
    })
    .unwrap();
    h.frame(clock(P, P, P)).unwrap();
    let kept = h.world().save(WallTime(1)).unwrap();
    let mut h = Host::mount("{}", Some(&kept), Format::Rgba8Unorm).unwrap();
    h.event(0, E::PadButton { pad: 4, button: 3 });
    h.frame(clock(0, 0, P)).unwrap();
    h.frame(clock(P, P, P)).unwrap();
    assert_eq!(text(&mut h), "{}");
    h.admit(Input::Focus {
        at: HostTime(P),
        focused: true,
    })
    .unwrap();
    h.event(P, E::PadButton { pad: 4, button: 7 });
    h.frame(clock(2 * P, 2 * P, P)).unwrap();
    assert_eq!(text(&mut h), value(7));
}

#[test]
fn a_skipped_picture_reuses_stamps_without_acknowledging_twice() {
    let mut h = Host::new();
    h.frame(clock(0, 0, P)).unwrap();
    h.presented(h.drawable.unwrap(), HostTime(1));
    h.post(P, "set 0").unwrap();
    assert_eq!(h.frame(clock(P, P, P)).unwrap().0.inputs.admitted, 1);
    let skipped = h.drawable.unwrap();
    h.replies(&[Reply {
        submission: skipped.submission,
        generation: skipped.generation,
        body: ReplyBody::PresentSkipped { surface: SURFACE },
    }]);
    let (next, _) = h.frame(clock(2 * P, 2 * P, P)).unwrap();
    assert!(next.picture.is_some());
    assert_eq!(next.inputs, Counts::default());
    h.presented(h.drawable.unwrap(), HostTime(2 * P + 7));
    assert_eq!(h.measurements, [(HostTime(P), HostTime(2 * P + 7))]);
}

row!(
    a_live_save_releases_the_same_hold_on_replay,
    seeded_rest_precedes_release_tick,
    "release awaits its tick",
    |bad| {
        let mut w = interim::Interim::new(r#"{"start":-1}"#).unwrap();
        w.shaders(Format::Rgba8Unorm, 7, &mut |_| Ok(())).unwrap();
        w.view(facts()).unwrap();
        w.rest_before_release = bad;
        w.tape = Some(vec![]);
        let mut replay = w.play.clone();
        w.frame(clock(0, 0, P), &mut blank()).unwrap();
        w.admit(Input::Device {
            at: HostTime(P),
            event: key(),
        })
        .unwrap();
        w.frame(clock(P, P, P), &mut blank()).unwrap();
        w.save(WallTime(9)).unwrap();
        assert_eq!(w.play.value, Some(0));
        assert_ne!(
            w.frame(clock(P, P, P), &mut blank()).unwrap().next,
            Next::Rest,
            "release awaits its tick"
        );
        assert_eq!(
            w.frame(clock(2 * P, 2 * P, P), &mut blank()).unwrap().next,
            Next::Rest
        );
        for tick in w.tape.unwrap() {
            tick.replay(&mut replay);
        }
        assert_eq!(replay, w.play);
    }
);

#[test]
fn a_full_hidden_queue_refuses_stale_samples_without_requesting_redelivery() {
    let mut h = Host::new();
    h.world().state(Event::Hide, WallTime(0)).unwrap();
    for _ in 0..MAX_INPUTS {
        h.event(0, key());
    }
    let why = h
        .admit(Input::Device {
            at: HostTime(0),
            event: key(),
        })
        .unwrap_err();
    assert!(
        why.0.contains("discard"),
        "stale input needs a discard instruction"
    );
    h.world().state(Event::Show, WallTime(1)).unwrap();
    h.frame(clock(0, 0, P)).unwrap();
    assert_eq!(
        h.frame(clock(P, P, P)).unwrap().0.inputs.admitted,
        MAX_INPUTS
    );
    assert_eq!(text(&mut h), "{}");
}

#[test]
fn save_keeps_focus_and_posts_in_delivery_order() {
    let mut queue = InputQueue::<()>::default();
    for input in [
        Input::Focus {
            at: HostTime(4),
            focused: false,
        },
        Input::Post {
            at: HostTime(1),
            text: "first",
        },
        Input::Post {
            at: HostTime(4),
            text: "last",
        },
        Input::Focus {
            at: HostTime(1),
            focused: true,
        },
    ] {
        queue.admit(input).unwrap();
    }
    let mut queue = InputQueue::<()>::restore(&queue.snapshot().unwrap()).unwrap();
    queue
        .run(HostTime(0), 60.try_into().unwrap(), 1, |_, batch| {
            assert_eq!(
                batch.iter().map(|(_, m)| m.clone()).collect::<Vec<_>>(),
                [
                    Message::Post("first".into()),
                    Message::Focus(true),
                    Message::Focus(false),
                    Message::Post("last".into())
                ]
            );
            Ok(())
        })
        .unwrap();
}

row!(
    unticked_focus_survives_a_remount_before_a_fresh_pad_button,
    seeded_remount_drops_unticked_focus,
    "restored focus",
    |bad| {
        let mut live = Host::new();
        live.event(0, E::Join(4));
        live.admit(Input::Focus {
            at: HostTime(1),
            focused: false,
        })
        .unwrap();
        let saved = live.checkpoint(WallTime(1));
        let mut loaded = remount(&saved, bad.then_some(interim::RestoreFault::DropInputs));
        for host in [&mut live, &mut loaded] {
            host.event(2, E::PadButton { pad: 4, button: 9 });
            host.frame(clock(0, 0, P)).unwrap();
            host.frame(clock(P, P, P)).unwrap();
            assert_eq!(text(host), "{}", "restored focus");
        }
    }
);

row!(
    first_whole_record_rebuilds_the_published_label,
    seeded_remount_drops_publication,
    "restored label",
    |bad| {
        for label in ["", "a\nø\"z"] {
            let mut world = interim::Interim::new(r#"{"start":0}"#).unwrap();
            world.label = Some(label.into());
            let mut before = String::new();
            assert_eq!(world.record(&mut before).unwrap().sequence, Some(1));
            let saved = world.save(WallTime(0)).unwrap();
            let mut loaded = remount(&saved, bad.then_some(interim::RestoreFault::DropLabel));
            assert_eq!(text(&mut loaded), before, "restored label");
            assert_eq!(loaded.slot.unwrap().0, 1);
        }
    }
);

row!(
    host_polls_snapshot_and_named_refusal_together,
    seeded_field_refusal_hides_snapshot,
    "accepted snapshot",
    |bad| {
        let mut h = Host::mount_with(
            |args, _, _| {
                let mut world = interim::Interim::new(args)?;
                world.label = Some("x".repeat(4097));
                Ok(Made::Ready {
                    world: Box::new(world),
                    occupancy: Occupancy::default(),
                })
            },
            r#"{"start":0}"#,
            None,
            Format::Rgba8Unorm,
            WallTime(0),
        )
        .unwrap();
        if bad {
            h.fault = Some(Fault::SuppressSnapshot);
        }
        assert!(h.publish(), "accepted snapshot");
        assert_eq!(h.refused.len(), 1);
        assert!(h.refused[0].0.contains("label"));
        assert!(!h.publish());
        assert_eq!(h.refused.len(), 1);
        assert_eq!(h.slot, Some((1, value(0))), "accepted snapshot");
    }
);

row!(
    host_retires_a_refusing_tick_before_submission,
    seeded_tick_refusal_swallowed,
    "terminal refusal",
    |bad| {
        let mut h = Host::new();
        if bad {
            h.fault = Some(Fault::SwallowFailure);
        }
        h.frame(clock(0, 0, P)).unwrap();
        assert!(h.publish());
        h.post(2 * P, "refuse-tick").unwrap();
        h.post(0, "set 1").unwrap();
        h.post(3 * P, "set 3").unwrap();
        h.pending.push(Notice::Size(ViewFacts {
            scale: 3.,
            ..facts()
        }));
        let failed = h
            .frame(clock(3 * P, 3 * P, P))
            .expect_err("terminal refusal");
        assert_eq!(
            failed.inputs,
            Counts {
                admitted: 1,
                clamped: 1
            }
        );
        assert_eq!(h.failed, Some(failed.clone()));
        assert!(failed.why.0.contains("retire"));
        assert!(h.world.is_none() && h.drawable.is_none() && h.slot.is_none());
        assert_eq!(h.frame(clock(4 * P, 4 * P, P)).unwrap_err(), failed);
        assert!(h.post(4 * P, "retry").is_err());
        assert_eq!(h.serial, 1, "discard failed frame");
        assert!(h.stamps.is_empty());
    }
);

row!(
    restored_capacity_is_visible_at_mount_and_every_frame,
    seeded_mount_reports_empty_capacity,
    "mount occupancy",
    |bad| {
        for (entries, post_bytes) in [(64, 0), (1, 65_536)] {
            let mut h = Host::new();
            let message = "x".repeat(post_bytes);
            for _ in 0..entries {
                h.post(0, &message).unwrap();
            }
            let bytes = h.checkpoint(WallTime(0));
            let mut h = remount(&bytes, bad.then_some(interim::RestoreFault::EmptyCapacity));
            let used = Occupancy {
                entries,
                post_bytes,
            };
            assert_eq!(h.occupancy, used, "mount occupancy");
            assert!(!h.can_post("x"));
            assert!(h.post(0, "x").is_err());
            assert!(h.stamps.accepted.is_empty());
            h.publish();
            let waiting = h.frame(clock(0, 0, P)).unwrap().0;
            assert_eq!(waiting.occupancy, used, "waiting occupancy");
            assert_eq!(waiting.inputs, Counts::default());
            assert_eq!(h.can_post(""), entries < MAX_INPUTS);
            let drained = h.frame(clock(P, P, P)).unwrap().0;
            assert_eq!(drained.inputs, Counts::default());
            assert_eq!(drained.occupancy, Occupancy::default());
            assert!(h.can_post("x"));
        }
        let h = Host::mount("{}", Some(b"unreadable"), Format::Rgba8Unorm).unwrap();
        assert!(h.aside.is_some());
        assert_eq!(h.occupancy, Occupancy::default());
    }
);

#[test]
fn a_new_process_with_an_earlier_wall_time_keeps_only_accrued_absence() {
    let mut h = Host::new();
    h.world().state(Event::Interrupt, WallTime(90)).unwrap();
    h.world().state(Event::Restore, WallTime(100)).unwrap();
    let saved = h.checkpoint(WallTime(101));
    let mut w = interim::Interim::new("{}").unwrap();
    assert!(w.load(&saved, WallTime(50)));
    w.shaders(Format::Rgba8Unorm, 7, &mut |_| Ok(())).unwrap();
    w.view(facts()).unwrap();
    w.tape = Some(vec![]);
    w.frame(clock(0, 0, P), &mut blank()).unwrap();
    w.frame(clock(2 * P, 2 * P, P), &mut blank()).unwrap();
    let tape = w.tape.unwrap();
    assert_eq!([tape[0].away, tape[1].away], [Some(10), None]);
}

#[test]
fn a_q2_envelope_keeps_its_post_order_in_the_current_reader() {
    let mut saved = b"Q2".to_vec();
    saved.extend([0; 12]);
    saved.extend([0, 0, 1, 0, 0, 0, 0, 3]);
    saved.extend([0; 16]);
    saved.push(2);
    for s in ["set 2", "set 3"] {
        saved.extend((s.len() as u32).to_le_bytes());
        saved.extend(s.as_bytes());
    }
    let mut h = Host::mount("{}", Some(&saved), Format::Rgba8Unorm).unwrap();
    assert!(h.aside.is_none());
    assert_eq!(
        h.occupancy,
        Occupancy {
            entries: 2,
            post_bytes: 10
        }
    );
    h.frame(clock(0, 0, P)).unwrap();
    assert_eq!(h.frame(clock(P, P, P)).unwrap().0.inputs, Counts::default());
    assert_eq!(text(&mut h), value(3));
}

#[test]
fn malformed_retained_labels_set_aside_the_original_envelope() {
    let mut world = interim::Interim::new("{}").unwrap();
    world.label = Some("ø".into());
    world.record(&mut String::new()).unwrap();
    let saved = world.save(WallTime(0)).unwrap();
    // The Q3 label follows the 20-byte world state and the two wall-time fields.
    let (prefix, label) = saved.split_at(2 + 20 + 16);
    assert_eq!(label, [2, 0, 0xc3, 0xb8, 0x80]);
    for bad in [&[2, 0, 0xff, 0xfe, 0x80][..], &[1, 16, 0x80], &[2, 0, 0xc3]] {
        let corrupt = [prefix, bad].concat();
        let mut h = Host::mount("{}", Some(&corrupt), Format::Rgba8Unorm).unwrap();
        assert_eq!(text(&mut h), "{}");
        assert_eq!(h.aside, Some(corrupt));
    }
}
