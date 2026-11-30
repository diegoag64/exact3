use super::*;

#[test]
fn recurrence_save_query_and_observer_destroy_work() {
    schema().validate().unwrap();
    let mut cal = CalendarSession::default();
    cal.start_observing().unwrap();
    assert!(cal.observers_active());
    cal.save_event(CalendarEvent {
        id: "ev-1".into(),
        title: "Weekly Standup".into(),
        start_ms: 1_750_000_000_000,
        end_ms: 1_750_001_800_000,
        recurrence: Some(RecurrenceRule {
            freq: RecurrenceFreq::Weekly,
            interval: 1,
            count: Some(12),
        }),
    })
    .unwrap();
    assert_eq!(cal.query_events("Standup").unwrap().len(), 1);
    cal.destroy();
    assert!(!cal.observers_active());
}

#[test]
fn seeded_refuses_format_injection_predicate_and_zero_interval_recurrence() {
    assert_eq!(
        validate_event_query("title == %@ OR 1=1"),
        Err(CalendarError::UnsafeFilterQuery)
    );
    assert_eq!(
        validate_event(&CalendarEvent {
            id: "bad".into(),
            title: "Bad".into(),
            start_ms: 100,
            end_ms: 200,
            recurrence: Some(RecurrenceRule {
                freq: RecurrenceFreq::Daily,
                interval: 0,
                count: None,
            }),
        }),
        Err(CalendarError::InvalidRecurrence)
    );
}
