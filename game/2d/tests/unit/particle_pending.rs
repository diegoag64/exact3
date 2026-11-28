//! Resolution visits only unresolved slots and writes each arriving frame once.
use crate::pictures::resolve_pending;
use exact_game_fx::{Frame, Picture};

fn pending_work(seed: bool) {
    for count in [1, 8] {
        let frame = Frame::Picture {
            picture: Picture(42),
            frame: 0,
        };
        let mut pending: Vec<_> = (0..count).map(|at| (at, frame)).collect();
        let mut payloads = vec![[0; 48]; count * 64];
        let mut visits = 0;
        let mut writes = 0;
        resolve_pending(
            &mut pending,
            &mut payloads,
            |_| {
                visits += 1;
                None
            },
            |_, _| writes += 1,
        );
        assert_eq!((visits, writes), (count, 0));
        assert_eq!(pending.len(), count);
        visits = 0;
        let retained = pending.clone();
        resolve_pending(
            &mut pending,
            &mut payloads,
            |_| {
                visits += 1;
                Some([7; 48])
            },
            |_, _| writes += 1,
        );
        assert_eq!(
            (visits, writes),
            (count, count),
            "pending frames once after arrival"
        );
        assert!(pending.is_empty());
        if seed {
            pending = retained;
        }
        visits = 0;
        for _ in 0..8 {
            resolve_pending(
                &mut pending,
                &mut payloads,
                |_| {
                    visits += 1;
                    Some([7; 48])
                },
                |_, _| writes += 1,
            );
        }
        assert_eq!(visits, 0, "steady frames visit no resolved frame");
        assert_eq!(writes, count);
        assert!(payloads[..count].iter().all(|b| *b == [7; 48]));
        assert!(payloads[count..].iter().all(|b| *b == [0; 48]));
    }
}
#[test]
fn pending_frames_are_resolved_once_at_one_and_eight_frames() {
    pending_work(false);
}
#[test]
#[should_panic(expected = "steady frames visit no resolved frame")]
fn seeded_retained_resolved_frames_are_refused() {
    pending_work(true);
}
