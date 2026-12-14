//! Windows PC VR through the active OpenXR runtime and a private WGL context.
pub mod simulator;
pub(crate) mod wgl;
use crate::{host, xr, Game, Result};
use std::path::PathBuf;

pub fn log(error: bool, text: &str) {
    if error {
        eprintln!("[exact-xr] error: {text}")
    } else {
        eprintln!("[exact-xr] {text}")
    }
}

fn loader() -> Result<PathBuf> {
    let path = std::env::current_exe()?.with_file_name("openxr_loader.dll");
    if !path.is_file() {
        return Err(format!(
            "Missing {}. Stage the Khronos loader with game/quest/pcvr.mjs.",
            path.display()
        )
        .into());
    }
    Ok(path)
}

fn device() -> Result<(xr::Instance, xr::SystemId, Option<&'static str>)> {
    // SAFETY: open the application-local Khronos DLL by absolute path.
    let entry = unsafe { xr::Entry::load_from(&loader()?, &()) }?;
    let available = entry.enumerate_extensions().map_err(|e| {
        format!("Cannot enumerate OpenXR extensions ({e}). Check the active Windows runtime.")
    })?;
    if !available.khr_opengl_enable {
        return Err("The active OpenXR runtime does not support XR_KHR_opengl_enable".into());
    }
    let mut extensions = xr::ExtensionSet::default();
    extensions.khr_opengl_enable = true;
    extensions.fb_display_refresh_rate = available.fb_display_refresh_rate;
    extensions.ext_local_floor = available.ext_local_floor;
    extensions.fb_composition_layer_settings = available.fb_composition_layer_settings;
    extensions.meta_touch_controller_plus = available.meta_touch_controller_plus;
    let instance = entry
        .create_instance(
            &xr::ApplicationInfo {
                api_version: xr::Version::new(1, 1, 0),
                ..host::application()
            },
            &extensions,
            &[],
            &(),
        )
        .or_else(|e| {
            if e == xr::sys::Result::ERROR_API_VERSION_UNSUPPORTED {
                entry.create_instance(&host::application(), &extensions, &[], &())
            } else {
                Err(e)
            }
        })
        .map_err(|e| {
            format!("OpenXR instance failed ({e}). Connect the headset to the active PC runtime.")
        })?;
    let props = instance.properties()?;
    eprintln!(
        "[exact-xr] {} {}",
        props.runtime_name, props.runtime_version
    );
    let plus = extensions
        .meta_touch_controller_plus
        .then_some("/interaction_profiles/meta/touch_controller_plus");
    let system = instance
        .system(xr::FormFactor::HEAD_MOUNTED_DISPLAY)
        .map_err(|e| {
            format!("OpenXR headset unavailable ({e}). Connect it to the PC and retry.")
        })?;
    eprintln!(
        "[exact-xr] {}",
        instance.system_properties(system)?.system_name
    );
    Ok((instance, system, plus))
}

fn version(range: xr::opengl::Requirements) -> Result<xr::Version> {
    let min = range.min_api_version_supported;
    let max = range.max_api_version_supported;
    let requested = min.max(xr::Version::new(4, 3, 0));
    if requested > max {
        return Err(format!(
            "PC VR requires OpenGL 4.3 or later. Runtime range is {min} to {max}."
        )
        .into());
    }
    Ok(requested)
}

/// Block on this thread until the headset session ends or the game requests exit.
pub fn run<G: Game>() -> Result<()> {
    let (instance, system, plus) = device()?;
    let (context, gl) = wgl::Context::open(version(
        instance.graphics_requirements::<xr::OpenGL>(system)?,
    )?)?;
    // SAFETY: this context remains current through the final swapchain release.
    // render consumes and drops the session before the WGL context is destroyed.
    let session = unsafe { instance.create_session::<xr::OpenGL>(system, &context.binding()) }?;
    let recording = std::env::var_os("EXACT_XR_RECORD")
        .map(std::fs::File::create_new)
        .transpose()?;
    host::render::<G>(&gl, &instance, system, session, plus, recording, || {
        context.closed()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a Windows desktop GL driver"]
    fn quit_is_delivered_to_the_thread() {
        std::thread::spawn(|| {
            let (window, _gl) = wgl::Context::open(xr::Version::new(4, 3, 0)).unwrap();
            // SAFETY: posted only to this private test thread.
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
            }
            assert!(window.closed());
        })
        .join()
        .unwrap();
    }
    #[test]
    fn choose_a_context_in_the_runtime_range() {
        let range = |min, max| xr::opengl::Requirements {
            min_api_version_supported: xr::Version::new(4, min, 0),
            max_api_version_supported: xr::Version::new(4, max, 0),
        };
        assert!(version(range(0, 2)).is_err());
        assert_eq!(version(range(0, 6)).unwrap().minor(), 3);
        assert_eq!(version(range(5, 6)).unwrap().minor(), 5);
    }
}

/// Check the active runtime and device without beginning a presentation session.
pub fn probe() -> Result<()> {
    let (instance, system, _) = device()?;
    let req = version(instance.graphics_requirements::<xr::OpenGL>(system)?)?;
    let (_context, gl) = wgl::Context::open(req)?;
    crate::scene::Renderer::new(&gl)?;
    eprintln!(
        "[exact-xr] {} ready for OpenGL {req}",
        instance.system_properties(system)?.system_name
    );
    Ok(())
}

#[cfg(test)]
mod stereo;

/// Render the application on the Windows GPU without a headset or live audio.
pub fn smoke<G: Game>() -> Result<()> {
    use crate::glow::{self as gl, HasContext};
    let (_owner, gl) = wgl::Context::open(xr::Version::new(4, 3, 0))?;
    let mut game = G::new(&gl)?;
    let mut input = exact_game_xr::XrInput {
        head_tracked: true,
        ..Default::default()
    };
    input.head.position.y = 1.6;
    game.update(&gl, 1, input, &mut |_| {})?;
    let target = crate::eyes::Eye::new(&gl, 1024, 1024, gl::SRGB8_ALPHA8, 4)?;
    // SAFETY: private desktop context and a complete 2D resolve texture.
    unsafe {
        let color = gl.create_texture()?;
        gl.bind_texture(gl::TEXTURE_2D, Some(color));
        gl.tex_storage_2d(gl::TEXTURE_2D, 1, gl::SRGB8_ALPHA8, 1024, 1024);
        for x in [-0.032, 0.032] {
            let eye = xr::View {
                pose: xr::Posef {
                    position: xr::Vector3f { x, y: 1.6, z: 0. },
                    ..xr::Posef::IDENTITY
                },
                fov: xr::Fovf {
                    angle_left: -0.8,
                    angle_right: 0.8,
                    angle_down: -0.8,
                    angle_up: 0.8,
                },
            };
            target.draw(color, || game.draw(&gl, &eye))?;
            let mut pixels = vec![0u8; 1024 * 1024 * 4];
            gl.bind_texture(gl::TEXTURE_2D, Some(color));
            gl.get_tex_image(
                gl::TEXTURE_2D,
                0,
                gl::RGBA,
                gl::UNSIGNED_BYTE,
                gl::PixelPackData::Slice(Some(&mut pixels)),
            );
            if pixels.as_chunks::<4>().0.iter().all(|p| p == &pixels[..4]) {
                return Err("empty resolved eye".into());
            }
        }
        gl.finish();
        if gl.get_error() != gl::NO_ERROR {
            return Err("Windows stereo smoke test failed".into());
        }
        gl.delete_texture(color);
    }
    log(false, "Rendered two application views through WGL");
    Ok(())
}
