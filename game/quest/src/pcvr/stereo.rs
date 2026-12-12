//! Run explicitly on a Windows GPU. No loader or connected headset is required.
use super::wgl;
use crate::{
    glow::{self as gl, HasContext},
    scene::{camera, Draw, Renderer},
    xr, Result,
};
use glam::{Mat4, Vec3};

#[test]
#[ignore = "requires a Windows display driver with OpenGL 4.3"]
fn left_and_right_views_draw_with_opposite_parallax() -> Result<()> {
    let (_owner, gl) = wgl::Context::open(xr::Version::new(4, 3, 0))?;
    let mut renderer = Renderer::new(&gl)?;
    let vertices = [[-0.22, -0.22], [0.22, -0.22], [0., 0.22]]
        .map(|[x, y]| [x, y, 0., 0., 0., 1., 1., 1., 1., 1., 0., 0.]);
    let mesh = renderer.upload(&gl, &vertices, &[0, 1, 2])?;
    let mut draw = Draw::new(mesh, Mat4::from_translation(Vec3::NEG_Z));
    draw.grid = -1.;
    draw.color = [0.5, 0., 0., 1.];
    renderer.shadow(&gl, Mat4::IDENTITY, &[draw]);
    // SAFETY: the hidden WGL context owns the framebuffer until the end of this test.
    unsafe {
        let target = gl.create_framebuffer()?;
        gl.bind_framebuffer(gl::FRAMEBUFFER, Some(target));
        for (attachment, format) in [
            (gl::COLOR_ATTACHMENT0, gl::SRGB8_ALPHA8),
            (gl::DEPTH_ATTACHMENT, gl::DEPTH_COMPONENT24),
        ] {
            let buffer = gl.create_renderbuffer()?;
            gl.bind_renderbuffer(gl::RENDERBUFFER, Some(buffer));
            gl.renderbuffer_storage(gl::RENDERBUFFER, format, 128, 128);
            gl.framebuffer_renderbuffer(
                gl::FRAMEBUFFER,
                attachment,
                gl::RENDERBUFFER,
                Some(buffer),
            );
        }
        assert_eq!(
            gl.check_framebuffer_status(gl::FRAMEBUFFER),
            gl::FRAMEBUFFER_COMPLETE
        );
        gl.viewport(0, 0, 128, 128);
        for x in [-0.032, 0.032] {
            let eye = xr::View {
                pose: xr::Posef {
                    position: xr::Vector3f { x, y: 0., z: 0. },
                    ..xr::Posef::IDENTITY
                },
                fov: xr::Fovf {
                    angle_left: -0.7,
                    angle_right: 0.7,
                    angle_up: 0.7,
                    angle_down: -0.7,
                },
            };
            renderer.draw(&gl, camera(&eye, 0.05, 100.), &[draw]);
            let mut row = [0u8; 128 * 4];
            gl.read_pixels(
                0,
                64,
                128,
                1,
                gl::RGBA,
                gl::UNSIGNED_BYTE,
                gl::PixelPackData::Slice(Some(&mut row)),
            );
            assert_eq!(gl.get_error(), gl::NO_ERROR);
            let pixels: Vec<_> = row
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
                .filter_map(|(i, p)| ((185..=191).contains(&p[0]) && p[1] < 4).then_some(i))
                .collect();
            assert!(
                pixels.len() >= 12,
                "missing sRGB triangle at {x}: {pixels:?}"
            );
            let center = pixels.iter().sum::<usize>() as f32 / pixels.len() as f32 + 0.5;
            assert!(
                ((center - 64.) + x * 64. / 0.7f32.tan()).abs() < 1.,
                "wrong projection for {x}: {center}"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a Windows display driver with OpenGL 4.3"]
fn stale_game_error_does_not_reject_a_complete_eye_target() -> Result<()> {
    let (_owner, gl) = wgl::Context::open(xr::Version::new(4, 3, 0))?;
    // SAFETY: this thread owns the context. Zero is an invalid capability.
    unsafe {
        gl.enable(0);
    }
    let _eye = crate::eyes::Eye::new(&gl, 64, 64, gl::SRGB8_ALPHA8, 4)?;
    // SAFETY: the target was created on this current context.
    assert_eq!(unsafe { gl.get_error() }, gl::NO_ERROR);
    Ok(())
}
