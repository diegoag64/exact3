//! Compare a completed history in submission order to observations collected live.
use super::*;

#[test]
fn generated_streams_include_loss_unanswered_pictures_and_uploads() {
    for seed in 1..=12 {
        drive(seed);
    }
}

fn drive(seed: u64) {
    let mut rng = seed;
    let mut roll = |n| {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
        (rng >> 32) % n
    };
    let (mut mount, mut handle, t) = script::open("{}", None, Format::Rgba8Unorm).unwrap();
    let mut pictures = Vec::new();
    let mut outstanding = Vec::new();
    let mut admitted = Vec::new();
    let mut held = Vec::new();
    let mut expected = Vec::new();
    let mut counts = Outcomes::default();
    let reply = |m: &mut Driver, r: Reply| {
        t.borrow_mut().replies.push(r);
        t.borrow().wake.as_ref().unwrap().replies_ready();
        assert!(matches!(m.turn(BOUND).unwrap(), Turn::Wait(_)));
    };
    let mut generation = 7;
    for i in 0..144 {
        let stamp = HostTime(i * P);
        if roll(4) != 0 {
            handle
                .input(Posted::Post {
                    at: stamp,
                    text: "set 1".into(),
                })
                .unwrap();
            held.push(stamp);
        }
        let commands_only = roll(5) == 0;
        let mut trace = t.borrow_mut();
        trace.commands_only = commands_only;
        trace.now = stamp.0;
        trace.update = Some(clock(stamp.0, stamp.0, P));
        drop(trace);
        let Turn::Frame(answer) = mount.turn(BOUND).unwrap() else {
            panic!("frame, seed {seed}")
        };
        admitted.extend(held.drain(..answer.inputs.admitted));
        if !commands_only {
            let idx = pictures.len();
            let id = t.borrow().frames.last().unwrap().0;
            pictures.push((id, std::mem::take(&mut admitted), None, generation));
            outstanding.push(idx);
        }
        if !outstanding.is_empty() && (roll(4) != 0 || outstanding.len() == MAX_PICTURES) {
            let idx = outstanding.remove(roll(outstanding.len() as u64) as usize);
            let outcome = match roll(4) {
                0 => Presentation::NotReported,
                1 => Presentation::PresentSkipped,
                _ => Presentation::Presented {
                    at: 1000 + pictures[idx].0 .0,
                },
            };
            pictures[idx].2 = Some(outcome.clone());
            let r = Reply {
                submission: pictures[idx].0,
                generation,
                body: ReplyBody::Presentation(outcome),
            };
            reply(&mut mount, r.clone());
            reply(&mut mount, r);
        }
        if roll(9) == 0 {
            reply(
                &mut mount,
                Reply {
                    submission: SubmissionId(0),
                    generation,
                    body: ReplyBody::DeviceLost { generation },
                },
            );
            outstanding.clear();
            generation += 1;
        }
        assert!(
            mount.retained_stamps() <= MAX_STAMPS,
            "stamp bound, seed {seed}"
        );
    }
    handle.unmount(WallTime(0), false).unwrap();
    assert!(matches!(mount.turn(BOUND).unwrap(), Turn::Ended));
    let mut carried = Vec::new();
    let mut outcomes = Vec::new();
    let mut recovered = Vec::new();
    let mut previous = 7;
    for (id, stamps, outcome, g) in pictures {
        if previous != g {
            recovered.append(&mut carried);
            carried = std::mem::take(&mut recovered);
            previous = g;
        }
        carried.extend(stamps);
        let Some(outcome) = outcome else {
            recovered.append(&mut carried);
            continue;
        };
        match outcome {
            Presentation::Presented { at } => {
                counts.presented += 1;
                expected.extend(carried.drain(..).map(|s| (s, HostTime(at))));
            }
            Presentation::PresentSkipped => counts.skipped += 1,
            Presentation::NotReported => {
                counts.not_reported += 1;
                counts.unmeasured += carried.len() as u64;
                carried.clear();
            }
        }
        outcomes.push((id, outcome));
    }
    counts.unmeasured += (carried.len() + recovered.len() + held.len() + admitted.len()) as u64;
    let mut actual = Vec::new();
    let mut observed = Vec::new();
    for r in &t.borrow().readings {
        match r {
            Reading::Input { stamp, shown } => actual.push((*stamp, *shown)),
            Reading::Picture { id, outcome, .. } => observed.push((*id, outcome.clone())),
        }
    }
    actual.sort_by_key(|x| x.0);
    expected.sort_by_key(|x| x.0);
    observed.sort_by_key(|x| x.0 .0);
    assert_eq!(
        outcomes, observed,
        "exactly one picture answer, seed {seed}"
    );
    assert_eq!(expected, actual, "first shown successor, seed {seed}");
    assert_eq!(counts, mount.counts(), "outcome totals, seed {seed}");
}

#[test]
fn a_quiet_turn_draws_exactly_when_a_skip_owes_a_picture() {
    let mut h = Host::mount(r#"{"start":0}"#, None, Format::Rgba8Unorm).unwrap();
    let mut owed = true;
    for i in 0_u64..64 {
        h.trace.borrow_mut().update = Some(clock(i * P, i * P, P));
        let turn = h.mount.turn(BOUND).unwrap();
        assert_eq!(matches!(turn, Turn::Frame(_)), owed, "quiet redraw at {i}");
        if owed {
            let (id, g, _) = *h.trace.borrow().frames.last().unwrap();
            let skipped = i.wrapping_mul(37) % 7 < 4;
            h.replies(&[Reply {
                submission: id,
                generation: g,
                body: ReplyBody::Presentation(if skipped {
                    Presentation::PresentSkipped
                } else {
                    Presentation::Presented { at: i * P }
                }),
            }]);
            owed = skipped;
        } else if i % 3 == 0 {
            h.handle.size(WindowId(1), facts()).unwrap();
            owed = true;
        }
    }
}
