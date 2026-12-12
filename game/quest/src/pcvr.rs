//! Windows PC VR through the active OpenXR runtime and a private WGL context.
mod wgl;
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
    extensions.ext_local_floor = available.ext_local_floor;
    extensions.fb_composition_layer_settings = available.fb_composition_layer_settings;
    extensions.meta_touch_controller_plus = available.meta_touch_controller_plus;
    let instance = entry
        .create_instance(&host::application(), &extensions, &[], &())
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
    host::render::<G>(&gl, &instance, system, session, plus, || context.closed())
}

#[cfg(test)]
mod tests {
    use super::*;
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
