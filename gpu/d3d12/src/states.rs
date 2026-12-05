//! The resource-state tracker (LLP 1187 D2, hazards and barriers): a pure function of a frame,
//! what its handles name and the states the last accepted frame left.
//!
//! Each texture subresource (mip and layer, numbered as Direct3D 12 numbers them) keeps its
//! state across frames. A state is one write (render target, depth write, copy or resolve
//! destination, or common) or the union of every read since the last write, so the barrier
//! before a write names every read it waits on. A read takes the narrowest state its use
//! needs: a uniform or vertex buffer the vertex-and-constant state, an index buffer the index
//! state, a sampled texture or storage buffer the pixel or non-pixel shader resource state by
//! its binding's visibility, a copy or readback the copy-source state, a resolve the
//! resolve-source state. A write in the state it is already in takes no barrier: legacy
//! barriers have no transition between equal states, and this interface has no unordered
//! access, whose writes alone need one.
//!
//! Buffers decay to the common state when the list that used them completes, and a buffer in
//! the common state is promoted implicitly to its first use, as Direct3D 12 documents for
//! buffers, so a buffer's first use in a frame takes no barrier and no buffer state outlives
//! its frame. Textures are never promoted, so they never decay: each moves explicitly. A
//! surface's back buffer starts each frame in the present state and returns to it at the end.
//!
//! Barriers are batched, one call at each transition point. A pass's point, at its beginning,
//! moves its attachments and everything its draws read through groups, vertex and index
//! buffers; a pass's
//! end has one point before its resolves and one before its discards' clears; outside passes,
//! a run of uploads, copies, readbacks and presents shares one point until a command needs a
//! barrier on what an earlier command of the run used.
use exact_gpu_device::*;
use std::collections::{BTreeMap, BTreeSet};
use windows::Win32::Graphics::Direct3D12::*;

pub(crate) type State = D3D12_RESOURCE_STATES;

pub(crate) const COMMON: State = D3D12_RESOURCE_STATE_COMMON;
pub(crate) const RENDER_TARGET: State = D3D12_RESOURCE_STATE_RENDER_TARGET;
pub(crate) const DEPTH_WRITE: State = D3D12_RESOURCE_STATE_DEPTH_WRITE;
pub(crate) const COPY_DEST: State = D3D12_RESOURCE_STATE_COPY_DEST;
pub(crate) const COPY_SOURCE: State = D3D12_RESOURCE_STATE_COPY_SOURCE;
pub(crate) const RESOLVE_DEST: State = D3D12_RESOURCE_STATE_RESOLVE_DEST;
pub(crate) const RESOLVE_SOURCE: State = D3D12_RESOURCE_STATE_RESOLVE_SOURCE;
pub(crate) const VERTEX_OR_CONSTANT: State = D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER;
pub(crate) const INDEX: State = D3D12_RESOURCE_STATE_INDEX_BUFFER;
pub(crate) const INDIRECT: State = D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT;
pub(crate) const NON_PIXEL: State = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
pub(crate) const PIXEL: State = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;

/// The read-only states, which combine.
const READS: i32 = VERTEX_OR_CONSTANT.0
    | INDEX.0
    | NON_PIXEL.0
    | PIXEL.0
    | INDIRECT.0
    | COPY_SOURCE.0
    | RESOLVE_SOURCE.0
    | D3D12_RESOURCE_STATE_DEPTH_READ.0;

fn read(state: State) -> bool {
    state.0 != 0 && state.0 & !READS == 0
}

/// The state a binding of `kind` visible to `stages` reads its resource in.
pub(crate) fn binding(kind: BindingKind, stages: Stages) -> State {
    if kind == BindingKind::Uniform {
        return VERTEX_OR_CONSTANT;
    }
    match stages {
        Stages::Vertex | Stages::Compute => NON_PIXEL,
        Stages::Fragment => PIXEL,
        Stages::VertexFragment => NON_PIXEL | PIXEL,
    }
}

/// A tracked resource: a buffer or a texture by handle index, or an attached surface's
/// current back buffer by surface identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Res {
    Buffer(u32),
    Texture(u32),
    Surface(u32),
}

/// One transition, of one subresource or, when `sub` is `None`, of every subresource.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Barrier {
    pub res: Res,
    pub sub: Option<u32>,
    pub before: State,
    pub after: State,
}

/// Where a batch is recorded: before the command at an index, at the end of the pass closed
/// at an index (before its resolves, or before its discards' clears), or after the frame's
/// last command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Point {
    Before(u32),
    Resolve(u32),
    Discard(u32),
    End,
}

/// What the tracker reads of the objects a frame's handles name, staged in it or live.
pub(crate) trait Catalog {
    /// A texture's mip levels and array layers (at least one each).
    fn subresources(&self, texture: u32) -> (u32, u32);
    /// The texture a view shows.
    fn view(&self, view: u32) -> u32;
    /// What a bind group's descriptors read, each in the state its binding reads it in.
    fn group(&self, group: u32) -> Vec<(Res, State)>;
    /// Whether the frame acquired a back buffer of a surface it presents.
    fn presents(&self, surface: u32) -> bool;
    /// A pipeline's group slots and vertex buffer slots.
    fn pipeline(&self, pipeline: u32) -> (u32, u32);
}

/// Each texture's subresource states at the end of the last accepted frame.
pub(crate) type Committed = BTreeMap<u32, Vec<State>>;

/// A frame's barrier batches in recording order, and the texture states to commit when the
/// frame is accepted (`None` for a texture the frame destroys).
#[derive(Debug, Default)]
pub(crate) struct Plan {
    pub batches: Vec<(Point, Vec<Barrier>)>,
    pub textures: BTreeMap<u32, Option<Vec<State>>>,
}

impl Plan {
    /// Moves the frame's texture states into `committed`.
    pub fn commit(self, committed: &mut Committed) {
        for (index, states) in self.textures {
            match states {
                Some(states) => committed.insert(index, states),
                None => committed.remove(&index),
            };
        }
    }
}

/// The rule the tracker keeps, or one seeded defect a check must refuse.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Rule {
    #[default]
    Kept,
    /// Drops every barrier into the copy-source state.
    DropCopySource,
    /// Moves a texture with one barrier for every subresource, from its first subresource's
    /// state, whenever any of them moves.
    WholeResource,
    /// Emits no barrier before a write that follows reads.
    UnorderedWrite,
    /// Replaces the reads since the last write with the newest, instead of keeping them all.
    ReplaceReads,
    /// Leaves each presented back buffer out of the present state at the frame's end.
    KeepBackBuffer,
}

/// Which subresources a use touches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Subs {
    One(u32),
    All,
}

type Use = (Res, Subs, State);

struct Run {
    start: u32,
    barriers: Vec<Barrier>,
    used: BTreeSet<(Res, u32)>,
}

struct Planner<'a, C> {
    catalog: &'a C,
    committed: &'a Committed,
    rule: Rule,
    textures: BTreeMap<u32, Option<Vec<State>>>,
    /// Buffers used in this frame; one absent is in the common state, unpromoted.
    buffers: BTreeMap<u32, State>,
    surfaces: BTreeMap<u32, State>,
    batches: Vec<(Point, Vec<Barrier>)>,
    run: Option<Run>,
}

/// Derives a frame's barriers and the states it leaves. Shared validation has accepted the
/// frame, so every handle it names resolves through `catalog`.
pub(crate) fn plan(
    frame: &Frame,
    catalog: &impl Catalog,
    committed: &Committed,
    rule: Rule,
) -> Plan {
    let mut p = Planner {
        catalog,
        committed,
        rule,
        textures: BTreeMap::new(),
        buffers: BTreeMap::new(),
        surfaces: BTreeMap::new(),
        batches: vec![],
        run: None,
    };
    let mut pass: Option<&PassDesc> = None;
    for (i, c) in frame.commands.iter().enumerate() {
        let i = i as u32;
        let texture = |h: &Handle<Texture>, sub, state| (Res::Texture(h.index), sub, state);
        match c {
            Command::CreateTexture(h, _) | Command::CreateMipTexture(h, ..) => {
                let count = p.count(Res::Texture(h.index));
                p.textures
                    .insert(h.index, Some(vec![COMMON; count as usize]));
            }
            Command::Destroy(Kind::Texture, h) => {
                p.textures.insert(h.index, None);
            }
            Command::WriteBuffer { buffer, bytes, .. } if bytes.length != 0 => {
                p.transfer(i, &[(Res::Buffer(buffer.index), Subs::One(0), COPY_DEST)]);
            }
            Command::WriteTexture(h, _, _, _, layer)
            | Command::WriteTextureMip(h, _, _, _, layer, _) => {
                let mip = match c {
                    Command::WriteTextureMip(.., mip) => *mip,
                    _ => 0,
                };
                let (levels, _) = catalog.subresources(h.index);
                let sub = Subs::One(mip + layer * levels);
                p.transfer(i, &[texture(h, sub, COPY_DEST)]);
            }
            Command::CopyTexture { source, target, .. } => p.transfer(
                i,
                &[
                    texture(source, Subs::One(0), COPY_SOURCE),
                    texture(target, Subs::One(0), COPY_DEST),
                ],
            ),
            Command::ReadTexture { texture: h, .. } => {
                p.transfer(i, &[texture(h, Subs::One(0), COPY_SOURCE)]);
            }
            // A shared texture is left in the common state, the one another queue, device
            // or API takes it in.
            Command::Present {
                target: PresentTarget::SharedTexture(h),
            } => p.transfer(i, &[texture(h, Subs::All, COMMON)]),
            Command::Present {
                target:
                    PresentTarget::Surface {
                        surface,
                        texture: h,
                    },
            } if catalog.presents(surface.0) => p.transfer(
                i,
                &[
                    texture(h, Subs::One(0), COPY_SOURCE),
                    (Res::Surface(surface.0), Subs::One(0), COPY_DEST),
                ],
            ),
            Command::BeginRenderPass(desc) => {
                p.close();
                let uses = p.pass_uses(&frame.commands[i as usize + 1..], desc);
                let barriers = p.apply(&uses);
                p.push(Point::Before(i), barriers);
                pass = Some(desc);
            }
            Command::EndRenderPass => {
                let desc = pass.take().expect("validated pass");
                p.end_pass(i, desc);
            }
            _ => {}
        }
    }
    p.close();
    let presented: Vec<Use> = p
        .surfaces
        .iter()
        .filter(|(_, state)| **state != COMMON)
        .map(|(id, _)| (Res::Surface(*id), Subs::One(0), COMMON))
        .collect();
    let barriers = p.apply(&presented);
    if rule != Rule::KeepBackBuffer {
        p.push(Point::End, barriers);
    }
    Plan {
        batches: p.batches,
        textures: p.textures,
    }
}

impl<C: Catalog> Planner<'_, C> {
    fn count(&self, res: Res) -> u32 {
        match res {
            Res::Texture(index) => {
                let (levels, layers) = self.catalog.subresources(index);
                levels * layers
            }
            Res::Buffer(_) | Res::Surface(_) => 1,
        }
    }

    fn push(&mut self, point: Point, barriers: Vec<Barrier>) {
        if !barriers.is_empty() {
            self.batches.push((point, barriers));
        }
    }

    /// Ends the open run, recording its batch at its first command.
    fn close(&mut self) {
        if let Some(run) = self.run.take() {
            self.push(Point::Before(run.start), run.barriers);
        }
    }

    /// The state a subresource is in, or `None` for a buffer not yet promoted this frame.
    fn current(&self, res: Res, sub: u32) -> Option<State> {
        match res {
            Res::Buffer(index) => self.buffers.get(&index).copied(),
            Res::Surface(id) => Some(self.surfaces.get(&id).copied().unwrap_or(COMMON)),
            Res::Texture(index) => Some(match self.textures.get(&index) {
                Some(Some(states)) => states[sub as usize],
                Some(None) => COMMON,
                None => self
                    .committed
                    .get(&index)
                    .map_or(COMMON, |states| states[sub as usize]),
            }),
        }
    }

    fn set(&mut self, res: Res, sub: u32, state: State) {
        match res {
            Res::Buffer(index) => {
                self.buffers.insert(index, state);
            }
            Res::Surface(id) => {
                self.surfaces.insert(id, state);
            }
            Res::Texture(index) => {
                let count = self.count(res) as usize;
                let committed = self.committed.get(&index);
                let states = self
                    .textures
                    .entry(index)
                    .or_insert_with(|| {
                        Some(committed.cloned().unwrap_or_else(|| vec![COMMON; count]))
                    })
                    .get_or_insert_with(|| vec![COMMON; count]);
                states[sub as usize] = state;
            }
        }
    }

    /// The state a use moves a subresource to, or `None` when it needs no barrier.
    fn next(&self, current: State, need: State) -> Option<State> {
        if read(need) {
            if !read(current) {
                Some(need)
            } else if current.0 & need.0 == need.0 {
                None
            } else if self.rule == Rule::ReplaceReads {
                Some(need)
            } else {
                Some(current | need)
            }
        } else {
            (current != need).then_some(need)
        }
    }

    /// Records one subresource's use and returns its transition, if it needs one.
    fn enter(&mut self, res: Res, sub: u32, need: State) -> Option<(State, State)> {
        let Some(current) = self.current(res, sub) else {
            self.set(res, sub, need);
            return None;
        };
        let after = self.next(current, need)?;
        self.set(res, sub, after);
        let dropped = match self.rule {
            Rule::DropCopySource => after.0 & COPY_SOURCE.0 != 0,
            Rule::UnorderedWrite => !read(need) && read(current),
            _ => false,
        };
        (!dropped).then_some((current, after))
    }

    fn subs(&self, res: Res, subs: Subs) -> std::ops::Range<u32> {
        match subs {
            Subs::One(sub) => sub..sub + 1,
            Subs::All => 0..self.count(res),
        }
    }

    /// Applies uses that share one transition point: reads of one subresource combine, and
    /// a resource whose every subresource takes one transition takes it in one barrier.
    fn apply(&mut self, uses: &[Use]) -> Vec<Barrier> {
        let mut needs = BTreeMap::<(Res, u32), State>::new();
        for &(res, subs, need) in uses {
            for sub in self.subs(res, subs) {
                needs
                    .entry((res, sub))
                    .and_modify(|n| {
                        // Reads combine; a write, which comes first, is kept.
                        if read(*n) && read(need) {
                            *n |= need;
                        }
                    })
                    .or_insert(need);
            }
        }
        let mut moved = BTreeMap::<Res, Vec<(u32, State, State)>>::new();
        for ((res, sub), need) in needs {
            if let Some((before, after)) = self.enter(res, sub, need) {
                moved.entry(res).or_default().push((sub, before, after));
            }
        }
        let mut out = vec![];
        for (res, list) in moved {
            let (_, before, after) = list[0];
            let whole = list.len() as u32 == self.count(res)
                && list.iter().all(|&(_, b, a)| (b, a) == (before, after));
            if whole || self.rule == Rule::WholeResource {
                out.push(Barrier {
                    res,
                    sub: None,
                    before,
                    after,
                });
            } else {
                out.extend(list.into_iter().map(|(sub, before, after)| Barrier {
                    res,
                    sub: Some(sub),
                    before,
                    after,
                }));
            }
        }
        out
    }

    /// Adds one command outside a pass to the open run, first ending the run when the
    /// command needs a barrier on a subresource an earlier command of the run used.
    fn transfer(&mut self, at: u32, uses: &[Use]) {
        let conflict = self.run.as_ref().is_none_or(|run| {
            uses.iter().any(|&(res, subs, need)| {
                self.subs(res, subs).any(|sub| {
                    run.used.contains(&(res, sub))
                        && self
                            .current(res, sub)
                            .is_some_and(|current| self.next(current, need).is_some())
                })
            })
        });
        if conflict {
            self.close();
            self.run = Some(Run {
                start: at,
                barriers: vec![],
                used: BTreeSet::new(),
            });
        }
        let barriers = self.apply(uses);
        let mut used = vec![];
        for &(res, subs, _) in uses {
            used.extend(self.subs(res, subs).map(|sub| (res, sub)));
        }
        let run = self.run.as_mut().expect("opened above");
        run.barriers.extend(barriers);
        run.used.extend(used);
    }

    /// Every use of a pass, read from its description and its commands up to its end.
    fn pass_uses(&self, rest: &[Command], desc: &PassDesc) -> Vec<Use> {
        let attachment = |view: u32, state| {
            let texture = self.catalog.view(view);
            (Res::Texture(texture), Subs::One(0), state)
        };
        let mut uses: Vec<Use> = desc
            .colors
            .iter()
            .map(|a| attachment(a.view.index, RENDER_TARGET))
            .collect();
        uses.extend(
            desc.depth
                .as_ref()
                .map(|a| attachment(a.view.index, DEPTH_WRITE)),
        );
        let buffer = |index: u32, state| (Res::Buffer(index), Subs::One(0), state);
        // What is bound, read only by the draws that use it: a group the pipeline's layout
        // takes, a vertex buffer at a slot its layouts take, the index buffer of an indexed
        // draw. A group or buffer set and never drawn with is never read, and shared
        // validation holds only what a draw reads to the frame's resources.
        let (mut pipeline, mut groups, mut vertices, mut index) =
            (None, BTreeMap::new(), BTreeMap::new(), None);
        for c in rest {
            let indexed = match c {
                Command::EndRenderPass => break,
                Command::SetPipeline(h) => {
                    pipeline = Some(self.catalog.pipeline(h.index));
                    continue;
                }
                Command::SetBindGroup(slot, g) => {
                    groups.insert(*slot, g.index);
                    continue;
                }
                Command::SetVertexBuffer(slot, h, ..) => {
                    vertices.insert(*slot, h.index);
                    continue;
                }
                Command::SetIndexBuffer(h, ..) => {
                    index = Some(h.index);
                    continue;
                }
                Command::Draw(..) => false,
                Command::DrawIndexed(..) => true,
                Command::DrawIndirect(h, _) => {
                    uses.push(buffer(h.index, INDIRECT));
                    false
                }
                Command::DrawIndexedIndirect(h, _) => {
                    uses.push(buffer(h.index, INDIRECT));
                    true
                }
                _ => continue,
            };
            let (layout_groups, layout_vertices) = pipeline.expect("validated pipeline");
            for g in groups.range(..layout_groups).map(|(_, g)| *g) {
                for (res, state) in self.catalog.group(g) {
                    let subs = match res {
                        Res::Texture(_) => Subs::All,
                        _ => Subs::One(0),
                    };
                    uses.push((res, subs, state));
                }
            }
            for b in vertices.range(..layout_vertices).map(|(_, b)| *b) {
                uses.push(buffer(b, VERTEX_OR_CONSTANT));
            }
            if indexed {
                uses.push(buffer(index.expect("validated index buffer"), INDEX));
            }
        }
        uses
    }

    /// The two points a pass's end has: its resolves, then its discards' clears.
    fn end_pass(&mut self, at: u32, desc: &PassDesc) {
        let view = |v: &Handle<TextureView>| Res::Texture(self.catalog.view(v.index));
        let mut resolves = vec![];
        for a in &desc.colors {
            if let Some(target) = &a.resolve {
                resolves.push((view(&a.view), Subs::One(0), RESOLVE_SOURCE));
                resolves.push((view(target), Subs::One(0), RESOLVE_DEST));
            }
        }
        let barriers = self.apply(&resolves);
        self.push(Point::Resolve(at), barriers);
        let mut discards: Vec<Use> = desc
            .colors
            .iter()
            .filter(|a| a.store == Store::Discard)
            .map(|a| (view(&a.view), Subs::One(0), RENDER_TARGET))
            .collect();
        discards.extend(
            desc.depth
                .iter()
                .filter(|a| a.store == Store::Discard)
                .map(|a| (view(&a.view), Subs::One(0), DEPTH_WRITE)),
        );
        let barriers = self.apply(&discards);
        self.push(Point::Discard(at), barriers);
    }
}
