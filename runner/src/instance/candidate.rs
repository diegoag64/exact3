//! Independently owned candidates for a non-windowed instance tree.
use super::*;

fn slots(row: &Option<RowSlots>) -> Option<RowSlots> {
    row.as_ref()
        .map(|r| Rc::new(RefCell::new(r.borrow().clone())))
}
fn children(live: &[Child]) -> Result<Vec<Child>, InstanceError> {
    live.iter()
        .map(|c| {
            Ok(match c {
                Child::Node(n) => {
                    let rare = n
                        .rare
                        .as_ref()
                        .map(|r| {
                            if r.collection.is_some() {
                                return Err(unlinked());
                            }
                            Ok(Box::new(rare::Rare {
                                collection: None,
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
                        children: children(&n.children)?,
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
                                row: slots(&frame.row),
                                ..frame.clone()
                            },
                            roots: children(roots)?,
                        },
                        Active::Rows { rows } => Active::Rows {
                            rows: rows
                                .iter()
                                .map(|r| {
                                    let slots = slots(&r.slots);
                                    Ok(Row {
                                        key: r.key.clone(),
                                        dup: r.dup,
                                        frame: Frame {
                                            row: slots.clone(),
                                            ..r.frame.clone()
                                        },
                                        roots: children(&r.roots)?,
                                        slots,
                                    })
                                })
                                .collect::<Result<_, InstanceError>>()?,
                        },
                    },
                }),
            })
        })
        .collect()
}
impl Tree {
    /// Fork every mutable instance cell. Dropping the result discards the turn;
    /// replacing the live tree publishes it. Collection engines require their linked owner.
    pub fn candidate(&self) -> Result<Self, InstanceError> {
        Ok(Self {
            has_collections: self.has_collections,
            children: children(&self.children)?,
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
            work: crate::perf::Work {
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
