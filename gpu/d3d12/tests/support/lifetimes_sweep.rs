//! The lifetime sweep (LLP 1187 D2, completion and retirement): every order of destruction,
//! use and completion over a texture, its view, a buffer and the bind group that names them,
//! and over a surface and the texture it presents, each step followed by a read of what the
//! device holds. After every step: an object destroyed and past the fence value of the last
//! submission up to its destruction holds no allocation and no descriptor slot, whatever
//! still names it; nothing a submission not yet complete can reach is released; and a draw or
//! a present that names a destroyed or detached object is refused before any native call.
use super::*;
use crate::objects::{Group, Texture, View};
use std::rc::Weak;

const SAMPLE_WGSL: &str = "@group(0) @binding(0) var t: texture_2d<f32>;
@group(0) @binding(1) var<uniform> k: vec4f;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = array(vec2f(-1, -1), vec2f(3, -1), vec2f(-1, 3));
    return vec4f(p[i], 0, 1);
}
@fragment fn fs() -> @location(0) vec4f { return textureLoad(t, vec2i(0, 0), 0) * k; }";

/// Every order of `events`.
pub(super) fn orders<T: Copy>(events: &[T]) -> Vec<Vec<T>> {
    if events.len() <= 1 {
        return vec![events.to_vec()];
    }
    let mut out = vec![];
    for i in 0..events.len() {
        let mut rest = events.to_vec();
        let first = rest.remove(i);
        for mut tail in orders(&rest) {
            tail.insert(0, first);
            out.push(tail);
        }
    }
    out
}

fn texture_desc(usage: TextureUsage) -> TextureDesc {
    TextureDesc {
        size: Size {
            width: 4,
            height: 4,
        },
        format: Format::Rgba8Unorm,
        usage,
        samples: SampleCount::One,
        layers: 0,
    }
}

fn frame(commands: Vec<Command>, bytes: Vec<u8>) -> Frame {
    Frame { commands, bytes }
}

/// Submits a frame and returns whether it was committed, and its replies.
fn submit(device: &mut D3d12Device, id: u64, f: &Frame) -> (bool, Vec<Reply>) {
    device.submit(SubmissionId(id), f);
    let replies = device.poll();
    let committed = replies
        .iter()
        .any(|r| r.submission == SubmissionId(id) && matches!(r.body, ReplyBody::Committed));
    (committed, replies)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    DestroyTexture,
    DestroyView,
    DestroyBuffer,
    DestroyGroup,
    Draw,
    Complete,
}

/// What the device holds of one order's objects.
struct Held {
    texture: Weak<Texture>,
    view: Weak<View>,
    target_slot: u32,
    buffer: Weak<crate::ffi::Resource>,
    group: Weak<Group>,
    group_slots: (u32, u32),
}

fn held(device: &D3d12Device, base: u32) -> Held {
    let get = |kind: Kind| {
        device
            .objects
            .get(&(kind as u32, base))
            .expect("live object")
    };
    let (Object::Texture(t), Object::View(v), Object::Buffer(b), Object::Group(g)) = (
        get(Kind::Texture),
        get(Kind::TextureView),
        get(Kind::Buffer),
        get(Kind::BindGroup),
    ) else {
        unreachable!("the order's objects")
    };
    Held {
        texture: Rc::downgrade(t),
        view: Rc::downgrade(v),
        target_slot: v.target.expect("an attachment view"),
        buffer: Rc::downgrade(b),
        group: Rc::downgrade(g),
        group_slots: g.views.expect("a group with views"),
    }
}

/// Runs every order of the six steps on one device; returns each violation, naming its order
/// and step.
pub(super) fn resource_sweep(seed: Seed) -> (usize, Vec<String>) {
    let record = bake(SAMPLE_WGSL, &[vec![]]);
    let mut device = native(Capabilities::default());
    device.register_shaders(vec![record.clone()]).unwrap();
    let mut bytes = b"vsfs".to_vec();
    bytes.extend([0u8; 16]);
    let names = (
        ByteRange {
            offset: 0,
            length: 2,
        },
        ByteRange {
            offset: 2,
            length: 2,
        },
    );
    let shared = frame(
        vec![
            Command::CreateBakedShaderModule(h(0), record.reflection.key, Capabilities::default()),
            Command::CreateBindGroupLayout(
                h(0),
                vec![
                    BindingLayout {
                        binding: 0,
                        visibility: Stages::Fragment,
                        kind: BindingKind::Texture,
                    },
                    BindingLayout {
                        binding: 1,
                        visibility: Stages::Fragment,
                        kind: BindingKind::Uniform,
                    },
                ],
            ),
            Command::CreatePipelineLayout(h(0), vec![h(0)]),
            Command::CreateRenderPipeline(
                h(0),
                PipelineDesc {
                    layout: h(0),
                    shader: h(0),
                    vertex_entry: names.0,
                    fragment_entry: Some(names.1),
                    vertices: vec![],
                    targets: vec![ColorTarget {
                        format: Format::Rgba8Unorm,
                        blend: None,
                        write_mask: 15,
                    }],
                    depth: None,
                    topology: Topology::TriangleList,
                    strip_index: None,
                    samples: SampleCount::One,
                    cull: Cull::None,
                    front: FrontFace::Ccw,
                },
            ),
            Command::CreateTexture(h(1), texture_desc(ATTACHMENT)),
            Command::CreateTextureView(h(1), h(1)),
        ],
        bytes.clone(),
    );
    replay(&mut device, SubmissionId(1), &shared);
    device.seed = seed;
    let steps = [
        Step::DestroyTexture,
        Step::DestroyView,
        Step::DestroyBuffer,
        Step::DestroyGroup,
        Step::Draw,
        Step::Complete,
    ];
    let all = orders(&steps);
    let mut failures = vec![];
    let mut id = 10;
    for (n, order) in all.iter().enumerate() {
        let base = 100 + n as u32;
        let uniform = ByteRange {
            offset: 4,
            length: 16,
        };
        let create = frame(
            vec![
                Command::CreateTexture(
                    h(base),
                    texture_desc(TextureUsage::RENDER_ATTACHMENT | TextureUsage::TEXTURE_BINDING),
                ),
                Command::CreateTextureView(h(base), h(base)),
                Command::CreateBuffer(
                    h(base),
                    BufferDesc {
                        size: 16,
                        usage: BufferUsage::UNIFORM | BufferUsage::COPY_DST,
                    },
                ),
                Command::WriteBuffer {
                    buffer: h(base),
                    offset: 0,
                    bytes: uniform,
                },
                Command::CreateBindGroup(
                    h(base),
                    h(0),
                    vec![
                        Binding {
                            binding: 0,
                            resource: BindingResource::Texture(h(base)),
                        },
                        Binding {
                            binding: 1,
                            resource: BindingResource::Buffer(h(base), 0, 16),
                        },
                    ],
                ),
            ],
            bytes.clone(),
        );
        let draw = frame(
            vec![
                Command::BeginRenderPass(PassDesc {
                    colors: vec![ColorAttachment {
                        view: h(1),
                        resolve: None,
                        load: ColorLoad::Clear([Scalar::new(0.); 4]),
                        store: Store::Store,
                    }],
                    depth: None,
                    reads: vec![h(base)],
                    pass: 0,
                }),
                Command::SetPipeline(h(0)),
                Command::SetBindGroup(0, h(base)),
                Command::Draw(Span { start: 0, end: 3 }, Span { start: 0, end: 1 }),
                Command::EndRenderPass,
            ],
            vec![],
        );
        device.cx().hold(Some(device.serial));
        let (created, replies) = submit(&mut device, id, &create);
        id += 1;
        assert!(created, "order {n}: {replies:?}");
        let objects = held(&device, base);
        let (drawn, replies) = submit(&mut device, id, &draw);
        id += 1;
        assert!(drawn, "order {n}: {replies:?}");
        let mut last_draw = device.serial;
        // Each object's retirement value once destroyed: texture, view, buffer, group.
        let mut destroyed: [Option<u64>; 4] = [None; 4];
        for (k, step) in order.iter().enumerate() {
            let at = format!("order {n} {order:?} step {k} {step:?}");
            let destroy = |kind| frame(vec![Command::Destroy(kind, h(base))], vec![]);
            let slot = match step {
                Step::DestroyTexture => Some((0, Kind::Texture)),
                Step::DestroyView => Some((1, Kind::TextureView)),
                Step::DestroyBuffer => Some((2, Kind::Buffer)),
                Step::DestroyGroup => Some((3, Kind::BindGroup)),
                _ => None,
            };
            if let Some((which, kind)) = slot {
                let (ok, replies) = submit(&mut device, id, &destroy(kind));
                id += 1;
                if !ok {
                    failures.push(format!("{at}: destroy refused: {replies:?}"));
                }
                destroyed[which] = Some(device.serial);
            }
            if *step == Step::Draw {
                #[cfg(debug_assertions)]
                let lists = device.counters().command_lists;
                let (ok, replies) = submit(&mut device, id, &draw);
                id += 1;
                let expected = destroyed.iter().all(Option::is_none);
                if ok != expected {
                    failures.push(format!(
                        "{at}: draw {} with {destroyed:?} destroyed: {replies:?}",
                        if ok { "accepted" } else { "refused" }
                    ));
                }
                #[cfg(debug_assertions)]
                if !ok && device.counters().command_lists != lists {
                    failures.push(format!("{at}: a refused draw made a native call"));
                }
                if ok {
                    last_draw = device.serial;
                }
            }
            if *step == Step::Complete {
                device.cx().hold(None);
                device.wait_idle().unwrap();
                device.poll();
                device.cx().hold(Some(device.serial));
            }
            let done = device.completed;
            let slots = device.slots.borrow();
            let released = [
                objects.texture.upgrade().is_none(),
                objects.view.upgrade().is_none() && slots.rtv.free(objects.target_slot, 1),
                objects.buffer.upgrade().is_none(),
                objects.group.upgrade().is_none()
                    && slots
                        .views
                        .free(objects.group_slots.0, objects.group_slots.1),
            ];
            for (which, name) in ["texture", "view", "buffer", "group"].iter().enumerate() {
                if destroyed[which].is_some_and(|retire| retire <= done) && !released[which] {
                    failures.push(format!(
                        "{at}: the {name} is held past its fence value {:?} (completed {done})",
                        destroyed[which]
                    ));
                }
            }
            // The last draw reads the texture, the buffer and the group's slots.
            if last_draw > done {
                for (which, name) in [(0, "texture"), (2, "buffer"), (3, "group")] {
                    if released[which] {
                        failures.push(format!(
                            "{at}: the {name} was released while draw {last_draw} may read it (completed {done})"
                        ));
                    }
                }
            }
        }
        device.cx().hold(None);
        device.wait_idle().unwrap();
        device.poll();
    }
    device.seed = Seed::None;
    assert_clean(device, "resource sweep");
    (all.len(), failures)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SurfaceStep {
    PresentA,
    PresentB,
    DestroyTarget,
    Detach,
    Complete,
}

/// Runs every order of five steps over a surface and the texture it presents.
pub(super) fn surface_sweep() -> (usize, Vec<String>) {
    let mut device = native(Capabilities::default());
    device.wait_limit = Duration::from_millis(30);
    let steps = [
        SurfaceStep::PresentA,
        SurfaceStep::PresentB,
        SurfaceStep::DestroyTarget,
        SurfaceStep::Detach,
        SurfaceStep::Complete,
    ];
    let all = orders(&steps);
    let mut failures = vec![];
    let mut id = 10;
    let mut double = false;
    for (n, order) in all.iter().enumerate() {
        let surface = SurfaceId(1000 + n as u32);
        let base = 2000 + n as u32;
        let extent = Size {
            width: 8,
            height: 8,
        };
        double =
            super::present::attach_as(&mut device, surface, extent, Format::Rgba8Unorm).unwrap();
        let create = frame(
            vec![
                Command::CreateTexture(
                    h(base),
                    TextureDesc {
                        size: Size {
                            width: 8,
                            height: 8,
                        },
                        ..texture_desc(ATTACHMENT)
                    },
                ),
                Command::CreateTextureView(h(base), h(base)),
            ],
            vec![],
        );
        replay(&mut device, SubmissionId(id), &create);
        id += 1;
        let target = match device.objects.get(&(Kind::Texture as u32, base)) {
            Some(Object::Texture(t)) => Rc::downgrade(t),
            _ => unreachable!("the target"),
        };
        let present = frame(
            vec![
                Command::BeginRenderPass(PassDesc {
                    colors: vec![ColorAttachment {
                        view: h(base),
                        resolve: None,
                        load: ColorLoad::Clear([Scalar::new(1.); 4]),
                        store: Store::Store,
                    }],
                    depth: None,
                    reads: vec![],
                    pass: 0,
                }),
                Command::EndRenderPass,
                Command::Present {
                    target: PresentTarget::Surface {
                        surface,
                        texture: h(base),
                    },
                },
            ],
            vec![],
        );
        device.cx().hold(Some(device.serial));
        let (mut destroyed, mut detached, mut last_present) = (None, false, 0);
        crate::present::RELEASED.with(|r| r.borrow_mut().clear());
        for (k, step) in order.iter().enumerate() {
            let at = format!("order {n} {order:?} step {k} {step:?}");
            match step {
                SurfaceStep::PresentA | SurfaceStep::PresentB => {
                    let (ok, replies) = submit(&mut device, id, &present);
                    id += 1;
                    let expected = destroyed.is_none() && !detached;
                    if ok != expected {
                        failures.push(format!(
                            "{at}: present {ok} expected {expected}: {replies:?}"
                        ));
                    }
                    if ok {
                        last_present = device.serial;
                    }
                }
                SurfaceStep::DestroyTarget => {
                    let destroy = frame(vec![Command::Destroy(Kind::Texture, h(base))], vec![]);
                    let (ok, _) = submit(&mut device, id, &destroy);
                    id += 1;
                    assert!(ok, "{at}");
                    destroyed = Some(device.serial);
                }
                SurfaceStep::Detach => {
                    let unfinished = last_present > device.completed;
                    let result = device.detach_surface(surface);
                    detached = result.is_ok();
                    if result.is_ok() == unfinished {
                        failures.push(format!(
                            "{at}: detach {result:?} with its last present {last_present} (completed {})",
                            device.completed
                        ));
                    }
                }
                SurfaceStep::Complete => {
                    device.cx().hold(None);
                    device.wait_idle().unwrap();
                    device.poll();
                    device.cx().hold(Some(device.serial));
                }
            }
            let done = device.completed;
            let released = crate::present::RELEASED.with(|r| r.borrow().contains(&surface.0));
            if released != detached {
                failures.push(format!(
                    "{at}: surface released {released}, detached {detached}"
                ));
            }
            if destroyed.is_some_and(|retire| retire <= done) && target.upgrade().is_some() {
                failures.push(format!("{at}: the target is held past its fence value"));
            }
            if last_present > done && target.upgrade().is_none() {
                failures.push(format!(
                    "{at}: the target was released while present {last_present} may read it"
                ));
            }
        }
        device.cx().hold(None);
        device.wait_idle().unwrap();
        device.poll();
        if !detached {
            let s = &device.surfaces[&surface.0];
            let mut credits = s.owed;
            while s.chain.acquire(50) {
                credits += 1;
            }
            if credits != 2 {
                failures.push(format!(
                    "order {n} {order:?}: {credits} frame-latency credits left"
                ));
            }
            device.detach_surface(surface).unwrap();
        }
        if destroyed.is_none() {
            let destroy = frame(vec![Command::Destroy(Kind::Texture, h(base))], vec![]);
            submit(&mut device, id, &destroy);
            id += 1;
        }
    }
    eprintln!(
        "surface sweep path: {}",
        if double { "double" } else { "DXGI" }
    );
    assert_clean(device, "surface sweep");
    (all.len(), failures)
}

/// Every order of destroying the texture, its view, the buffer and the group, a draw with
/// the group and completion, after a first draw: 720 orders. Seeded: groups that hold the
/// textures and buffers they name, and groups that hold the views, are each found.
#[test]
fn lifetime_sweep_over_resources() {
    let _serial = serial();
    let (orders, failures) = resource_sweep(Seed::None);
    eprintln!("{orders} orders, {} violations", failures.len());
    for f in failures.iter().take(12) {
        eprintln!("  {f}");
    }
    assert!(failures.is_empty(), "{} violations", failures.len());
    for seed in [Seed::GroupsHoldWhatTheyName, Seed::GroupsHoldViews] {
        let (_, failures) = resource_sweep(seed);
        eprintln!(
            "{seed:?}: {} violations, first {:?}",
            failures.len(),
            failures.first()
        );
        assert!(!failures.is_empty(), "{seed:?} passed the sweep");
    }
}

/// Every order of two presents, destroying the presented texture, detaching and completion:
/// 120 orders.
#[test]
fn lifetime_sweep_over_a_surface() {
    let _serial = serial();
    let (orders, failures) = surface_sweep();
    eprintln!("{orders} orders, {} violations", failures.len());
    for f in failures.iter().take(12) {
        eprintln!("  {f}");
    }
    assert!(failures.is_empty(), "{} violations", failures.len());
}
