use super::*;
use std::os::fd::AsRawFd;

pub(super) struct CanvasProduct {
    pub archive: PathBuf,
    pub drawers: Vec<String>,
    pub fixture: bool,
    pub images: bool,
    pub field_events: bool,
}

pub(super) fn prepare(
    app: &Path,
    out: &Path,
    simulator: bool,
    measure: bool,
    drawers: Vec<String>,
    kind: ResidentKind,
    has_undrawn: bool,
    plan: &exact_plan::Plan,
) -> Result<CanvasProduct> {
    let images = crate::selection::native(plan, "Image");
    let field_events = plan.nodes.iter().any(|node| {
        node.node_type == exact_kernel::NodeType::TextInput as u8
            && node.handlers.iter().any(|handler| {
                use exact_plan::EventKind::{Blur, Focus};
                matches!(plan.handler(handler).event, Blur | Focus)
            })
    });
    let workspace = root();
    let (data, package, source) = exact_engine_carrier::drawing_module(app)?;
    let patches = exact_engine_carrier::patches(
        &fs::read_to_string(workspace.join("Cargo.toml")).map_err(|e| e.to_string())?,
        &workspace,
    )?;
    let shim = out.join("canvas-link");
    fs::create_dir_all(&shim).map_err(|e| e.to_string())?;
    let app_calls = if kind.calls() { ", \"app-calls\"" } else { "" };
    let manifest = format!(
        "[package]\nname = \"exact-canvas-product\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\
         [lib]\npath = \"link.rs\"\ncrate-type = [\"staticlib\"]\n\
         [dependencies]\napp-data = {{ path = {data:?}, package = {package:?} }}\n\
         exact-apple-session = {{ path = {:?}, features = [\"canvas-draw\"] }}\n\
         exact-apple-development = {{ path = {:?}, features = [\"canvas-draw\"{app_calls}] }}\n\
         exact-engine-api = {{ path = {:?} }}\n\
         [workspace]\n\n{patches}",
        workspace.join("apple"),
        workspace.join("apple/development"),
        workspace.join("engine/api"),
    );
    fs::write(shim.join("Cargo.toml"), manifest).map_err(|e| e.to_string())?;
    fs::copy(workspace.join("Cargo.lock"), shim.join("Cargo.lock")).map_err(|e| e.to_string())?;
    fs::write(
        shim.join("link.rs"),
        format!(
            r#"
extern crate exact_apple_development;
use std::ffi::c_void;
use exact_apple_session::StyledMeasure;
use exact_engine_api::Viewport;
#[no_mangle]
pub unsafe extern "C" fn exact_host_canvas_session(
    bytes: *const u8, len: usize, id: u64, width: f32, height: f32, font: f32,
    measure: StyledMeasure, links: *mut c_void, scale: f64, wake: usize,
    signal: extern "C" fn(usize), release: extern "C" fn(usize),
) -> *mut c_void {{
    exact_apple_session::canvas::create(
        || app_data::{source}, (bytes, len), id, Viewport {{ width, height, font }},
        measure, links, scale, (wake, signal, release), {has_undrawn},
    )
}}
"#,
        ),
    )
    .map_err(|e| e.to_string())?;
    let target = catalogue::target(simulator);
    let mut flags = prebuilt::Recipe::new(kind).rust_flags(measure);
    if images {
        flags.pop();
        flags.push_str(",'--cfg','exact_canvas_images']");
    }
    if field_events {
        flags.pop();
        flags.push_str(",'--cfg','exact_canvas_field_events']");
    }
    let target_dir = workspace.join("target/skelios/rust-canvas-product");
    fs::create_dir_all(&target_dir).map_err(|error| error.to_string())?;
    let build_lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(target_dir.join("archive.lock"))
        .map_err(|error| error.to_string())?;
    // Cargo releases its target lock before the caller can copy the named archive.
    if unsafe { libc::flock(build_lock.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(format!(
            "lock the Canvas archive: {}",
            std::io::Error::last_os_error()
        )
        .into());
    }
    run(
        "cargo",
        &strings(&[
            "build",
            "--offline",
            "--release",
            "--lib",
            "--target",
            target,
            "--target-dir",
            target_dir
                .to_str()
                .ok_or("canvas build output path is not UTF-8")?,
            "--manifest-path",
            shim.join("Cargo.toml")
                .to_str()
                .ok_or("canvas manifest path is not UTF-8")?,
            "--config",
            "apple/tool/release.toml",
            "--config",
            &format!("build.rustflags={flags}"),
        ]),
    )?;
    let archive = out.join("libexact_canvas_product.a");
    fs::copy(
        target_dir
            .join(target)
            .join("release/libexact_canvas_product.a"),
        &archive,
    )
    .map_err(|e| e.to_string())?;
    Ok(CanvasProduct {
        archive,
        drawers,
        images,
        field_events,
        fixture: contract::Manifest::read(app)?.id == "org.exact.resident-canvas",
    })
}

/// The recorder owns the command discriminants imported by Swift.
pub(super) fn header() -> String {
    let mut c = String::new();
    for op in crate::recorded_canvas::replay::REPLAY {
        c += &format!("#define ExactCanvas{} {}u\n", op.name(), *op as u32);
    }
    c
}
