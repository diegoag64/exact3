#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "crypto")]
    #[test]
    fn runtime_shutdown_releases_every_crypto_key() {
        let state = RuntimeState::new(crate::transport::default_transport());
        let key = crate::stdlib::subtle::generate_key(
            crate::stdlib::subtle::GenerateAlgorithm::Hmac {
                hash: crate::stdlib::subtle::HashAlgorithm::Sha256,
                length_bits: Some(256),
            },
            false,
            &[crate::stdlib::subtle::KeyUsage::Sign],
        )
        .unwrap();
        state.store_crypto_key(key);
        assert_eq!(state.crypto_key_count(), 1);
        state.shutdown();
        assert_eq!(state.crypto_key_count(), 0);
    }

    #[test]
    fn runtime_shutdown_releases_every_header_list() {
        let state = RuntimeState::new(crate::transport::default_transport());
        for _ in 0..1000 {
            state.store_headers(crate::stdlib::fetch::Headers::new());
        }
        assert_eq!(state.live_headers(), 1000);
        state.shutdown();
        assert_eq!(state.live_headers(), 0);
    }

    #[test]
    fn shutdown_interrupts_body_without_waiting_on_its_registry_lock() {
        use crate::stdlib::{
            abort::AbortController,
            fetch::{Body, BodySource, Headers, StreamingResponse},
        };
        struct Waiting {
            wake: Arc<(Mutex<bool>, Condvar)>,
            entered: std::sync::mpsc::Sender<()>,
            _registration: crate::stdlib::abort::AbortRegistration,
        }
        impl BodySource for Waiting {
            fn read(&mut self, _: &mut [u8]) -> Result<usize, HostError> {
                self.entered.send(()).unwrap();
                let (lock, wake) = &*self.wake;
                let guard = lock.lock().unwrap();
                let (guard, timeout) = wake
                    .wait_timeout_while(guard, std::time::Duration::from_secs(2), |cancelled| {
                        !*cancelled
                    })
                    .unwrap();
                assert!(
                    !timeout.timed_out() && *guard,
                    "shutdown did not interrupt body"
                );
                Err(HostError::Failed("socket closed".into()))
            }
        }
        let state = Arc::new(RuntimeState::new(Box::new(
            crate::transport::dev_tcp::DevTcpTransport::new(),
        )));
        let control = AbortController::new();
        let wake = Arc::new((Mutex::new(false), Condvar::new()));
        let notify = wake.clone();
        let registration = control.signal().register(move || {
            let (lock, wake) = &*notify;
            *lock.lock().unwrap() = true;
            wake.notify_all();
        });
        let (entered, ready) = std::sync::mpsc::channel();
        let body = Body::new(
            Box::new(Waiting {
                wake,
                entered,
                _registration: registration,
            }),
            100,
            control.signal(),
        );
        let handle = state.store_response(
            StreamingResponse {
                status: 200,
                status_text: "OK".into(),
                headers: Headers::new(),
                body,
                url: "http://test/".into(),
                redirected: false,
            },
            control,
            None,
        );
        let reader_state = state.clone();
        let reader = std::thread::spawn(move || reader_state.read_response(handle));
        ready
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        let extra = state.create_control();
        assert!(
            state.control(extra).is_some(),
            "body read held the runtime registry"
        );
        state.shutdown();
        assert!(reader
            .join()
            .unwrap()
            .unwrap_err()
            .to_string()
            .starts_with("AbortError"));
        assert_eq!(state.live_responses(), 0);
        assert!(state.control(extra).is_none());
    }

    #[test]
    fn completions_come_back_in_publication_order() {
        let queue = CompletionQueue::new();
        queue.complete(1, Ok(HostValue::Number(1.0)));
        queue.complete(2, Ok(HostValue::Number(2.0)));
        queue.complete(3, Err(HostError::Failed("third".into())));

        let ids: Vec<u64> = (0..3)
            .map(|_| match queue.take().unwrap() {
                HostTask::Settlement(c) => c.task_id,
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(ids, vec![1, 2, 3]);
        assert!(queue.take().is_none());
    }

    #[test]
    fn timers_settlements_and_events_share_one_admission_sequence() {
        let state = Arc::new(RuntimeState::new(Box::new(
            crate::transport::dev_tcp::DevTcpTransport::new(),
        )));
        let (subscription_id, subscription) = state.subscribe_event().unwrap();

        state.queue.admit(HostTask::Timer { handle: 7 });
        state
            .queue
            .complete(8, Ok(HostValue::Str("settled".into())));
        assert!(state.publish_event(subscription_id, HostValue::Str("event".into())));

        let admitted: Vec<_> = (0..3)
            .map(|_| state.queue.take_sequenced().unwrap())
            .collect();
        assert_eq!(
            admitted
                .iter()
                .map(|task| task.sequence)
                .collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert!(matches!(admitted[0].task, HostTask::Timer { handle: 7 }));
        assert!(matches!(admitted[1].task, HostTask::Settlement(_)));
        assert!(matches!(
            admitted[2].task,
            HostTask::Event {
                subscription,
                payload: HostValue::Str(ref value)
            } if subscription == subscription_id && value == "event"
        ));
        drop(subscription);
    }

    #[test]
    fn unsubscribe_cancels_an_event_admitted_but_not_reserved() {
        let state = Arc::new(RuntimeState::new(Box::new(
            crate::transport::dev_tcp::DevTcpTransport::new(),
        )));
        let (subscription_id, subscription) = state.subscribe_event().unwrap();
        assert!(state.publish_event(subscription_id, HostValue::Str("queued".into())));
        assert_eq!(state.queue.len(), 1);

        subscription.unsubscribe();
        assert!(state.queue.take().is_none());
        assert!(!state.publish_event(subscription_id, HostValue::Str("late".into())));
    }

    #[test]
    fn a_host_that_stops_pumping_backpressures_the_js_event_fifo() {
        let state = Arc::new(RuntimeState::new(Box::new(
            crate::transport::dev_tcp::DevTcpTransport::new(),
        )));
        let (subscription_id, subscription) = state.subscribe_event().unwrap();
        let attempts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let publisher = Arc::clone(&state);
        let publisher_attempts = Arc::clone(&attempts);
        let worker = std::thread::spawn(move || {
            for index in 0..(MAX_SUBSCRIPTION_EVENTS + 10) {
                publisher_attempts.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                if !publisher
                    .publish_event(subscription_id, HostValue::Str(format!("event-{index}")))
                {
                    return false;
                }
            }
            true
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while attempts.load(std::sync::atomic::Ordering::Acquire) <= MAX_SUBSCRIPTION_EVENTS
            && std::time::Instant::now() < deadline
        {
            std::thread::yield_now();
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(state.queue.len(), MAX_SUBSCRIPTION_EVENTS);
        assert_eq!(
            attempts.load(std::sync::atomic::Ordering::Acquire),
            MAX_SUBSCRIPTION_EVENTS + 1,
            "the next publication waits instead of growing the host FIFO"
        );
        subscription.unsubscribe();
        assert!(!worker.join().unwrap());
        assert!(state.queue.take().is_none());
    }

    #[test]
    fn shutdown_cancels_queued_events_and_refuses_new_subscriptions() {
        let state = Arc::new(RuntimeState::new(Box::new(
            crate::transport::dev_tcp::DevTcpTransport::new(),
        )));
        let (subscription_id, subscription) = state.subscribe_event().unwrap();
        assert!(state.publish_event(subscription_id, HostValue::Str("queued".into())));

        state.shutdown();

        assert!(state.queue.take().is_none());
        assert!(!state.publish_event(subscription_id, HostValue::Undefined));
        assert!(state.subscribe_event().is_none());
        drop(subscription);
    }

    #[test]
    fn shutdown_transition_serializes_with_event_reservation() {
        let state = Arc::new(RuntimeState::new(Box::new(
            crate::transport::dev_tcp::DevTcpTransport::new(),
        )));
        let (subscription_id, subscription) = state.subscribe_event().unwrap();
        assert!(state.publish_event(subscription_id, HostValue::Str("queued".into())));

        let (at_transition, transition_entered) = std::sync::mpsc::channel();
        let (release_transition, may_finish_transition) = std::sync::mpsc::channel();
        let may_finish_transition = Arc::new(Mutex::new(may_finish_transition));
        state.set_shutdown_transition_hook(Arc::new(move || {
            at_transition.send(()).unwrap();
            may_finish_transition.lock().unwrap().recv().unwrap();
        }));

        let shutdown_state = Arc::clone(&state);
        let shutdown = std::thread::spawn(move || shutdown_state.shutdown());
        transition_entered
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("shutdown did not reach its transition hook");

        let reservation_state = Arc::clone(&state);
        let (reservation_started, started) = std::sync::mpsc::channel();
        let (reservation_finished, finished) = std::sync::mpsc::channel();
        let reservation = std::thread::spawn(move || {
            reservation_started.send(()).unwrap();
            reservation_finished
                .send(reservation_state.take_task())
                .unwrap();
        });
        started.recv().unwrap();
        assert!(
            matches!(
                finished.recv_timeout(std::time::Duration::from_millis(200)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ),
            "an event was reserved while the shutdown transition held its lock"
        );

        release_transition.send(()).unwrap();
        shutdown.join().unwrap();
        assert!(finished.recv().unwrap().is_none());
        reservation.join().unwrap();
        assert!(state.queue.is_empty());
        drop(subscription);
    }

    #[test]
    fn task_reservation_skips_an_event_whose_subscription_is_gone() {
        let state = Arc::new(RuntimeState::new(Box::new(
            crate::transport::dev_tcp::DevTcpTransport::new(),
        )));
        let (subscription_id, _subscription) = state.subscribe_event().unwrap();
        assert!(state.publish_event(subscription_id, HostValue::Str("stale".into())));
        state.subscriptions.lock().unwrap().remove(&subscription_id);

        assert!(state.take_task().is_none());
    }

    #[test]
    fn event_wake_can_unsubscribe_without_deadlocking_publication() {
        let state = Arc::new(RuntimeState::new(Box::new(
            crate::transport::dev_tcp::DevTcpTransport::new(),
        )));
        let (subscription_id, subscription) = state.subscribe_event().unwrap();
        state
            .queue
            .set_wake(Some(Arc::new(move || subscription.unsubscribe())));

        let publisher = Arc::clone(&state);
        let (finished, observed) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            finished
                .send(
                    publisher
                        .publish_event(subscription_id, HostValue::Str("canceled by wake".into())),
                )
                .unwrap();
        });
        assert_eq!(
            observed.recv_timeout(std::time::Duration::from_secs(2)),
            Ok(true),
            "wake deadlocked trying to unsubscribe"
        );
        worker.join().unwrap();
        state.queue.set_wake(None);
        assert!(state.queue.take().is_none());
        assert!(!state.publish_event(subscription_id, HostValue::Undefined));
    }

    #[test]
    fn event_wake_can_publish_without_deadlocking_or_recursing() {
        let state = Arc::new(RuntimeState::new(Box::new(
            crate::transport::dev_tcp::DevTcpTransport::new(),
        )));
        let (subscription_id, subscription) = state.subscribe_event().unwrap();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let callback_calls = Arc::clone(&calls);
        let callback_state = Arc::downgrade(&state);
        state.queue.set_wake(Some(Arc::new(move || {
            if callback_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                assert!(callback_state
                    .upgrade()
                    .unwrap()
                    .publish_event(subscription_id, HostValue::Str("from wake".into()),));
            }
        })));

        let publisher = Arc::clone(&state);
        let (finished, observed) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let published =
                publisher.publish_event(subscription_id, HostValue::Str("outer".into()));
            finished.send(published).unwrap();
        });
        assert_eq!(
            observed.recv_timeout(std::time::Duration::from_secs(2)),
            Ok(true),
            "wake deadlocked trying to publish"
        );
        worker.join().unwrap();
        state.queue.set_wake(None);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(state.queue.len(), 2);
        drop(subscription);
    }

    #[test]
    fn completions_published_from_another_thread_are_visible() {
        let queue = Arc::new(CompletionQueue::new());
        let worker = Arc::clone(&queue);
        std::thread::spawn(move || {
            worker.complete(99, Ok(HostValue::Str("from a worker".into())));
        })
        .join()
        .expect("worker thread");

        match queue
            .take()
            .expect("a completion crossed the thread boundary")
        {
            HostTask::Settlement(completion) => {
                assert_eq!(completion.task_id, 99);
                assert_eq!(
                    completion.result.unwrap(),
                    HostValue::Str("from a worker".into())
                );
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// C5 — two queues do not see each other's work. This is the property whose
    /// absence made a global queue wrong.
    #[test]
    fn two_queues_do_not_steal_each_others_completions() {
        let first = CompletionQueue::new();
        let second = CompletionQueue::new();

        // Same task id in both, which is exactly what happens when two runtimes
        // each number their tasks from 1.
        first.complete(1, Ok(HostValue::Str("first".into())));
        second.complete(1, Ok(HostValue::Str("second".into())));

        let payload = |q: &CompletionQueue| match q.take().unwrap() {
            HostTask::Settlement(c) => c.result.unwrap(),
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(payload(&first), HostValue::Str("first".into()));
        assert_eq!(payload(&second), HostValue::Str("second".into()));
        assert!(first.take().is_none());
        assert!(second.take().is_none());
    }

    fn assert_last_owner_can_drop_from_wake(trigger: impl FnOnce(&RuntimeState) + Send + 'static) {
        let (finished, observed) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let state = Arc::new(RuntimeState::new(Box::new(
                crate::transport::dev_tcp::DevTcpTransport::new(),
            )));
            let owner = Arc::new(Mutex::new(Some(OwnerLease::new(Arc::clone(&state)))));
            let callback_owner = Arc::clone(&owner);
            state.queue.set_wake(Some(Arc::new(move || {
                drop(callback_owner.lock().unwrap().take());
            })));

            trigger(&state);
            finished.send(state.is_shutdown()).unwrap();
        });

        assert_eq!(
            observed.recv_timeout(std::time::Duration::from_secs(2)),
            Ok(true),
            "shutdown deadlocked while the wake callback released its own claim"
        );
    }

    #[test]
    fn wake_can_release_the_last_owner_during_settlement_admission() {
        assert_last_owner_can_drop_from_wake(|state| {
            state
                .queue
                .complete(1, Ok(HostValue::Str("finished".into())));
        });
    }

    #[test]
    fn wake_can_release_the_last_owner_during_timer_admission() {
        assert_last_owner_can_drop_from_wake(|state| {
            state.set_timer(0.0, false);
            assert_eq!(state.admit_due_timers(), 1);
        });
    }

    #[test]
    fn concurrent_publishers_do_not_deadlock_reentrant_owner_shutdown() {
        let state = Arc::new(RuntimeState::new(Box::new(
            crate::transport::dev_tcp::DevTcpTransport::new(),
        )));
        let owner = Arc::new(Mutex::new(Some(OwnerLease::new(Arc::clone(&state)))));
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (holding_lock, lock_is_held) = std::sync::mpsc::channel();
        let (release_callback, callback_may_finish) = std::sync::mpsc::channel();
        let callback_may_finish = Arc::new(Mutex::new(callback_may_finish));
        let callback_owner = Arc::clone(&owner);
        let callback_calls = Arc::clone(&calls);
        let callback_release = Arc::clone(&callback_may_finish);
        state.queue.set_wake(Some(Arc::new(move || {
            callback_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let mut owner = callback_owner.lock().unwrap();
            holding_lock.send(()).unwrap();
            callback_release.lock().unwrap().recv().unwrap();
            drop(owner.take());
        })));

        let first_state = Arc::clone(&state);
        let (first_finished, first_observed) = std::sync::mpsc::channel();
        let first = std::thread::spawn(move || {
            first_state
                .queue
                .complete(1, Ok(HostValue::Str("first".into())));
            first_finished.send(()).unwrap();
        });
        lock_is_held
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();

        let (second_finished, second_observed) = std::sync::mpsc::channel();
        let second_state = Arc::clone(&state);
        let second = std::thread::spawn(move || {
            second_state
                .queue
                .complete(2, Ok(HostValue::Str("second".into())));
            second_finished.send(()).unwrap();
        });
        let second_result = second_observed.recv_timeout(std::time::Duration::from_secs(2));
        release_callback.send(()).unwrap();
        assert_eq!(
            second_result,
            Ok(()),
            "a publisher blocked behind the in-flight wake callback"
        );
        first_observed
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("re-entrant last-owner shutdown deadlocked");
        first.join().unwrap();
        second.join().unwrap();
        assert!(state.is_shutdown());
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn burst_admissions_coalesce_without_concurrent_or_lost_wakes() {
        const PUBLISHERS: usize = 32;
        let queue = Arc::new(CompletionQueue::new());
        let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let max_active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let admissions_done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let woke_after_last_admission = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (first_entered, first_is_blocked) = std::sync::mpsc::channel();
        let (release_first, first_may_return) = std::sync::mpsc::channel();
        let first_may_return = Arc::new(Mutex::new(first_may_return));

        let callback_active = Arc::clone(&active);
        let callback_max = Arc::clone(&max_active);
        let callback_calls = Arc::clone(&calls);
        let callback_done = Arc::clone(&admissions_done);
        let callback_after_last = Arc::clone(&woke_after_last_admission);
        let callback_release = Arc::clone(&first_may_return);
        queue.set_wake(Some(Arc::new(move || {
            let now = callback_active.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            callback_max.fetch_max(now, std::sync::atomic::Ordering::SeqCst);
            let call = callback_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if callback_done.load(std::sync::atomic::Ordering::SeqCst) {
                callback_after_last.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            if call == 0 {
                first_entered.send(()).unwrap();
                callback_release.lock().unwrap().recv().unwrap();
            }
            callback_active.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        })));

        let first_queue = Arc::clone(&queue);
        let first = std::thread::spawn(move || {
            first_queue.complete(0, Ok(HostValue::Undefined));
        });
        first_is_blocked
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("first wake did not begin");

        let start = Arc::new(std::sync::Barrier::new(PUBLISHERS + 1));
        let mut publishers = Vec::new();
        for task_id in 1..=PUBLISHERS {
            let queue = Arc::clone(&queue);
            let start = Arc::clone(&start);
            publishers.push(std::thread::spawn(move || {
                start.wait();
                queue.complete(task_id as u64, Ok(HostValue::Undefined));
            }));
        }
        start.wait();
        for publisher in publishers {
            publisher.join().unwrap();
        }
        admissions_done.store(true, std::sync::atomic::Ordering::SeqCst);
        release_first.send(()).unwrap();
        first.join().unwrap();

        assert_eq!(
            max_active.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "wake callbacks ran concurrently"
        );
        assert!(
            woke_after_last_admission.load(std::sync::atomic::Ordering::SeqCst),
            "the final coalesced wake was lost"
        );
        assert!(calls.load(std::sync::atomic::Ordering::SeqCst) >= 2);
    }

    #[test]
    fn completion_sampled_before_shutdown_cannot_publish_after_queue_closure() {
        let state = Arc::new(RuntimeState::new(Box::new(
            crate::transport::dev_tcp::DevTcpTransport::new(),
        )));
        let owner = OwnerLease::new(Arc::clone(&state));
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let observed_wakes = Arc::clone(&wakes);
        state.queue.set_wake(Some(Arc::new(move || {
            observed_wakes.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        })));
        let sampled_then_released = Arc::new(std::sync::Barrier::new(2));
        let worker_barrier = Arc::clone(&sampled_then_released);
        let worker_state = Arc::clone(&state);
        let worker = std::thread::spawn(move || {
            assert!(!worker_state.is_shutdown());
            worker_barrier.wait();
            worker_barrier.wait();
            worker_state
                .queue
                .complete(1, Ok(HostValue::Bytes(vec![1, 2, 3])));
        });

        sampled_then_released.wait();
        drop(owner);
        assert!(state.is_shutdown());
        sampled_then_released.wait();
        worker.join().unwrap();

        assert!(state.queue.is_empty(), "late completion entered the FIFO");
        assert_eq!(wakes.load(std::sync::atomic::Ordering::SeqCst), 0);
    }
}
