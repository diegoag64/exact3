// Exhaustive field guards accompany the complete derived retained-state rendering.
macro_rules! refusal_fields {
    ($ty:ident { $($field:ident),* }) => {
        const _: fn(&$ty) = |$ty { $($field),* }| { let _ = ($($field),*); };
    };
}
refusal_fields!(Tree {
    has_collections,
    children,
    last_roots,
    seen,
    last_work
});
refusal_fields!(NodeInst {
    node,
    view,
    last,
    children,
    last_children,
    rare,
    tuple,
    themed,
    colour_moved,
    around
});
refusal_fields!(RegionInst {
    region,
    active,
    subject
});
refusal_fields!(ArmFrame { bound, row, region });
refusal_fields!(Row {
    key,
    dup,
    allocated,
    frame,
    roots,
    slots
});
refusal_fields!(Ids {
    next,
    sites,
    work,
    theme,
    tabs
});
refusal_fields!(InstanceWork {
    nodes_visited,
    rows_keyed,
    rows_reused,
    regions_skipped,
    bindings_evaluated,
    rows_scanned,
    journal_rows_compared,
    row_scope_misses,
    row_index_entries,
    row_index_comparisons,
    derives_evaluated,
    store_bytes_copied,
    rows_rebound
});

impl Tree {
    pub(crate) fn refusal_bytes(&self) -> Vec<u8> {
        refusal_stable(&format!("{self:?}"), false).into_bytes()
    }
}
impl Ids {
    pub(crate) fn refusal_next_mount(&self) -> ViewId {
        self.next + 1
    }
}
const _: fn(&Active) = |value| match value {
    Active::Arm { arm, frame, roots } => {
        let _ = (arm, frame, roots);
    }
    Active::Rows { rows: _, lookup: _ } => (),
};
const _: fn(&Child) = |value| match value {
    Child::Node(_) | Child::Region(_) => (),
};
const _: fn(&crate::vm::Frame) = |crate::vm::Frame {
                                      item,
                                      index,
                                      bound,
                                      row,
                                      region,
                                      key,
                                  }| {
    let _ = (item, index, bound, row, region, key);
};

#[derive(Debug)]
pub(crate) struct RefusalFault {
    pub point: &'static str,
    pub skip: usize,
    pub hits: usize,
    pub operations: Vec<Op>,
}
impl Update<'_> {
    pub(crate) fn refusal_point(&self, point: &'static str) -> Result<(), InstanceError> {
        if point == "handoff" {
            if let Some(f) = &self.refusal_fault {
                f.borrow_mut().operations = self.ops.clone();
            }
        }
        RefusalFault::check(&self.refusal_fault, point)
    }
}
fn refusal_slots(children: &[Child], out: &mut Vec<RowSlots>) {
    for child in children {
        match child {
            Child::Node(n) => {
                refusal_slots(&n.children, out);
                if let Some(c) = n.collection() {
                    c.refusal_slots(out);
                }
            }
            Child::Region(r) => match &r.active {
                Active::Arm { frame, roots, .. } => {
                    out.extend(frame.row.iter().cloned());
                    refusal_slots(roots, out);
                }
                Active::Rows { rows, .. } => {
                    for r in rows {
                        out.extend(r.slots.iter().chain(r.frame.row.iter()).cloned());
                        refusal_slots(&r.roots, out);
                    }
                }
            },
        }
    }
}
impl Tree {
    pub(crate) fn refusal_semantics(&self) -> String {
        refusal_stable(
            &format!("{:?}/{:?}/{:?}", self.children, self.last_roots, self.seen),
            true,
        )
    }
    pub(crate) fn refusal_handles(&self) -> Vec<RowSlots> {
        let mut out = Vec::new();
        refusal_slots(&self.children, &mut out);
        out
    }
    pub(crate) fn refusal_aliases(&self) -> Vec<usize> {
        let slots = self.refusal_handles();
        slots
            .iter()
            .map(|s| slots.iter().position(|v| Rc::ptr_eq(s, v)).unwrap())
            .collect()
    }
}
impl Ids {
    pub(crate) fn refusal_semantics(&self) -> String {
        refusal_stable(
            &format!("{:?}", (self.next, &self.sites, &self.theme, &self.tabs)),
            true,
        )
    }
}

impl Tree {
    /// Change one node's in-place field, as an undo that missed it would.
    pub(crate) fn refusal_touch(&mut self) {
        if let Some(Child::Node(n)) = self.children.first_mut() {
            n.colour_moved = !n.colour_moved;
        }
    }
}
impl Ids {
    pub(crate) fn refusal_burn(&mut self) {
        self.fresh();
    }
}
impl Tree {
    pub(crate) fn refusal_probe_mount(
        &mut self,
        u: &mut Update<'_>,
    ) -> Result<ViewId, InstanceError> {
        let node = u
            .env
            .plan
            .nodes
            .iter()
            .enumerate()
            .find(|(_, n)| {
                n.node_type == NodeType::Text as u8
                    && n.bindings
                        .iter()
                        .all(|b| u.sites.data.deps.bindings[b.0 as usize].constant())
            })
            .map(|(i, _)| NodesId(i as u32))
            .unwrap();
        let made = NodeInst::create(u, node, &[])?;
        let view = made.view;
        self.children.push(Child::Node(made));
        self.emit_roots(u);
        Ok(view)
    }
}

impl RefusalFault {
    pub(crate) fn check(
        fault: &Option<Rc<RefCell<Self>>>,
        point: &'static str,
    ) -> Result<(), InstanceError> {
        if let Some(f) = fault {
            let mut f = f.borrow_mut();
            if f.point == point {
                f.hits += 1;
                if f.hits > f.skip {
                    return Err(InstanceError::List(point));
                }
            }
        }
        Ok(())
    }
}

// Derived Debug contains hash maps; their iteration order is not retained state.
fn refusal_stable(input: &str, omit_work: bool) -> String {
    fn group(it: &mut std::iter::Peekable<std::str::Chars<'_>>, end: char, omit: bool) -> String {
        let mut fields = Vec::new();
        let mut field = String::new();
        while let Some(c) = it.next() {
            if c == end {
                break;
            }
            match c {
                '"' => {
                    field.push(c);
                    while let Some(c) = it.next() {
                        field.push(c);
                        if c == '\\' {
                            if let Some(c) = it.next() {
                                field.push(c);
                            }
                        } else if c == '"' {
                            break;
                        }
                    }
                }
                '{' | '[' | '(' => {
                    field.push(c);
                    let close = match c {
                        '{' => '}',
                        '[' => ']',
                        '(' => ')',
                        _ => unreachable!(),
                    };
                    field += &group(it, close, omit);
                    field.push(close);
                }
                ',' => {
                    fields.push(std::mem::take(&mut field).trim().to_owned());
                }
                _ => field.push(c),
            }
        }
        if !field.trim().is_empty() {
            fields.push(field.trim().to_owned());
        }
        if end == '}' {
            // The pin-cache clock is process-wide; its pin values remain compared.
            for f in &mut fields {
                if f.starts_with("inner_pins:") {
                    if let Some(at) = f.find("Some((") {
                        let first = at + 6;
                        if let Some(comma) = f[first..].find(',') {
                            f.replace_range(first..first + comma, "pin_epoch");
                        }
                    }
                }
            }
            // Observations advance work. Independent trees have their own lookup addresses.
            fields.retain(|f| {
                let read = f.starts_with("visits:") || f.starts_with("anchor_key_visits:");
                !read && !(omit && (f.starts_with("rebuilds:") || f.starts_with("lookup:")))
            });
            fields.sort();
        }
        fields.join(", ")
    }
    group(&mut input.chars().peekable(), '\0', omit_work)
}

impl Ids {
    pub(crate) fn refusal_all(&self) -> String {
        refusal_stable(&format!("{self:?}"), false)
    }
}
