//! State carried across a restart (LLP 1007 §6, LLP 1027 D5).
use exact_plan::Value;

/// What survives a reload: slots whose names/types still fit, settled
/// resources with matching sources, arguments and logic identity, app secrets, and
/// the clock. A logic edit re-asks resources rather than preserving old answers.
// Shared boot reads this prefix. Append reload-only facts after it.
#[repr(C)]
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Carried {
    /// Slot name → value.
    pub slots: Vec<(String, Value)>,
    /// Tab panels' state (LLP 1075.003 §9.14): (panel `id`, slot name, value).
    pub panels: crate::instance::tabs::CarriedPanels,
    /// Resource name → (source name, arguments, value).
    pub resources: Vec<(String, String, Vec<Value>, Value)>,
    /// Kept entries waiting for their identifying arguments (LLP 1027.005
    /// D3, 2026-11-13): (resource name, source name, identifying arguments,
    /// digest of the stored entry).
    pub waiting: Vec<(String, String, Vec<Value>, u64)>,
    /// The resources whose answer came from a stream still open: a
    /// replacement that takes the answer shows it and asks again, opening
    /// the stream anew, since the old one ends with the runner that had it.
    pub streams: Vec<String>,
    /// (Resource name, source name) pairs whose answer depends on the store.
    pub store_readers: Vec<(String, String)>,
    /// Of `store_readers`, those asked in the run that carried them, and
    /// whether each read what the store holds: one that only drew randomness
    /// is not asked again by a store change after the reload either
    /// (LLP 1069.005 D2).
    pub read_contents: Vec<(String, String, bool)>,
    /// The store's kept values (LLP 1018): what the host has persisted.
    pub store: Vec<(String, Vec<u8>)>,
    /// Each queue's waiting sends, by mutation name: never carried, only
    /// said once the new runner boots (LLP 1092 D4).
    pub forgot_waiting: Vec<(String, usize)>,
    /// The window's app modes, (axis, value) (LLP 1121 D5): an app's
    /// `setMode` or the agent's `prefer mode` outlives a reload.
    pub modes: Vec<(String, String)>,
    /// The uploads asked and how each stands (LLP 1016.000 D10), whatever
    /// the data module: none is sent again at its resource and arguments,
    /// and one still on its way is cut off.
    pub uploads: Vec<crate::UploadMark>,
    /// Router slot name and its value decoded through the old plan's shapes.
    /// @ref LLP 1038 D5 — preserves named params when their field order changes.
    pub router: Option<(String, exact_route::Router)>,
    /// The replaceable data module that produced these resource answers.
    pub data_revision: Option<String>,
    /// The driver's fetch faults as they are (LLP 1103 D3, `Faults::spec`),
    /// so a replacement neither revives a spent fault nor loses an armed one.
    pub faults: Option<String>,
    /// Picked paths survive reloads, including copies still being imported.
    pub picked_count: u64,
    /// The clock, milliseconds.
    pub now_ms: f64,
    /// Preserve kept-answer persistence when a live candidate is already loaded.
    pub keeps_answers: bool,
    /// Accepted one-shot arms, including spent arms whose gate still holds.
    pub tasks: Vec<CarriedTask>,
    /// The live clock's final sample when the seek clock took over.
    pub takeover_ms: Option<f64>,
}

/// A retained task arm, matched by declaration index, name, delay and key.
#[derive(Debug, Clone, PartialEq)]
pub struct CarriedTask {
    index: usize,
    name: String,
    delay: u32,
    key: Option<String>,
    next_ms: f64,
    #[cfg(test)]
    skip_rekey: bool,
}

impl<D: super::DataSource> super::Runner<D> {
    pub(super) fn restore_task_deadlines(&mut self, carried: &Carried) {
        self.clock.takeover = carried.takeover_ms;
        for old in &carried.tasks {
            let Some(row) = self.plan.timers.get(old.index) else {
                continue;
            };
            let task = &mut self.timers[old.index];
            if row.once
                && task.armed
                && old.name == self.plan.str(row.name)
                && old.delay == row.interval_ms
                && old.key == task.key
            {
                task.next_ms = old.next_ms;
                #[cfg(test)]
                if old.skip_rekey {
                    continue;
                }
                self.rekey_timer(old.index);
            }
        }
    }

    /// Everything a reload keeps.
    pub fn carry(&self) -> Carried {
        Carried {
            picked_count: self.picked_count,
            router: self.carry_router(),
            data_revision: self.data.revision().map(str::to_owned),
            keeps_answers: self.keeping.on,
            slots: self
                .plan
                .slots
                .iter()
                .zip(&self.slots)
                .filter(|(s, _)| s.owner.is_none())
                .map(|(s, v)| (self.plan.str(s.name).to_string(), v.clone()))
                .collect(),
            panels: self.carry_panels(),
            resources: self
                .resource_rows()
                .zip(self.resources.iter().map(|row| &row.state))
                .take(self.declared_resources().len())
                .enumerate()
                // A request in flight or a placeholder shown until the
                // source is ready is not an answer to carry, nor one a
                // write affects: the replacement runner asks it.
                .filter(|(i, _)| {
                    !self.resources[*i].pending && !self.resources[*i].stale && !self.uncarried(*i)
                })
                .filter(|(_, (_, s))| s.as_ref().is_none_or(|s| !s.placeholder))
                .filter_map(|(_, (r, s))| {
                    s.as_ref().map(|s| {
                        (
                            self.plan.str(r.name).to_string(),
                            self.plan.str(r.source).to_string(),
                            s.args.clone(),
                            s.value.get(&self.plan).clone(),
                        )
                    })
                })
                .collect(),
            waiting: self.carry_waiting(),
            streams: (self.pending.iter())
                .filter(|p| !p.in_flight())
                .filter_map(|p| match p.target {
                    super::Target::Resource(i) if i < self.declared_resources().len() => {
                        Some(self.target_name(p.target))
                    }
                    _ => None,
                })
                .collect(),
            store_readers: self
                .resource_rows()
                .take(self.declared_resources().len())
                .enumerate()
                .filter(|(i, _)| self.resources[*i].store_reader)
                .map(|(_, resource)| {
                    (
                        self.plan.str(resource.name).to_string(),
                        self.plan.str(resource.source).to_string(),
                    )
                })
                .collect(),
            read_contents: self
                .resource_rows()
                .take(self.declared_resources().len())
                .enumerate()
                .filter(|(i, _)| self.resources[*i].store_reader && self.resources[*i].reads_known)
                .map(|(i, resource)| {
                    (
                        self.plan.str(resource.name).to_string(),
                        self.plan.str(resource.source).to_string(),
                        self.resources[i].contents_reader,
                    )
                })
                .collect(),
            now_ms: self.now_ms,
            tasks: self
                .plan
                .timers
                .iter()
                .zip(&self.timers)
                .enumerate()
                .filter(|(_, (row, task))| row.once && task.armed)
                .map(|(index, (row, task))| CarriedTask {
                    index,
                    name: self.plan.str(row.name).into(),
                    delay: row.interval_ms,
                    key: task.key.clone(),
                    next_ms: task.next_ms,
                    #[cfg(test)]
                    skip_rekey: self.clock.timer_visits.seed
                        == super::advance::AgendaSeed::SkipCarriedRekey,
                })
                .collect(),
            takeover_ms: self.clock.takeover,
            store: self.store.snapshot(),
            forgot_waiting: self.queued(),
            faults: (!self.faults.is_empty()).then(|| self.faults.spec()),
            modes: self.modes(),
            uploads: self.carried_uploads(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Answer, DataError, DataSource, Runner, Store};
    use exact_kernel::{Kernel, NodeType};
    use exact_plan::{builder::PlanBuilder, Plan, TypeKind};

    #[derive(Default)]
    struct Source {
        queries: usize,
        deferred: bool,
        pending: bool,
    }
    impl DataSource for Source {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn answer(
            &mut self,
            store: &mut Store,
            source: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            self.queries += 1;
            if self.pending && source == "fresh" {
                return Ok(Answer::Later(crate::Request::get(
                    "https://example.test/answer",
                )));
            }
            Ok(Answer::Now(Value::str(if source == "remember" {
                store.get("token").unwrap_or("")
            } else {
                source
            })))
        }
        fn grants(&self) -> &str {
            "secret.keep token\n"
        }
        fn parse(
            &mut self,
            _: &mut Store,
            _: &str,
            _: &[Value],
            _: crate::Outcome,
        ) -> Result<Answer, DataError> {
            Ok(Answer::Now(Value::str("landed")))
        }
        fn ready(&self) -> bool {
            !self.deferred
        }
        fn revision(&self) -> Option<&str> {
            Some("unchanged-module")
        }
    }

    fn plan(source: &str, padding: bool) -> Plan {
        let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        if padding {
            b.str("unrelated new declaration");
        }
        let string = b.primitive(TypeKind::String);
        b.resource("answer", source, &[], string, None);
        b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
        b.finish().unwrap()
    }

    #[test]
    fn current_request_lands_after_carry_or_document_checkpoint() {
        let source = || Source {
            pending: true,
            ..Default::default()
        };
        let kernel = Kernel::with_monospace;
        let mut original = Runner::boot(
            plan("fresh", false),
            source(),
            kernel(),
            Default::default(),
            "/",
        )
        .unwrap();
        let old = original.take_requests().remove(0);
        let old_scope = original.completion_scope();
        let carried = original.carry();
        let checkpoint = original.document_checkpoint("/");
        let snapshot = original.store().snapshot();
        drop(original);
        let restored = Runner::boot_checkpoint(
            plan("fresh", false),
            source(),
            kernel(),
            &checkpoint,
            snapshot,
            Default::default(),
            Default::default(),
            "/",
        )
        .unwrap();
        let reloaded = Runner::boot_carrying(
            plan("fresh", false),
            source(),
            kernel(),
            &carried,
            Default::default(),
            "/",
        )
        .unwrap();
        for mut runner in [reloaded, restored] {
            let current = runner.take_requests().remove(0);
            assert_eq!(
                old.ticket, current.ticket,
                "the schedule must reuse the number"
            );
            let before = runner.resource("answer").cloned();
            let outcome = || {
                crate::Outcome::Response(crate::Response {
                    status: 200,
                    headers: vec![],
                    body: vec![],
                })
            };
            let stale = runner.deliver_scoped(&old_scope, |r| r.fulfill(old.ticket, outcome()));
            assert!(matches!(stale, Err(crate::runner::StaleCompletion)));
            assert_eq!(runner.resource("answer"), before.as_ref());
            assert!(runner.holds(current.ticket));

            let scope = runner.completion_scope();
            assert!(runner
                .deliver_scoped(&scope, |r| r.fulfill(current.ticket, outcome()))
                .unwrap()
                .unwrap()
                .is_some());
            assert_eq!(runner.resource("answer"), Some(&Value::str("landed")));
            assert!(!runner.holds(current.ticket));
        }
    }

    #[test]
    fn inspection_identity_is_lazy_and_owned_by_one_immutable_plan() {
        let runner = Runner::boot(
            plan("fresh", false),
            Source::default(),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let id = runner.roots()[0];
        assert!(runner.inspection_digest.get().is_none());
        crate::agent::handle(&runner, &format!("{{\"op\":\"node\",\"id\":{id}}}"));
        crate::agent::handle(&runner, "{\"op\":\"node\",\"id\":4294967295,\"plan\":true}");
        assert!(
            runner.inspection_digest.get().is_none(),
            "ordinary and stale node reads must not encode the plan"
        );
        let first = crate::agent::handle(
            &runner,
            &format!("{{\"op\":\"node\",\"id\":{id},\"plan\":true}}"),
        );
        let cached = runner.inspection_digest.get().unwrap();
        assert_eq!(
            crate::agent::field_str(&first, "planDigest").as_deref(),
            Some(cached.as_str())
        );
        let address = cached.as_ptr();
        crate::agent::handle(
            &runner,
            &format!("{{\"op\":\"node\",\"id\":{id},\"plan\":true}}"),
        );
        assert_eq!(runner.inspection_digest.get().unwrap().as_ptr(), address);
        let replacement = Runner::boot(
            plan("fresh", true),
            Source::default(),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        assert!(replacement.inspection_digest.get().is_none());
        assert_ne!(replacement.inspection_digest(), cached);
    }

    #[test]
    fn carried_answers_and_store_dependencies_follow_source_names_not_string_ids() {
        let original = Runner::boot_stored(
            plan("remember", false),
            Source::default(),
            Kernel::with_monospace(),
            vec![("token".into(), "stored answer".into())],
            Default::default(),
            "/",
        )
        .unwrap();
        assert_eq!(
            original.resource("answer"),
            Some(&Value::str("stored answer"))
        );
        assert!(original.resource_reads_store("answer"));
        let carried = original.carry();
        for (source, padding, reused) in [("remember", true, true), ("fresh", false, false)] {
            let next = plan(source, padding);
            assert_eq!(
                original.plan().resources[0].source == next.resources[0].source,
                !reused
            );
            let mut reloaded = Runner::boot_carrying(
                next,
                Source::default(),
                Kernel::with_monospace(),
                &carried,
                Default::default(),
                "/",
            )
            .unwrap();
            assert_eq!(
                reloaded.resource("answer"),
                Some(&Value::str(if reused { "stored answer" } else { "fresh" }))
            );
            assert_eq!(reloaded.data().queries, usize::from(!reused));
            assert_eq!(reloaded.resource_reads_store("answer"), reused);
        }
    }

    /// A reload that makes a kept reader `transient` forgets what it kept
    /// (LLP 1156.005 D4), though its source and logic are unchanged.
    #[test]
    fn a_reload_into_a_transient_resource_forgets_its_kept_answer() {
        let mut original_plan = plan("remember", false);
        original_plan.resources[0].reader = true;
        let mut original = Runner::boot_stored(
            original_plan,
            Source {
                deferred: true,
                ..Default::default()
            },
            Kernel::with_monospace(),
            vec![("token".into(), "stored answer".into())],
            Default::default(),
            "/",
        )
        .unwrap();
        original.data.deferred = false;
        original.data_ready().unwrap();
        let carried = original.carry();
        assert!(carried.store.iter().any(|(n, _)| n == "exact.kept.answer"));
        let mut next = plan("remember", true);
        next.resources[0].reader = true;
        next.resources[0].transient = true;
        let reloaded = Runner::boot_carrying(
            next,
            Source::default(),
            Kernel::with_monospace(),
            &carried,
            Default::default(),
            "/",
        )
        .unwrap();
        assert_eq!(reloaded.store.kept("exact.kept.answer"), None);
    }

    #[test]
    fn a_carried_kept_seed_cannot_restore_an_answer_from_another_source() {
        let mut original_plan = plan("remember", false);
        original_plan.resources[0].reader = true;
        // A module not ready at boot shows the resource's zero, and its answer
        // at `data_ready` is kept (LLP 1054.000.002 D1).
        let mut original = Runner::boot_stored(
            original_plan,
            Source {
                deferred: true,
                ..Default::default()
            },
            Kernel::with_monospace(),
            vec![("token".into(), "stored answer".into())],
            Default::default(),
            "/",
        )
        .unwrap();
        original.data.deferred = false;
        original.data_ready().unwrap();
        let mut carried = original.carry();
        assert!(carried
            .store
            .iter()
            .any(|(name, _)| name == "exact.kept.answer"));
        // Pending resources are omitted from direct carry, but their last kept
        // answer and source-qualified store dependency still survive.
        carried.resources.clear();
        for (source, reused) in [("remember", true), ("fresh", false)] {
            let mut next = plan(source, true);
            next.resources[0].reader = true;
            let mut reloaded = Runner::boot_carrying(
                next,
                Source {
                    deferred: true,
                    ..Default::default()
                },
                Kernel::with_monospace(),
                &carried,
                Default::default(),
                "/",
            )
            .unwrap();
            // Another source's kept answer is never restored: until its
            // module is ready, the resource shows its zero.
            assert_eq!(
                reloaded.resource("answer"),
                Some(&Value::str(if reused { "stored answer" } else { "" }))
            );
            assert_eq!(reloaded.data().queries, 0);
        }
    }

    #[test]
    fn repeated_reload_cannot_relabel_an_old_kept_seed_as_the_pending_source() {
        let mut old_plan = plan("remember", false);
        old_plan.resources[0].reader = true;
        let mut original = Runner::boot_stored(
            old_plan,
            Source {
                deferred: true,
                ..Default::default()
            },
            Kernel::with_monospace(),
            vec![("token".into(), "stored answer".into())],
            Default::default(),
            "/",
        )
        .unwrap();
        let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let string = b.primitive(TypeKind::String);
        b.resource("answer", "fresh", &[], string, Some(&Value::str("loading")));
        b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
        let mut next = b.finish().unwrap();
        next.resources[0].reader = true;
        original.data.deferred = false;
        original.data_ready().unwrap();
        let mut carried = original.carry();
        for reload in 0..2 {
            let mut reloaded = Runner::boot_carrying(
                next.clone(),
                Source {
                    deferred: true,
                    pending: true,
                    ..Default::default()
                },
                Kernel::with_monospace(),
                &carried,
                Default::default(),
                "/",
            )
            .unwrap();
            assert_eq!(reloaded.resource("answer"), Some(&Value::str("loading")));
            assert_eq!(reloaded.data().queries, 0);
            assert_eq!(reloaded.store().revision(), 0);
            assert_eq!(
                reloaded
                    .store()
                    .writes()
                    .iter()
                    .filter(|write| { write.name == "exact.kept.answer" && write.value.is_none() })
                    .count(),
                usize::from(reload == 0)
            );
            carried = reloaded.carry();
            assert!(carried.resources.is_empty());
            assert!(!carried
                .store
                .iter()
                .any(|(name, _)| name == "exact.kept.answer"));
            assert!(carried
                .store
                .iter()
                .any(|(name, value)| name == "token" && value == b"stored answer"));
        }
    }

    /// `events()` streams; each message is its answer, and the stream's end
    /// answers "ended".
    #[derive(Default)]
    struct Events {
        asks: usize,
    }
    impl DataSource for Events {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            self.asks += 1;
            Ok(Answer::stream(crate::Request::get(
                "https://example.test/events",
            )))
        }
        fn parse(
            &mut self,
            _: &mut Store,
            _: &str,
            _: &[Value],
            outcome: crate::Outcome,
        ) -> Result<Answer, DataError> {
            Ok(Answer::Now(Value::str(match &outcome {
                crate::Outcome::Message(m) => &m.data,
                _ => "ended",
            })))
        }
    }

    fn message(data: &str) -> crate::Outcome {
        crate::Outcome::Message(crate::Message {
            data: data.into(),
            ..crate::Message::default()
        })
    }

    fn reload(carried: &Carried) -> Runner<Events> {
        Runner::boot_carrying(
            plan("events", false),
            Events::default(),
            Kernel::with_monospace(),
            carried,
            Default::default(),
            "/",
        )
        .unwrap()
    }

    /// A stream open at a reload is opened anew, its last answer shown
    /// meanwhile; one still awaiting its first message is asked again as any
    /// request in flight is; one that ended is not.
    #[test]
    fn a_reload_opens_a_carried_stream_again() {
        let boot = || {
            Runner::boot(
                plan("events", false),
                Events::default(),
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap()
        };
        let mut open = boot();
        let ticket = open.take_requests().remove(0).ticket;
        open.fulfill(ticket, message("first")).unwrap();
        let carried = open.carry();
        assert_eq!(carried.streams, ["answer"]);
        let mut reloaded = reload(&carried);
        assert_eq!(reloaded.resource("answer"), Some(&Value::str("first")));
        let asked = reloaded.take_requests();
        assert_eq!(asked.len(), 1, "the stream is opened again");
        assert!(asked[0].request.stream);
        assert_eq!(reloaded.data().asks, 1);
        reloaded
            .fulfill(asked[0].ticket, message("second"))
            .unwrap();
        assert_eq!(reloaded.resource("answer"), Some(&Value::str("second")));
        assert_eq!(reloaded.carry().streams, ["answer"]);

        let mut waiting = boot();
        assert_eq!(waiting.take_requests().len(), 1);
        let carried = waiting.carry();
        assert!(carried.streams.is_empty() && carried.resources.is_empty());
        assert_eq!(reload(&carried).take_requests().len(), 1);

        let mut ended = boot();
        let ticket = ended.take_requests().remove(0).ticket;
        ended.fulfill(ticket, message("first")).unwrap();
        let end = crate::Outcome::Failed {
            kind: crate::FailureKind::Network,
            message: "the event stream ended".into(),
        };
        ended.fulfill(ticket, end).unwrap();
        let carried = ended.carry();
        assert!(carried.streams.is_empty());
        let mut reloaded = reload(&carried);
        assert_eq!(reloaded.resource("answer"), Some(&Value::str("ended")));
        assert!(reloaded.take_requests().is_empty());
        assert_eq!(reloaded.data().asks, 0);
    }
}
