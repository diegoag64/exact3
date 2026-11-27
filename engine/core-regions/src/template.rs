//! Document-ordered text contributions at one keyed parent.
use super::{Budget, Region, Row, TextArm};
use exact_core::keyed::instances::{Context, Instances, LocalWrites};
use exact_core_eval::{Scope, Step, Trap};
use exact_plan::{ArmsId, BindingsId, NodesId, Plan, RegionKind};
use exact_plan::{SlotsId, Value};

pub enum Property {
    Text,
    TestId,
}
enum Site<T> {
    Text(NodesId, T),
    Branch(usize),
}
type Group<T> = Vec<(u32, Site<T>)>;
pub struct Template {
    groups: Vec<Group<(BindingsId, Option<BindingsId>)>>,
}
pub type Render = fn(
    &Forest,
    &Plan,
    &mut dyn Scope,
    &Instances<Value>,
    &LocalWrites<Value>,
) -> Result<(Vec<Row>, Instances<Value>), Trap>;
pub struct Forest {
    groups: Vec<Group<TextArm>>,
    regions: Vec<Region>,
    initializers: Vec<Vec<(SlotsId, Vec<Step>)>>,
    scoped: bool,
}
type Lower = fn(&[u8]) -> Result<Vec<Step>, String>;
fn group(arm: Option<ArmsId>) -> usize {
    arm.map_or(0, |id| id.0 as usize + 1)
}

/// The single keyed collection occupies this interval among its parent's children.
pub fn interval(p: &Plan) -> Option<exact_core::keyed::schedule::Interval<NodesId>> {
    exact_core::keyed::schedule::Interval::new(
        p.regions
            .iter()
            .filter(|r| r.arm.is_none())
            .map(|r| (r.parent, r.order)),
    )
}
impl Template {
    pub fn read(
        p: &Plan,
        node: impl Fn(u8) -> Option<&'static str>,
        property: impl Fn(&exact_plan::BindingsRow) -> Option<Property>,
    ) -> Result<Self, &'static str> {
        let mut groups: Vec<Group<_>> = (0..=p.arms.len()).map(|_| Vec::new()).collect();
        let span = interval(p).ok_or("regions.container")?;
        let root = span.parent;
        if node(p.node(root).node_type) != Some("View") || p.node(root).arm.is_some() {
            return Err("regions.container");
        }
        for (i, r) in p.regions.iter().enumerate() {
            if r.parent != r.arm.is_none().then_some(root) {
                return Err("regions.container");
            }
            if !matches!(
                (r.kind, r.arms.len),
                (RegionKind::When, 1 | 2) | (RegionKind::Each, 1)
            ) {
                return Err("regions.arm-shape");
            }
            groups[group(r.arm)].push((r.order, Site::Branch(i)));
        }
        for (index, n) in p.nodes.iter().enumerate() {
            if n.arm.is_none() && !span.contains(n.parent, n.order) {
                continue;
            }
            if n.parent != n.arm.is_none().then_some(root) || node(n.node_type) != Some("Text") {
                return Err("regions.arm-shape");
            }
            let (mut text, mut name) = (None, None);
            for id in n.bindings.iter() {
                let binding = p.binding(id);
                if p.read_code(p.code(binding.expr))
                    .1
                    .is_some_and(|owner| owner != n.arm)
                {
                    return Err("regions.derive-owner");
                }
                match property(&binding) {
                    Some(Property::Text) if text.is_none() => text = Some(id),
                    Some(Property::TestId) if name.is_none() => name = Some(id),
                    _ => return Err("regions.arm-bindings"),
                }
            }
            groups[group(n.arm)].push((
                n.order,
                Site::Text(
                    NodesId(index as u32),
                    (text.ok_or("regions.arm-bindings")?, name),
                ),
            ));
        }
        for sites in &mut groups {
            sites.sort_by_key(|s| s.0);
        }
        Ok(Self { groups })
    }

    /// The single-region interface for callers that select one text per arm.
    pub fn lower(self, p: &Plan, lower: Lower) -> Result<Region, String> {
        let mut forest = self.lower_forest(p, lower)?;
        if forest.regions.len() != 1 || forest.groups[0].len() != 1 {
            return Err("multiple contributions require lower_forest".into());
        }
        let mut region = forest.regions.pop().unwrap();
        for mut sites in forest.groups.into_iter().skip(1) {
            region.arms.push(match (sites.pop(), sites.is_empty()) {
                (Some((_, Site::Text(_, text))), true) => Some(text),
                (None, _) => None,
                _ => return Err("multiple contributions require lower_forest".into()),
            });
        }
        Ok(region)
    }

    pub fn lower_forest(self, p: &Plan, lower: Lower) -> Result<Forest, String> {
        let expr = |b| lower(p.read_code(p.code(p.binding(b).expr)).0);
        let mut groups = Vec::new();
        for sites in self.groups {
            let mut compiled = Vec::new();
            for (order, site) in sites {
                let s = match site {
                    Site::Text(site, (text, id)) => Site::Text(
                        site,
                        TextArm {
                            text: expr(text)?,
                            test_id: id.map(expr).transpose()?,
                        },
                    ),
                    Site::Branch(i) => Site::Branch(i),
                };
                compiled.push((order, s));
            }
            groups.push(compiled);
        }
        let mut regions = Vec::new();
        for r in &p.regions {
            regions.push(Region {
                subject: lower(p.code(r.subject))?,
                key: (r.kind == RegionKind::Each)
                    .then(|| lower(p.code(r.key)))
                    .transpose()?,
                arms: Vec::new(),
            });
        }
        let mut initializers = vec![Vec::new(); groups.len()];
        for (i, s) in p.slots.iter().enumerate() {
            if s.owner.is_some() {
                initializers[group(s.owner)].push((SlotsId(i as u32), lower(p.code(s.init))?));
            }
        }
        let scoped = p.slots.iter().any(|s| s.owner.is_some())
            || p.nodes
                .iter()
                .any(|n| n.arm.is_some() && !n.handlers.is_empty());
        Ok(Forest {
            groups,
            regions,
            initializers,
            scoped,
        })
    }
}

impl Forest {
    pub fn render(
        &self,
        p: &Plan,
        scope: &mut dyn Scope,
        previous: &Instances<Value>,
        writes: &LocalWrites<Value>,
    ) -> Result<(Vec<Row>, Instances<Value>), Trap> {
        let mut live = Instances::default();
        let mut rows = Vec::new();
        self.append(
            0,
            "",
            p,
            scope,
            &Context::default(),
            previous,
            writes,
            &mut live,
            &mut rows,
            &mut Budget(0),
        )?;
        Ok((rows, live))
    }
    fn append(
        &self,
        at: usize,
        prefix: &str,
        p: &Plan,
        scope: &mut dyn Scope,
        context: &Context<Value>,
        previous: &Instances<Value>,
        writes: &LocalWrites<Value>,
        live: &mut Instances<Value>,
        rows: &mut Vec<Row>,
        budget: &mut Budget,
    ) -> Result<(), Trap> {
        for (position, (_, site)) in self.groups[at].iter().enumerate() {
            let path = format!("{prefix}/{position}");
            match site {
                Site::Text(id, text) => {
                    if !p.node(*id).handlers.is_empty() {
                        live.bind(path.clone(), id.0, context);
                    }
                    budget.charge(path.len(), &text.text)?;
                    rows.push(text.row(path, p, scope, budget)?);
                }
                Site::Branch(i) => {
                    self.regions[*i].visit(p, scope, budget, |branch, key, frame, budget| {
                        if let Some(arm) = p.regions[*i].arms.iter().nth(branch) {
                            let prefix = format!("{path}:{}:{key}", key.len());
                            budget.charge(prefix.len(), &self.regions[*i].subject)?;
                            let next = group(Some(arm));
                            if self.scoped {
                                frame.context = live.enter(
                                    previous,
                                    writes,
                                    context,
                                    prefix.clone(),
                                    frame.value.cloned(),
                                    frame.index,
                                    || {
                                        for (slot, body) in &self.initializers[next] {
                                            let value = exact_core_eval::run(body, p, frame)?;
                                            if !value.conforms(p, p.slot(*slot).ty) {
                                                return Err(Trap::TypeMismatch {
                                                    pc: 0,
                                                    op: exact_plan::Opcode::Return,
                                                });
                                            }
                                            frame.initializing.insert(slot.0, value);
                                        }
                                        Ok(std::mem::take(&mut frame.initializing))
                                    },
                                )?;
                            }
                            let context = frame.context.clone();
                            self.append(
                                next, &prefix, p, frame, &context, previous, writes, live, rows,
                                budget,
                            )?;
                        }
                        Ok(())
                    })?
                }
            }
        }
        Ok(())
    }
}
