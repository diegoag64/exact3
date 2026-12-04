//! Independently owned candidates for a non-windowed instance tree, and the
//! forks of list rows the turn record keeps (`turn.rs`).
use super::*;

/// `share`: the fork's rows hold the same slots, whose writes the turn
/// record undoes, and its lists are forked too.
fn slots(row: &Option<RowSlots>, share: bool) -> Option<RowSlots> {
    row.as_ref().map(|r| match share {
        true => r.clone(),
        false => Rc::new(RefCell::new(r.borrow().clone())),
    })
}
fn children(live: &[Child], share: bool) -> Result<Vec<Child>, InstanceError> {
    live.iter()
        .map(|c| {
            Ok(match c {
                Child::Node(n) => {
                    let rare = n
                        .rare
                        .as_ref()
                        .map(|r| {
                            if r.collection.is_some() && !share {
                                return Err(unlinked());
                            }
                            Ok(Box::new(rare::Rare {
                                collection: r.collection.as_ref().map(|c| Box::new(c.fork())),
                                last_surface: r.last_surface.clone(),
                                implied: r.implied.clone(),
                                trapped: r.trapped.clone(),
                            }))
                        })
                        .transpose()?;
                    Child::Node(NodeInst {
                        node: n.node,
                        view: n.view,
                        last: n.last.clone(),
                        children: children(&n.children, share)?,
                        last_children: n.last_children.clone(),
                        rare,
                        tuple: n.tuple,
                        themed: n.themed.clone(),
                        colour_moved: n.colour_moved,
                        around: n.around,
                    })
                }
                Child::Region(r) => Child::Region(RegionInst {
                    region: r.region,
                    subject: r.subject.clone(),
                    active: match &r.active {
                        Active::Arm { arm, frame, roots } => Active::Arm {
                            arm: *arm,
                            frame: ArmFrame {
                                row: slots(&frame.row, share),
                                ..frame.clone()
                            },
                            roots: children(roots, share)?,
                        },
                        Active::Rows { rows, lookup } => {
                            let rows: Vec<Row> = rows
                                .iter()
                                .map(|r| r.fork(share))
                                .collect::<Result<_, InstanceError>>()?;
                            let lookup = if share {
                                lookup.clone()
                            } else {
                                lookup.as_ref().and_then(|index| index.fork(&rows))
                            };
                            Active::Rows { rows, lookup }
                        }
                    },
                }),
            })
        })
        .collect()
}
impl Row {
    fn fork(&self, share: bool) -> Result<Row, InstanceError> {
        let slots = slots(&self.slots, share);
        Ok(Row {
            key: self.key.clone(),
            dup: self.dup,
            allocated: self.allocated,
            frame: Frame {
                row: slots.clone(),
                ..self.frame.clone()
            },
            roots: children(&self.roots, share)?,
            slots,
        })
    }

    /// A list row as the turn record keeps it: its slots shared.
    pub(super) fn kept(&self) -> Row {
        self.fork(true).expect("a shared fork forks lists")
    }
}

impl Tree {
    /// Fork every mutable instance cell. Dropping the result discards the turn;
    /// replacing the live tree publishes it. Collection engines require their linked owner.
    pub fn candidate(&self) -> Result<Self, InstanceError> {
        Ok(Self {
            has_collections: self.has_collections,
            children: children(&self.children, false)?,
            last_roots: self.last_roots.clone(),
            seen: self.seen.clone(),
            last_work: self.last_work,
        })
    }
}
impl Ids {
    /// Fork the allocator and every observation an instance update may change.
    pub fn candidate(&self) -> Self {
        let w = &self.work;
        Self {
            next: self.next,
            sites: self.sites.clone(),
            theme: self.theme.clone(),
            tabs: self.tabs.clone(),
            mount_seq: self.mount_seq,
            work: crate::perf::Work {
                #[cfg(debug_assertions)]
                request_entries: w.request_entries.clone(),
                #[cfg(debug_assertions)]
                transport_entries: w.transport_entries.clone(),
                timer_firings: w.timer_firings,
                sites: w.sites.clone(),
                moves: w.moves,
                since: w.since,
                kernel_layouts: w.kernel_layouts,
                reported: w.reported.clone(),
                later: w.later,
                failures: w.failures.clone(),
                asked: w.asked.clone(),
                resource_inspection: w.resource_inspection,
                resource_serial: w.resource_serial,
                resources_since: w.resources_since,
                alerts: w.alerts.clone(),
                journal: w.journal.clone(),
                handlers: w.handlers.clone(),
                long_lists: w.long_lists.clone(),
            },
        }
    }
}
