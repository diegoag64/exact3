use super::*;

fn bounded_push(
    mut append: impl FnMut(&mut TimingQueue, NonZeroU32, SubmissionId) -> Option<SubmissionId>,
) {
    let mut queue = TimingQueue::default();
    for picture in 1..=11 {
        let tag = queue.tag();
        let evicted = append(&mut queue, tag, SubmissionId(picture));
        assert!(
            queue.pending.len() <= MAX_TIMING_INFOS,
            "timing queue exceeded ten"
        );
        assert_eq!(evicted, (picture == 11).then_some(SubmissionId(1)));
    }
}

#[test]
fn the_eleventh_picture_evicts_the_oldest() {
    bounded_push(|queue, tag, id| queue.push(tag, id, 0));
}

#[test]
#[should_panic(expected = "timing queue exceeded ten")]
fn seeded_unbounded_timing_queue_is_refused() {
    bounded_push(|queue, tag, id| {
        queue.pending.push_back(Pending {
            present: tag,
            submission: id,
            expires: Cell::new(WAIT_NS),
        });
        None
    });
}

fn report(
    queue: &mut TimingQueue,
    tag: NonZeroU32,
    at: u64,
) -> Option<(SubmissionId, Presentation)> {
    queue.reported(&vk::PastPresentationTimingGOOGLE {
        present_id: tag.get(),
        actual_present_time: at,
        ..Default::default()
    })
}

fn unknown_time(
    read: impl Fn(&mut TimingQueue, NonZeroU32, u64) -> Option<(SubmissionId, Presentation)>,
) {
    let mut queue = TimingQueue::default();
    let unread = queue.tag();
    queue.push(unread, SubmissionId(1), 0);
    let shown = queue.tag();
    queue.push(shown, SubmissionId(2), 0);
    assert_eq!(
        read(&mut queue, unread, 0),
        Some((SubmissionId(1), Presentation::NotReported)),
        "an unread present time must not measure input"
    );
    assert_eq!(
        queue.pending.len(),
        1,
        "an unread present time must answer its picture"
    );
    assert_eq!(
        read(&mut queue, shown, 17),
        Some((SubmissionId(2), Presentation::Presented { at: 17 }))
    );
    assert!(queue.is_empty());
}

#[test]
fn a_zero_actual_present_time_is_not_reported() {
    unknown_time(report);
}

#[test]
#[should_panic(expected = "an unread present time must not measure input")]
fn seeded_zero_actual_present_time_is_a_shown_time() {
    unknown_time(|queue, tag, at| {
        report(queue, tag, at).map(|(id, _)| (id, Presentation::Presented { at }))
    });
}
