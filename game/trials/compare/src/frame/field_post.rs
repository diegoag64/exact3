//! The field's lit scene draws with a finite reversed-depth colour projection.
use exact_game_core::{Camera, ViewId};
use exact_game_post::Post;
use exact_game_render_core::*;
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Default)]
pub struct FieldCamera(Rc<Cell<[f32; 16]>>);
impl FieldCamera {
    pub fn sample(&self, camera: &Camera, size: [u32; 2]) {
        let mut m = *ViewMath::of(camera, size).matrix();
        // Convert infinite reversed Z (near/w) to finite reversed Z.
        let (near, far) = (0.1, 400.);
        for col in m.chunks_exact_mut(4) {
            col[2] = (far * col[2] - near * col[3]) / (far - near);
        }
        self.0.set(m);
    }
}

pub struct FieldPost {
    post: Post,
    camera: FieldCamera,
    schedule: Vec<ScheduledPass>,
}

impl FieldPost {
    pub fn new(camera: FieldCamera) -> Self {
        Self {
            post: Post::builtins().lit(),
            camera,
            schedule: Vec::new(),
        }
    }
}

impl Producer for FieldPost {
    fn register(&mut self, r: &mut Registrar<'_>) {
        self.post.register(r);
    }
    fn scene(&mut self, id: ViewId, linear: bool) {
        self.post.scene(id, linear);
    }
    fn sync(&mut self, c: &Changes<'_>, r: &mut Records<'_>) {
        self.post.sync(c, r);
    }
    fn draw(&self, role: Role, p: &mut Pass<'_>) {
        self.post.draw(role, p);
    }
    fn report(&self, v: &ViewMath, r: &mut Reported<'_>) {
        self.post.report(v, r);
    }
    fn schedule(
        &mut self,
        id: ViewId,
        size: [u32; 2],
        reversed: bool,
        skipped: bool,
    ) -> Option<Vec<ScheduledPass>> {
        if let Some(passes) = self.post.schedule(id, size, reversed, skipped) {
            self.schedule = passes;
        }
        let mut schedule = self.schedule.clone();
        let scene = schedule
            .iter_mut()
            .find(|p| matches!(p.target, PassTarget::Linear(..)))
            .expect("the field needs its linear colour pass");
        scene.camera = PassCamera::Matrix(self.camera.0.get());
        Some(schedule)
    }
}
