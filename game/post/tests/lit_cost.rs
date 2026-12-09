#![cfg(debug_assertions)]
use crate::lit_scene;
use exact_game_core::{Settings, Size, View, ViewId};
use exact_game_post::Post;
use exact_game_render_core::*;
use exact_gpu_device::Capabilities;
use std::{cell::Cell, rc::Rc};
struct Counted {
    post: Post,
    calls: Rc<Cell<u64>>,
    repeat: u64,
}
impl Producer for Counted {
    fn register(&mut self, r: &mut Registrar<'_>) {
        self.post.register(r);
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        self.post.sync(c, out);
    }
    fn scene(&mut self, view: ViewId, linear: bool) {
        for _ in 0..self.repeat {
            self.calls.set(self.calls.get() + 1);
            self.post.scene(view, linear);
        }
    }
    fn schedule(
        &mut self,
        v: ViewId,
        p: [u32; 2],
        r: bool,
        s: bool,
        has_hud: bool,
    ) -> Option<Vec<ScheduledPass>> {
        self.post.schedule(v, p, r, s, has_hud)
    }
    fn view_moving(&self, v: ViewId) -> bool {
        self.post.view_moving(v)
    }
    fn forget_view(&mut self, v: ViewId) {
        self.post.forget_view(v);
    }
    fn draw(&self, r: Role, p: &mut Pass<'_>) {
        self.post.draw(r, p);
    }
    fn report(&self, v: &ViewMath, o: &mut Reported<'_>) {
        self.post.report(v, o);
    }
}
// One configuration per new view; repeated syncs configure none. The bound is
// independent of retained views, at 8 and 64 views, including sparse view ids.
fn law(repeat: u64) -> Result<(), String> {
    for n in [8, 64] {
        let (mut sim, _, _) = lit_scene::prepare::<true>(false);
        let calls = Rc::new(Cell::new(0));
        let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
        renderer.add(Counted {
            post: Post::builtins().lit(),
            calls: calls.clone(),
            repeat,
        });
        let mut views: Vec<_> = (0..n)
            .map(|i| {
                View::new(
                    ViewId(i * 17),
                    Size {
                        width: 32.0,
                        height: 32.0,
                    },
                    1.0,
                )
                .lit()
            })
            .collect();
        renderer.advance(
            &mut sim,
            &mut views.iter_mut().collect::<Vec<_>>(),
            0,
            &Settings::default(),
        );
        let initial = calls.get();
        renderer.sync(&sim, &views.iter().collect::<Vec<_>>());
        let retained = calls.get() - initial;
        eprintln!("views={n} configured={initial} retained={retained}");
        if initial != n as u64 || retained != 0 {
            return Err(format!("view configuration: {initial}, {retained}"));
        }
    }
    Ok(())
}
#[test]
fn configuration_follows_new_views() {
    law(1).unwrap();
}
#[test]
fn seeded_excess_configuration_is_refused() {
    assert!(law(2).unwrap_err().contains("view configuration"));
}
