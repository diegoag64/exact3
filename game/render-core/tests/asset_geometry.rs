use exact_game_render_core::*;
use exact_gpu_device::{BufferUsage, Capabilities, Command};
use std::{cell::RefCell, rc::Rc};

type Kept = Rc<RefCell<Option<(GeometryId, PayloadId)>>>;
struct Reserved(Kept);
impl Producer for Reserved {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("reserved");
        r.payload(16);
        let p = r.payload_record(&[0; 16]);
        let g = r.geometry_capacity(&[VertexFormat::Float32x3], 3, 3);
        *self.0.borrow_mut() = Some((g, p));
        r.shader("@vertex fn v(@location(0) p:vec3f)->@builtin(position) vec4f{return vec4f(p,1);}@fragment fn f()->@location(0) vec4f{return vec4f(1);}");
        r.pipeline(Pipeline::new(Role::Color, "v", &[VertexFormat::Float32x3]).fragment("f"));
    }
    fn sync(&mut self, _: &Changes<'_>, _: &mut Records<'_>) {}
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}

#[test]
fn capacity_is_not_uploaded_until_arrival_and_replays_afterwards() {
    let ids = Kept::default();
    let mut r = Renderer::new(Capabilities::default(), 1, 17);
    r.add(Reserved(ids.clone()));
    let (g, p) = ids.borrow().unwrap();
    r.write_payload(p, &[1; 16]);
    let initial = r.upload();
    let vertex = initial
        .commands
        .iter()
        .find_map(|c| match c {
            Command::CreateBuffer(h, d) if d.usage.contains(BufferUsage::VERTEX) => Some(*h),
            _ => None,
        })
        .unwrap();
    assert!(!initial
        .commands
        .iter()
        .any(|c| matches!(c, Command::WriteBuffer { buffer,.. } if *buffer == vertex)));
    let vertices = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    r.write_vertices(g, 0, &vertices);
    r.write_indices(g, 0, &[0, 1, 2]);
    let frame = r.upload();
    assert!(frame.commands.iter().any(|c| matches!(c, Command::WriteBuffer { buffer,bytes,.. } if *buffer == vertex && bytes.length == 36)));
    assert!(r.upload().commands.is_empty());
    r.rebuild(2);
    let replay = r.upload();
    assert!(replay
        .commands
        .iter()
        .any(|c| matches!(c, Command::WriteBuffer { bytes,.. } if bytes.length == 36)));
}

#[test]
fn a_rebuild_during_arrival_replays_only_the_ranges_that_arrived() {
    let ids = Kept::default();
    let mut r = Renderer::new(Capabilities::default(), 1, 18);
    r.add(Reserved(ids.clone()));
    let (g, _) = ids.borrow().unwrap();
    r.write_vertices(g, 1, &[0; 12]);
    r.upload();
    r.rebuild(2);
    let frame = r.upload();
    let vertex = frame
        .commands
        .iter()
        .find_map(|c| match c {
            Command::CreateBuffer(h, d) if d.usage.contains(BufferUsage::VERTEX) => Some(*h),
            _ => None,
        })
        .unwrap();
    let writes: Vec<_> = frame
        .commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteBuffer {
                buffer,
                offset,
                bytes,
            } if *buffer == vertex => Some((*offset, bytes.length)),
            _ => None,
        })
        .collect();
    assert_eq!(writes, [(12, 12)]);
}
