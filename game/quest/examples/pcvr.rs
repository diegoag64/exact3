//! A small tracking scene. Pull a trigger for a pulse and press Menu to exit.
#[cfg(not(windows))]
fn main() {
    eprintln!("The PC VR example targets Windows.");
}
#[cfg(windows)]
fn main() -> exact_game_quest::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--sim") {
        return exact_game_quest::pcvr::simulator::run::<demo::Room>(
            &std::env::args().skip(2).collect::<Vec<_>>(),
        );
    }
    if std::env::args().any(|s| s == "--probe") {
        return exact_game_quest::pcvr::probe();
    }
    exact_game_quest::pcvr::run::<demo::Room>()
}

#[cfg(windows)]
mod demo {
    use exact_game_quest::{
        glow::Context,
        scene::{camera, Draw, Renderer},
        xr, Game, Result,
    };
    use exact_game_xr::{XrButton, XrInput};
    use glam::{Mat4, Quat, Vec3};
    pub struct Room {
        renderer: Renderer,
        cube: usize,
        draws: Vec<Draw>,
        held: [bool; 2],
        exit: bool,
        origin: Option<Mat4>,
    }
    impl Room {
        fn block(&mut self, frame: Mat4, size: Vec3, color: [f32; 3]) {
            let mut item = Draw::new(self.cube, frame * Mat4::from_scale(size));
            item.color = [color[0], color[1], color[2], 1.];
            self.draws.push(item);
        }
    }
    impl Game for Room {
        fn new(gl: &Context) -> Result<Self> {
            let mut renderer = Renderer::new(gl)?;
            let mut vertices = vec![];
            let mut indices = vec![];
            for normal in [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z] {
                let up = if normal.y == 0. { Vec3::Y } else { Vec3::Z };
                let right = up.cross(normal);
                let i = vertices.len() as u32;
                for offset in [-right - up, right - up, right + up, -right + up] {
                    let p = (normal + offset) * 0.5;
                    vertices.push([
                        p.x, p.y, p.z, normal.x, normal.y, normal.z, 1., 1., 1., 1., 0., 0.,
                    ]);
                }
                indices.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
            }
            let cube = renderer.upload(gl, &vertices, &indices)?;
            Ok(Self {
                renderer,
                cube,
                draws: vec![],
                held: [false; 2],
                exit: false,
                origin: None,
            })
        }
        fn should_exit(&self) -> bool {
            self.exit
        }
        fn update(
            &mut self,
            gl: &Context,
            _: i64,
            input: XrInput,
            vibrate: &mut dyn FnMut(&str),
        ) -> Result<()> {
            self.draws.clear();
            if self.origin.is_none() && input.head_tracked {
                let f = input.head.forward();
                let yaw = (-f.x).atan2(-f.z);
                self.origin = Some(Mat4::from_rotation_translation(
                    Quat::from_rotation_y(yaw),
                    Vec3::from_array(input.head.position.to_array()),
                ));
            }
            let Some(room) = self.origin else {
                return Ok(());
            };
            self.block(
                room * Mat4::from_translation(Vec3::new(0., -1.6, 0.)),
                Vec3::new(8., 0.04, 8.),
                [0.12, 0.27, 0.34],
            );
            self.draws[0].grid = 0.5;
            for i in -2i32..=2 {
                let at = Vec3::new(i as f32 * 0.35, -0.32, -1.1 - i.abs() as f32 * 0.15);
                self.block(
                    room * Mat4::from_translation(at) * Mat4::from_rotation_y(0.42),
                    Vec3::splat(0.17),
                    if i == 0 {
                        [1., 0.48, 0.08]
                    } else {
                        [0.05, 0.65, 0.58]
                    },
                );
            }
            for (i, c) in input.hands.iter().enumerate() {
                if !c.active || !c.tracked {
                    self.held[i] = false;
                    continue;
                }
                self.exit |= c.down(XrButton::Menu);
                let pressed = c.down(XrButton::Trigger);
                let color = if pressed {
                    [1., 0.8, 0.2]
                } else if i == 0 {
                    [0.08, 0.36, 1.]
                } else {
                    [1., 0.12, 0.18]
                };
                if pressed && !self.held[i] {
                    vibrate(if i == 0 {
                        r#"{"xr":{"hand":"left","amplitude":0.35,"seconds":0.04}}"#
                    } else {
                        r#"{"xr":{"hand":"right","amplitude":0.35,"seconds":0.04}}"#
                    });
                }
                self.held[i] = pressed;
                let pose = |p: exact_game_xr::XrPose| {
                    let q = p.rotation;
                    Mat4::from_rotation_translation(
                        Quat::from_xyzw(q.x, q.y, q.z, q.w),
                        Vec3::from_array(p.position.to_array()),
                    )
                };
                self.block(pose(c.grip), Vec3::new(0.05, 0.065, 0.12), color);
                self.block(
                    pose(c.aim) * Mat4::from_translation(Vec3::new(0., 0., -0.22)),
                    Vec3::new(0.005, 0.005, 0.44),
                    color,
                );
            }
            let light =
                glam::camera::rh::view::look_at_mat4(Vec3::new(2., 4., 2.), Vec3::NEG_Z, Vec3::Y)
                    * room.inverse();
            self.renderer.shadow(
                gl,
                glam::camera::rh::proj::opengl::orthographic(-3., 3., -3., 3., 0.1, 12.) * light,
                &self.draws,
            );
            Ok(())
        }
        fn draw(&self, gl: &Context, eye: &xr::View) -> Result<()> {
            self.renderer.draw(gl, camera(eye, 0.03, 50.), &self.draws);
            Ok(())
        }
    }
}
