use crate::{artifact, ledger, root, run, run_swift, sdk_tool, strings, Failure, Result};
use exact_engine_interim::Interim;
use exact_op::Outcome;
use prebuilt::ResidentKind;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub simulator: bool,
    pub development: bool,
    pub reference: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Product {
    pub bundle: PathBuf,
    pub executable: PathBuf,
    pub identifier: String,
    pub executable_bytes: u64,
    pub bundle_bytes: u64,
    pub ledger: BTreeMap<String, u64>,
}

pub fn prebuild(simulator: bool) -> Result<()> {
    prepare_catalogue(simulator).map(drop)
}

pub(crate) fn prepare_catalogue(simulator: bool) -> Result<PathBuf> {
    catalogue::prepare(simulator)
}
pub fn prebuild_resident() -> Result<()> {
    prebuilt::prepare(|_| Ok(())).map(|_| ())
}
pub fn catalogue_archive(simulator: bool, directory: &str, piece: &str) -> Result<PathBuf> {
    Ok(catalogue::read(simulator)?
        .join(directory)
        .join(catalogue::target(simulator))
        .join("release")
        .join(format!("libexact_apple_{piece}.a")))
}

fn rust_archive_args(target: &str, catalogue: &str, package: &str) -> Vec<String> {
    strings(&[
        "rustc",
        "--locked",
        "-p",
        package,
        "--release",
        "--lib",
        "--target",
        target,
        "--crate-type",
        "staticlib",
        "--target-dir",
        &format!("target/skelios/{catalogue}"),
        "--config",
        "apple/tool/release.toml",
    ])
}

#[cfg(test)]
#[test]
fn both_sdk_catalogues_declare_fifty_archives() {
    assert_eq!(archive_recipes(true).len(), 50, "simulator");
    assert_eq!(archive_recipes(false).len(), 50, "device");
}

fn archive_recipes(simulator: bool) -> Vec<Vec<String>> {
    let mut recipes = vectors::archive_recipes(simulator);
    let target = catalogue::target(simulator);
    let mut args = rust_archive_args(target, "rust", "exact-apple-session");
    let mut typography_args = args.clone();
    let directory = typography_args
        .iter_mut()
        .find(|arg| arg.as_str() == "target/skelios/rust")
        .unwrap();
    *directory = "target/skelios/rust-typography".into();
    typography_args.extend(strings(&[
        "--config",
        "build.rustflags=['--cfg','exact_typography']",
    ]));
    let mut native_args = typography_args.clone();
    *native_args
        .iter_mut()
        .find(|a| a.as_str() == "target/skelios/rust-typography")
        .unwrap() = "target/skelios/rust-native".into();
    *native_args.last_mut().unwrap() =
        "build.rustflags=['--cfg','exact_typography','--cfg','exact_native']".into();
    let mut admission_args = native_args.clone();
    *admission_args
        .iter_mut()
        .find(|a| a.as_str() == "target/skelios/rust-native")
        .unwrap() = "target/skelios/rust-admission".into();
    *admission_args.last_mut().unwrap() =
        "build.rustflags=['--cfg','exact_typography','--cfg','exact_native','--cfg','exact_scene_admission']".into();
    for mut args in [native_args, admission_args] {
        for package in [
            "transport",
            "session",
            "images",
            "inputs",
            "image-reports",
            "shown",
            "images-shown",
        ] {
            args[3] = format!("exact-apple-{package}");
            recipes.push(args.clone());
        }
    }
    for package in [
        "session",
        "images",
        "image-reports",
        "shown",
        "images-shown",
    ] {
        typography_args[3] = format!("exact-apple-{package}");
        recipes.push(typography_args.clone());
    }
    for package in [
        "images",
        "inputs",
        "transport",
        "session",
        "image-reports",
        "shown",
        "images-shown",
    ] {
        args[3] = format!("exact-apple-{package}");
        recipes.push(args.clone());
    }
    recipes
}

/// The archive is prebuilt separately. This operation runs only the compiler and SDK tools.
pub fn build(options: Options) -> Result<Product> {
    build_app(options, "hello")
}

pub fn build_app(options: Options, app: &str) -> Result<Product> {
    build_app_from(
        options,
        app,
        &root().join(format!("apps/{app}/app.contract")),
    )
}
mod canvas;
pub use canvas::typecheck_caltrain_canvas_inputs;
mod captured_inputs;
mod catalogue;
mod images;
mod paths;
use paths::{list_fixtures, source_paths};
pub mod prebuilt;
mod publication;
pub mod resident;
mod vectors;
pub fn build_resident(session: &str, out: &Path) -> Result<resident::Publication> {
    build_resident_from(session, out, &root().join("apps/notes/app.contract"))
}
pub fn build_resident_from(
    session: &str,
    out: &Path,
    source: &Path,
) -> Result<resident::Publication> {
    prebuilt::stamp(session, out, source)
}
fn app_product(options: Options, app: &str, transport: bool, unused: bool) -> Result<Product> {
    let source = root().join(format!("apps/{app}/app.contract"));
    let action = BuildAction::Link;
    app_product_at(options, app, transport, unused, None, &source, action, None)
}
/// Build an app source and the manifest beside it with the same selected archives.
pub fn build_app_from(options: Options, app: &str, source: &Path) -> Result<Product> {
    app_product_at(
        options,
        app,
        true,
        false,
        None,
        source,
        BuildAction::Link,
        None,
    )
}
#[doc(hidden)]
pub fn product_directory(name: &str) -> PathBuf {
    let shared = format!("target/skelios/{name}");
    let declared = std::env::var("EXACT_HOURLY_SHARED_PRODUCTS")
        .is_ok_and(|names| names.split_whitespace().any(|path| path == shared));
    if let Some(private) = std::env::var_os("EXACT_HOURLY_PRODUCTS").filter(|_| !declared) {
        return PathBuf::from(private).join(name);
    }
    root().join(shared)
}
const SWIFT_OPTIMIZATION: &str = "-Osize";
const SWIFT_FRAMEWORKS: &[&str] = &[
    "-framework",
    "UIKit",
    "-framework",
    "QuartzCore",
    "-framework",
    "Security",
];
const SWIFT_IMAGES: &[&str] = &["-Xcc", "-DIMAGES"];
const SWIFT_VECTORS: &[&str] = &["-Xcc", "-DVECTORS"];
const SWIFT_NATIVE_HINTS: &[&str] = &["-Xcc", "-DNATIVE_HINTS"];
const SWIFT_SCENE_ADMISSION: &[&str] = &["-Xcc", "-DSCENE_ADMISSION"];
const SWIFT_OBSERVATION: &[&str] = &["-D", "OBSERVATION"];
enum BuildAction<'a> {
    Compile,
    Link,
    RecordSwift(&'a mut String),
    PrepareAndLink(fn(bool) -> Result<PathBuf>),
}

pub(crate) fn build_preparing(
    options: Options,
    source: &Path,
    prebuild: fn(bool) -> Result<PathBuf>,
) -> Result<Product> {
    let action = BuildAction::PrepareAndLink(prebuild);
    app_product_at(options, "hello", true, false, None, source, action, None)
}

fn app_product_at(
    options: Options,
    app: &str,
    transport: bool,
    unused: bool,
    resident: Option<(&str, &Path, ResidentKind)>,
    source: &Path,
    action: BuildAction<'_>,
    selected_canvas: Option<&canvas::CanvasProduct>,
) -> Result<Product> {
    build_at(
        options,
        app,
        transport,
        unused,
        resident,
        source,
        action,
        selected_canvas,
    )?
    .ok_or_else(|| "product build ended before linking".into())
}

/// Compile the selected Swift and C sources with the target SDK, without linking an app.
pub fn compile_app(options: Options, app: &str) -> Result<()> {
    let source = root().join(format!("apps/{app}/app.contract"));
    let action = BuildAction::Compile;
    build_at(options, app, true, false, None, &source, action, None).map(drop)
}

fn build_at(
    options: Options,
    app: &str,
    transport: bool,
    unused: bool,
    resident: Option<(&str, &Path, ResidentKind)>,
    source: &Path,
    action: BuildAction<'_>,
    selected_canvas: Option<&canvas::CanvasProduct>,
) -> Result<Option<Product>> {
    let compile_only = matches!(action, BuildAction::Compile);
    let app_dir = source
        .parent()
        .ok_or("app source needs a parent directory")?;
    let manifest = contract::Manifest::read(app_dir)?;
    let launch_link = launch_link(&manifest.json)?;
    let Options {
        simulator,
        development,
        reference,
    } = options;
    let platform = if simulator { "simulator" } else { "device" };
    let flavor = if development {
        "development"
    } else {
        "release"
    };
    let mut standalone_drawers = Vec::new();
    let compiled = if reference {
        None
    } else {
        let tool = "exact-apple-tool";
        let fix = ["cargo", "run", "-p", tool, "--", "build", platform];
        let compiled = contract::compile_path_mapped(source)
            .map_err(|e| Failure::finding(format!("app compilation refused: {e:?}"), &fix))?;
        let bytes = compiled.0.encode();
        if !development {
            let sources = Interim::app_sources(&bytes)?;
            if !sources.is_empty() {
                return Err(Failure::finding(format!("iOS release cannot answer app-source calls from {}. Build a plan without app sources until a device carrier is available.", sources.join(", ")), &fix));
            }
        } else if resident.is_none() {
            let sources = Interim::app_sources(&bytes)?;
            if !sources.is_empty() {
                return Err(Failure::finding(format!("iOS standalone development cannot answer app-source calls from {}. Open the app in a resident iOS session.", sources.join(", ")), &["exact", "open", "ios", "/"]));
            }
        }
        // Before the kind refusals: this one names each canvas and its surface.
        if selected_canvas.is_none() && !compile_only && app_dir.join("data/Cargo.toml").is_file() {
            standalone_drawers = crate::selection::canvas(&compiled.0, app_dir)?;
        }
        let has_canvas = selected_canvas.is_some() || !standalone_drawers.is_empty();
        if !has_canvas {
            crate::recorded_canvas::check_plan(&compiled.0)
                .map_err(|error| Failure::finding(error, &fix))?;
        }
        let mut refusals = crate::selection::kind_refusals(&compiled.0, has_canvas);
        if has_canvas && crate::selection::native(&compiled.0, "Svg") {
            refusals.push(
                "this Canvas 2D catalogue has no Svg companion; separate those compositions".into(),
            );
        }
        let styles = crate::selection::style_refusals(&compiled.0);
        if !styles.is_empty() {
            let names: Vec<_> = styles
                .iter()
                .map(|(node, name)| format!("{name} on plan node {node}"))
                .collect();
            refusals.push(format!(
                "{}; remove those styles or add their scene and applier translation",
                names.join(", ")
            ));
        }
        if !refusals.is_empty() {
            return Err(format!("UIKit cannot present {}", refusals.join(". ")).into());
        }
        let vector_data = (!has_canvas
            && (resident.is_some() || crate::selection::native(&compiled.0, "Svg")))
        .then(|| exact_vector::bake(&compiled.0))
        .transpose()?;
        Some((compiled, bytes, vector_data))
    };
    let prepared = match action {
        BuildAction::PrepareAndLink(prebuild) if !reference && standalone_drawers.is_empty() => {
            Some(prebuild(simulator)?)
        }
        _ => None,
    };
    let app = if reference { "reference" } else { app };
    let archive_root =
        if compile_only || reference || resident.is_some() || !standalone_drawers.is_empty() {
            root().join("target/skelios")
        } else if let Some(directory) = prepared {
            directory
        } else {
            catalogue::read(simulator)?
        };
    let appearance_acceptance = (development || simulator) && app == "apple-appearance";
    let accessibility_fixture = matches!(app, "product-tabs" | "hidden-row-access");
    let notes_checks = development && app == "notes" && resident.is_none();
    let captured_input_checks = simulator
        && matches!(
            app,
            "apple-list-captured-inputs" | "apple-image-captured-inputs"
        )
        && resident.is_none();
    let list_checks = (app == "apple-list-captured-inputs"
        || (development || simulator) && matches!(app, "apple-list" | "apple-list-loopback"))
        && resident.is_none();
    let name = format!("{platform}-{app}-{flavor}");
    let matrix = compile_only.then(|| product_directory("compile-only"));
    let out = resident
        .map(|(_, out, _)| out.to_path_buf())
        .or_else(|| matrix.as_ref().map(|root| root.join(&name)))
        .unwrap_or_else(|| product_directory(&name));
    let swift_cache_root = matrix.as_deref().unwrap_or(&out);
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let bundle = out.join("Hello.app");
    fs::create_dir_all(&bundle).map_err(|e| e.to_string())?;
    let (sdk_name, triple) = match simulator {
        true => ("iphonesimulator", prebuilt::TRIPLE),
        false => ("iphoneos", "arm64-apple-ios16.0"),
    };
    let sdk = sdk_tool("xcrun", &strings(&["--sdk", sdk_name, "--show-sdk-path"]))?;
    let identifier = format!(
        "org.exact.skeleton.{app}.{flavor}{}",
        resident
            .map(|(id, _, _)| format!(".{id}"))
            .unwrap_or_default()
    );
    let executable = bundle.join("Hello");
    let (
        mut navigation,
        mut appearance,
        mut heading,
        mut button,
        mut field,
        mut scroll,
        mut reports,
        mut clock,
        mut text_styles,
        mut images,
        mut accessibility,
    ) = (
        false, false, false, false, false, false, false, false, false, false, false,
    );
    let (mut test_identifiers, mut accessibility_hidden, mut prompt_fields) = (false, false, false);
    let mut vectors = false;
    let (mut field_policy, mut field_input, mut field_keys, mut hover) =
        (false, false, false, false);
    let mut field_change = false;
    let mut image_reports = false;
    let (mut box_paint, mut routed_paint) = (false, false);
    let mut typography = resident.is_some();
    let mut input_catalogue = false;
    let mut request_catalogue = false;
    let mut selected_inputs = None;
    let mut native_hints = resident.is_some() || !standalone_drawers.is_empty();
    let mut document_head = resident.is_some();
    let mut landmarks = resident.is_some();
    let mut colour_scopes = resident.is_some();
    let mut image_control_hit = false;
    let mut scene_admission = resident.is_some();
    let mut alerts = resident.is_some();
    let mut visual_effects = resident.is_some();
    let mut snap = resident.is_some();
    let mut nav_chrome = resident.is_some();
    let mut hrefs = resident.is_some();
    let mut viewport = resident.is_some();
    let navigation_acceptance = simulator
        && (matches!(app, "apple-navigation" | "navigation-inset-work")
            || app.starts_with("navigation-late-scroll-"));
    let standalone_canvas = if standalone_drawers.is_empty() {
        None
    } else {
        let ((plan, _), _, _) = compiled.as_ref().expect("Canvas plan");
        Some(canvas::prepare(
            app_dir,
            &out,
            simulator,
            development,
            standalone_drawers,
            ResidentKind::Canvas,
            false,
            plan,
        )?)
    };
    let canvas_product = selected_canvas.or(standalone_canvas.as_ref());
    let canvas = canvas_product.is_some();
    let canvas_images = canvas_product.is_some_and(|product| product.images);
    let canvas_field_events = canvas_product.is_some_and(|product| product.field_events);
    if let Some(canvas) = canvas_product {
        fs::write(
            bundle.join("canvas-drawers.json"),
            serde_json::to_vec(&canvas.drawers).map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
    }
    let mut sources = vec![root().join("apple/swift/App.swift")];
    if let Some(((plan, map), bytes, vector_data)) = compiled {
        vectors = vector_data.is_some();
        if let Some(bytes) = vector_data {
            fs::write(bundle.join("vectors.bin"), bytes).map_err(|e| e.to_string())?;
            sources.push(root().join("apple/vectors/Host.swift"));
            if development && app.starts_with("apple-vectors") {
                sources.push(root().join("apple/tool/tests/vectors/Checks.swift"));
            }
        }
        images = canvas_images
            || !canvas && (resident.is_some() || crate::selection::native(&plan, "Image"));
        image_control_hit =
            images && (resident.is_some() || crate::selection::image_control_hit(&plan));
        accessibility = resident.is_some() || crate::selection::accessibility(&plan);
        test_identifiers = resident.is_some() || crate::selection::test_identifiers(&plan);
        visual_effects |= crate::selection::visual_effects(&plan);
        snap |= crate::selection::snap(&plan);
        if visual_effects {
            sources.push(root().join("apple/swift/NativeAppearance.swift"));
        }
        if snap {
            sources.push(root().join("apple/swift/Snap.swift"));
        }
        if appearance_acceptance {
            sources.push(root().join("apple/tool/tests/appearance/Checks.swift"));
        }
        document_head |= crate::selection::native(&plan, "Head");
        landmarks |= crate::selection::landmarks(&plan);
        colour_scopes |= crate::selection::colour_scopes(&plan);
        scene_admission = canvas || document_head || landmarks || colour_scopes;
        if colour_scopes {
            sources.push(root().join("apple/swift/ColourScopes.swift"));
        }
        if document_head {
            sources.push(root().join("apple/swift/Head.swift"));
        }
        hrefs |= crate::selection::hrefs(&plan);
        viewport |= crate::selection::viewport(&plan);
        nav_chrome |= crate::selection::navigation_chrome(&plan);
        if hrefs {
            sources.push(root().join("apple/swift/Href.swift"));
        }
        if viewport {
            sources.push(root().join("apple/swift/Viewport.swift"));
        }
        if nav_chrome {
            sources.push(root().join("apple/swift/Chrome.swift"));
        }
        if development && app == "apple-tabs" {
            sources.push(root().join("apple/tool/tests/navigation/Tabs.swift"));
        }
        if navigation_acceptance {
            sources.push(root().join("apple/tool/tests/navigation/Checks.swift"));
            sources.push(root().join("apple/tool/tests/navigation/LateScroll.swift"));
        }
        alerts |= crate::selection::alerts(&plan);
        accessibility |= alerts;
        field = resident.is_some() || crate::selection::native(&plan, "Field");
        field_policy = resident.is_some() || crate::selection::field_policy(&plan);
        if let Some(canvas) = canvas_product {
            prompt_fields = canvas.prompt_fields;
            field_change = canvas.field_change;
            field_keys = canvas.field_keys;
            hover = canvas.hover;
        } else {
            prompt_fields = alerts && field && crate::selection::prompt_fields(&plan);
            field_change = resident.is_some()
                || crate::selection::field_handles(&plan, exact_plan::EventKind::Change);
            field_keys = resident.is_some()
                || crate::selection::field_handles(&plan, exact_plan::EventKind::Key);
            hover = resident.is_some()
                || plan
                    .handlers
                    .iter()
                    .any(|handler| handler.event == exact_plan::EventKind::Hover);
        }
        field_input = resident.is_some()
            || field_change
            || crate::selection::field_handles(&plan, exact_plan::EventKind::Input);
        if alerts || hrefs || canvas_field_events || field_keys || hover {
            sources.push(root().join("apple/swift/NativeInput.swift"));
        }
        native_hints |= crate::selection::native_hints(&plan)
            || scene_admission
            || alerts
            || visual_effects
            || snap
            || nav_chrome
            || hrefs
            || viewport
            || field_policy
            || hover;
        if alerts {
            sources.push(root().join("apple/swift/Dialogs.swift"));
        }
        if (development || simulator) && app == "apple-alerts" {
            sources.push(root().join("apple/tool/tests/alerts/Checks.swift"));
        }
        typography |= crate::selection::typography(&plan) || native_hints;
        let ((mut header, mut registry), router) = if resident.is_some() || canvas {
            (prebuilt::links(), true)
        } else {
            crate::selection::swift_registry(&bytes)?
        };
        navigation = router;
        appearance = canvas || colour_scopes || hover || crate::selection::appearance(&plan);
        let plan_paints = crate::selection::emits_paint(&plan);
        box_paint = plan_paints || resident.is_some() || notes_checks;
        routed_paint = navigation && (resident.is_some() || plan_paints);
        text_styles =
            canvas || resident.is_some() || crate::selection::text_styles(&plan) || typography;
        typography |= canvas;
        if text_styles {
            sources.push(root().join("apple/swift/TextStyle.swift"));
        }
        if typography {
            sources.push(root().join("apple/swift/Typography.swift"));
        }
        request_catalogue = resident.is_some() || {
            let links = Interim::required_links(&bytes)?;
            links.requests.is_some() || links.transport.is_some()
        };
        reports = resident.is_some() || crate::selection::reports(&plan);
        scroll = resident.is_some() || crate::selection::native(&plan, "Scroll");
        accessibility_hidden = canvas_product.map_or_else(
            || crate::selection::accessibility_hidden(&plan),
            |canvas| canvas.accessibility_hidden,
        );
        clock = resident.is_some() || crate::selection::clock(&plan);
        let companion = !canvas && (images || vectors);
        image_reports = companion && resident.is_none() && reports;
        selected_inputs = if canvas {
            None
        } else if resident.is_some() {
            Some(captured_inputs::CapturedInputs {
                clock: true,
                shown: true,
            })
        } else {
            captured_inputs::CapturedInputs::for_plan(&plan, clock, scroll || reports, companion)
        };
        input_catalogue = selected_inputs.is_some();
        if let Some(selected) = selected_inputs {
            selected.emit(
                &mut header,
                &mut registry,
                native_hints,
                reports,
                development,
                simulator,
                companion,
                accessibility,
            );
        }
        if test_identifiers {
            if let Some(selected) = selected_inputs {
                selected.emit_identifiers(&mut header, &mut registry);
            }
        }
        let create = match (resident.is_some(), selected_inputs, text_styles) {
            (true, _, true) => "exact_host_styled_session".to_owned(),
            (true, _, false) => "exact_host_session".to_owned(),
            (false, Some(selected), _) => {
                let prefix = if companion {
                    selected.image_prefix()
                } else {
                    selected.prefix()
                };
                let style = if text_styles { "_styled" } else { "" };
                let scroll = if scroll || reports { "_inputs" } else { "" };
                format!("{prefix}create{style}{scroll}")
            }
            (false, None, true) => "exact_session_create_styled".to_owned(),
            (false, None, false) => "exact_session_create".to_owned(),
        };
        if captured_input_checks {
            sources.push(root().join("apple/tool/tests/list/CapturedChecks.swift"));
        }
        if list_checks {
            sources.push(root().join("apple/tool/tests/list/ListChecks.swift"));
            fs::write(bundle.join("fixtures.json"), list_fixtures(app_dir)?)
                .map_err(|e| e.to_string())?;
        }
        if images && development && app == "apple-images" {
            sources.push(root().join("apple/tool/tests/images/ProductChecks.swift"));
        }
        if companion {
            let (image_header, image_swift) = images::image_api()?;
            header += &image_header;
            registry += &image_swift;
        }
        if images {
            sources.extend(
                ["ImageLoader", "ImageView", "ImageHost"]
                    .map(|n| root().join(format!("apple/swift/{n}.swift"))),
            );
        }
        if resident.is_none() && selected_inputs.is_some() {
            let measure_type = if text_styles {
                "ExactStyledMeasure"
            } else {
                "ExactMeasure"
            };
            header += &format!("void *{create}(const uint8_t *, size_t, uint64_t, float, float, float, {measure_type}, void *);\n");
        }
        let measure = if text_styles {
            "measureStyledText"
        } else {
            "measureText"
        };
        match canvas_product {
            Some(canvas) => canvas.emit_clock(&mut header, &mut registry),
            None => registry += &format!("func createAppSession(_ b: UnsafePointer<UInt8>?, _ n: Int, _ id: UInt64, _ w: Float, _ h: Float, _ font: Float) -> UnsafeMutableRawPointer? {{ {create}(b,n,id,w,h,font,{measure},appLinks()) }}\n"),
        }
        if !text_styles {
            registry += "extension SessionView { func styledFont(_ id: UInt32, _ font: UIFont) -> UIFont { font }; func styleText(_ label: UILabel, _ id: UInt32) {} }\n";
        }
        heading = navigation || crate::selection::heading(&plan);
        button = resident.is_some() || crate::selection::native(&plan, "Button");
        if reports {
            sources.push(root().join("apple/swift/Reports.swift"));
        }
        if clock {
            sources.push(root().join("apple/swift/Wake.swift"));
        }
        if button || field || colour_scopes {
            sources.push(root().join("apple/swift/Control.swift"));
        }
        if button {
            sources.push(root().join("apple/swift/Button.swift"));
        }
        if field {
            sources.push(root().join("apple/swift/Field.swift"));
        }
        if field_keys {
            sources.push(root().join("apple/swift/FieldKeys.swift"));
        }
        if hover {
            sources.push(root().join("apple/swift/Hover.swift"));
        }
        if field_policy || field_keys || hover {
            let prefix = if canvas {
                "exact_canvas_"
            } else {
                "exact_clock_shown_"
            };
            let calls = [
                (field_policy, "install_field_policy"),
                (field_keys, "install_key_receiver"),
                (hover, "install_hover_receiver"),
            ]
            .into_iter()
            .filter(|(selected, _)| *selected)
            .map(|(_, name)| {
                header += &format!("bool {prefix}{name}(void *);\n");
                format!("{prefix}{name}(session)")
            })
            .collect::<Vec<_>>()
            .join(" && ");
            registry += &format!(
                "func installAppInputs(_ session: UnsafeMutableRawPointer) -> Bool {{ {calls} }}\n"
            );
        }
        if development && app == "apple-fields" {
            sources.push(root().join("apple/tool/tests/fields/Checks.swift"));
        }
        registry += &format!(
            "typealias PlatformControl = {}\ntypealias PlatformScroll = {}\ntypealias PlatformBox = {}\ntypealias PlatformLabel = {}\n",
            if appearance { "SceneControl" } else { "UIControl" },
            if appearance { "SceneScroll" } else { "UIScrollView" },
            if appearance { "SceneBox" } else { "UIView" },
            if typography { "TypographyLabel" } else if button || field { "ControlLabel" } else { "UILabel" }
        );
        registry += &format!(
            "extension SessionView {{ func controlFace(_ id: UInt32) {{ {} {} }} }}\n",
            if field { "fieldFace(id);" } else { "" },
            if button { "buttonFace(id)" } else { "" }
        );
        let registry = if appearance {
            registry
        } else {
            registry + "extension SessionView { func style(_ id: UInt32) {} ; func refreshAppearance() {} ; func mountOrder(_ roots: [UInt32]) -> [UInt32] { snapshot?.subtree(roots) ?? [] } }\n"
        };
        if appearance {
            sources.push(root().join("apple/swift/Style.swift"));
        }
        let registry = if heading {
            registry
        } else {
            registry
                + "extension SessionView { func headingFont(_ id: UInt32) -> UIFont? { nil } }\n"
        };
        if heading {
            sources.push(root().join("apple/swift/Heading.swift"));
        }
        if accessibility {
            fs::write(
                out.join("SceneAccessibility.swift"),
                if images {
                    exact_scene_images::ACCESSIBILITY_SWIFT
                } else {
                    exact_scene::ACCESSIBILITY_SWIFT
                },
            )
            .map_err(|e| e.to_string())?;
            sources.extend([
                out.join("SceneAccessibility.swift"),
                root().join("apple/swift/Accessibility.swift"),
            ]);
            if development && (accessibility_fixture || resident.is_some() && !canvas) {
                sources.extend(
                    ["Checks", "Reference", "Tree"]
                        .map(|n| root().join(format!("apple/tool/tests/accessibility/{n}.swift"))),
                );
            }
        }
        if simulator && images && accessibility {
            sources.push(root().join("apple/tool/tests/images/MixedChecks.swift"));
        }
        if test_identifiers {
            sources.push(root().join("apple/swift/TestIdentifiers.swift"));
        }
        fs::write(out.join("Links.h"), header).map_err(|e| e.to_string())?;
        fs::write(out.join("Links.swift"), registry).map_err(|e| e.to_string())?;
        sources.push(out.join("Links.swift"));
        if development {
            fs::write(
                bundle.join("hello.sites"),
                map.development_table(&bytes, resident.map(|_| app_dir).unwrap_or(&root()))?,
            )
            .map_err(|e| e.to_string())?;
            if resident.is_some() {
                fs::write(
                    bundle.join("hello.selections"),
                    map.selection_table(&bytes, app_dir)?,
                )
                .map_err(|e| e.to_string())?;
            }
        }
        let assets = bundle.join("assets");
        if assets.is_dir() {
            fs::remove_dir_all(&assets).map_err(|e| e.to_string())?;
        }
        if (images || canvas) && app_dir.join("assets").is_dir() {
            images::copy_assets(&app_dir.join("assets"), &bundle.join("assets"))?;
        }
        fs::write(bundle.join("hello.plan"), bytes).map_err(|e| e.to_string())?;
        if app == "notes" {
            fs::write(bundle.join("fixtures.json"), "[]").map_err(|e| e.to_string())?;
        }
        let admission_headers = if vectors {
            exact_scene_images::VECTORS_ADMISSION_HEADERS
        } else {
            exact_scene::ADMISSION_HEADERS[usize::from(images)]
        };
        fs::write(
            out.join("Scene.h"),
            if scene_admission {
                admission_headers.0
            } else if vectors && native_hints {
                exact_scene_images::VECTORS_NATIVE_C_HEADER
            } else if vectors && typography {
                exact_scene_images::VECTORS_TYPOGRAPHY_C_HEADER
            } else if vectors {
                exact_scene_images::VECTORS_C_HEADER
            } else if native_hints && images {
                exact_scene::NATIVE_IMAGES_C_HEADER
            } else if native_hints {
                exact_scene::NATIVE_C_HEADER
            } else if typography && images {
                exact_scene_images::TYPOGRAPHY_C_HEADER
            } else if typography {
                exact_scene::TYPOGRAPHY_C_HEADER
            } else if images {
                exact_scene_images::C_HEADER
            } else {
                exact_scene::C_HEADER
            },
        )
        .map_err(|e| e.to_string())?;
        fs::write(
            out.join("Scene.swift"),
            if scene_admission {
                admission_headers.1
            } else if vectors && native_hints {
                exact_scene_images::VECTORS_NATIVE_SWIFT
            } else if vectors && typography {
                exact_scene_images::VECTORS_TYPOGRAPHY_SWIFT
            } else if vectors {
                exact_scene_images::VECTORS_SWIFT
            } else if native_hints && images {
                exact_scene::NATIVE_IMAGES_SWIFT
            } else if native_hints {
                exact_scene::NATIVE_SWIFT
            } else if typography && images {
                exact_scene_images::TYPOGRAPHY_SWIFT
            } else if typography {
                exact_scene::TYPOGRAPHY_SWIFT
            } else if images {
                exact_scene_images::SWIFT
            } else {
                exact_scene::SWIFT
            },
        )
        .map_err(|e| e.to_string())?;
        sources.extend([
            out.join("Scene.swift"),
            root().join("apple/swift/Applier.swift"),
            root().join("apple/swift/Snapshot.swift"),
        ]);
        if transport {
            transport::select(
                &plan,
                &out,
                &sdk,
                triple,
                development,
                selected_inputs.map(captured_inputs::CapturedInputs::prefix),
                &mut sources,
            )?;
        }
        if navigation {
            sources.push(root().join("apple/swift/Navigation.swift"));
        }
        if resident.is_some()
            || navigation_acceptance
            || development && matches!(app, "notes" | "apple-tabs")
        {
            sources.push(root().join("apple/development/Visibility.swift"));
        }
        if resident.is_some() {
            sources.extend(
                ["Input", "Listener"]
                    .map(|name| root().join(format!("apple/development/{name}.swift"))),
            );
        }
        if development && app == "apple-tabs" {
            sources.push(root().join("apple/development/Input.swift"));
        }
        if notes_checks {
            sources.push(root().join("apple/development/Input.swift"));
            sources.extend(
                [
                    "Notes",
                    "Comparison",
                    "Fixtures",
                    "Drawing",
                    "SceneChecks",
                    "Buttons",
                    "Fields",
                    "Timing",
                    "Back",
                    "WireNotes",
                ]
                .map(|name| root().join(format!("apple/tests/swift/{name}.swift"))),
            );
        }
    } else {
        sources.push(root().join("apple/swift/Reference.swift"));
    }
    let bridge = if reference {
        "#include \"Clock.h\"\n"
    } else {
        "#include \"Session.h\"\n#include \"Links.h\"\n#include \"Clock.h\"\n"
    };
    let mut bridge = if resident.is_some() {
        format!(
            "{bridge}#include \"{}\"\n",
            root().join("apple/development/Host.h").display()
        )
    } else {
        bridge.into()
    };
    if resident.is_some_and(|(_, _, kind)| kind.calls()) {
        sources.push(root().join("apple/development/AppCalls.swift"));
        bridge += &format!(
            "#include \"{}\"\n",
            root().join("apple/development/AppCalls.h").display()
        );
    }
    if canvas {
        bridge += "#include \"Canvas.h\"\n";
        bridge += &canvas::header();
        if canvas_images {
            bridge += "bool exact_canvas_waiting_on_mount(const void *);\n";
            bridge += "bool exact_canvas_image_sizes(void *, const void *, const ExactSceneNaturalImageSize *, size_t, const uint8_t *, size_t);\n";
        }
        sources.extend(
            ["CanvasPublication", "CanvasView", "ResidentCanvas"]
                .map(|name| root().join(format!("apple/canvas/swift/{name}.swift"))),
        );
    }
    fs::write(out.join("Bridge.h"), bridge).map_err(|e| e.to_string())?;
    let mut args = strings(&[
        "--sdk",
        sdk_name,
        "swiftc",
        "-parse-as-library",
        SWIFT_OPTIMIZATION,
        "-whole-module-optimization",
        "-swift-version",
        "5",
        "-module-name",
        "ExactHello",
        "-sdk",
        &sdk,
        "-target",
        triple,
        "-import-objc-header",
    ]);
    args.push(out.join("Bridge.h").display().to_string());
    source_paths(&mut args, &out, &sdk);
    for directory in [out.clone(), root().join("apple/include")] {
        args.extend(["-I".into(), directory.display().to_string()]);
    }
    let ordinary_resident = resident.filter(|(_, _, kind)| !kind.draws());
    if let Some((_, _, kind)) = ordinary_resident {
        args.extend(prebuilt::Recipe::new(kind).ordinary_swift_flags());
    }
    if let Some(canvas) = canvas_product {
        args.extend(canvas.swift_input_flags());
        if simulator && canvas.fixture {
            args.extend(strings(&["-D", "CANVAS_ACCEPTANCE"]));
            sources.push(root().join("apple/tool/tests/canvas/ResidentPixels.swift"));
        }
        args.extend(strings(&["-D", "CANVAS"]));
        if development {
            args.extend(strings(&["-D", "CANVAS_DEVELOPMENT"]));
        }
    }
    if images && ordinary_resident.is_none() {
        args.extend(strings(SWIFT_IMAGES));
    }
    if vectors {
        if ordinary_resident.is_none() {
            args.extend(strings(SWIFT_VECTORS));
        }
        let archive = vectors::swift(&out, &sdk, triple, development, swift_cache_root)?;
        if !compile_only {
            args.push(archive.display().to_string());
        }
        args.extend(["-I".into(), out.display().to_string()]);
    }
    if native_hints && ordinary_resident.is_none() {
        args.extend(strings(SWIFT_NATIVE_HINTS));
    }
    if scene_admission && ordinary_resident.is_none() {
        args.extend(strings(SWIFT_SCENE_ADMISSION));
    }
    if field_change && ordinary_resident.is_none() {
        args.extend(strings(&["-D", "FIELD_CHANGE"]));
    }
    if !development {
        args.extend(strings(&["-Xfrontend", "-disable-reflection-metadata"]));
        if !compile_only {
            args.extend(strings(&["-Xlinker", "-no_function_starts"]));
        }
    }
    if let Some((_, _, kind)) = resident.filter(|(_, _, kind)| kind.draws()) {
        args.extend(prebuilt::Recipe::new(kind).swift_defines());
        args.extend(strings(&["-D", "FIELD_POLICY", "-D", "FIELD_INPUT"]));
        for (needed, flag) in [
            (accessibility_hidden, "ACCESSIBILITY_HIDDEN"),
            (prompt_fields, "PROMPT_FIELDS"),
            (field_keys, "FIELD_KEYS"),
            (hover, "HOVER"),
        ] {
            if needed {
                args.extend(strings(&["-D", flag]));
            }
        }
        if canvas_images {
            args.extend(strings(&["-D", "IMAGES", "-D", "IMAGE_CONTROL_HIT"]));
        }
    } else if ordinary_resident.is_none() {
        for (needed, flag) in [
            (scroll, "SCROLL"),
            (accessibility_hidden, "ACCESSIBILITY_HIDDEN"),
            (reports, "REPORTS"),
            (image_reports, "IMAGE_REPORTS"),
            (clock, "CLOCK"),
            (captured_input_checks, "CAPTURED_INPUT_ACCEPTANCE"),
            (
                sources.iter().any(|p| p.ends_with("TransportHost.swift")),
                "TRANSPORT",
            ),
            (heading, "HEADING"),
            (button, "BUTTON"),
            (field, "FIELD"),
            (field_policy, "FIELD_POLICY"),
            (field_input, "FIELD_INPUT"),
            (field_keys, "FIELD_KEYS"),
            (hover, "HOVER"),
            (appearance, "APPEARANCE"),
            (box_paint, "BOX_PAINT"),
            (text_styles, "TEXT_STYLES"),
            (typography, "TYPOGRAPHY"),
            (native_hints, "NATIVE_HINTS"),
            (alerts, "ALERTS"),
            (prompt_fields, "PROMPT_FIELDS"),
            (visual_effects, "VISUAL_STYLE"),
            (snap, "SNAP"),
            (nav_chrome, "NAV_CHROME"),
            (hrefs, "HREFS"),
            (viewport, "VIEWPORT"),
            (document_head, "DOCUMENT_HEAD"),
            (landmarks, "LANDMARKS"),
            (colour_scopes, "COLOUR_SCOPES"),
            (navigation_acceptance, "NAVIGATION_ACCEPTANCE"),
            (appearance_acceptance, "APPEARANCE_ACCEPTANCE"),
            (development && app == "apple-tabs", "TABS_ACCEPTANCE"),
            (
                (development || simulator) && app == "apple-alerts",
                "ALERTS_ACCEPTANCE",
            ),
            (development && app == "apple-fields", "FIELDS_ACCEPTANCE"),
            (images, "IMAGES"),
            (image_control_hit, "IMAGE_CONTROL_HIT"),
            (vectors, "VECTORS"),
            (
                vectors && development && app.starts_with("apple-vectors"),
                "VECTOR_ACCEPTANCE",
            ),
            (accessibility, "ACCESSIBILITY"),
            (test_identifiers, "TEST_IDENTIFIERS"),
            (
                simulator && images && accessibility,
                "IMAGE_ACCESSIBILITY_ACCEPTANCE",
            ),
            (
                accessibility && development && (accessibility_fixture || resident.is_some()),
                "ACCESSIBILITY_ACCEPTANCE",
            ),
            (
                images && development && app == "apple-images",
                "IMAGE_ACCEPTANCE",
            ),
            (list_checks, "LIST_ACCEPTANCE"),
            (navigation, "NAVIGATION"),
            (routed_paint, "ROUTED_PAINT"),
            (app == "notes", "NOTES"),
            (reference, "REFERENCE"),
            (development, "DEVELOPMENT"),
        ] {
            if needed {
                args.extend(strings(&["-D", flag]));
            }
        }
    }
    if let Some(selected) = selected_inputs.filter(|_| ordinary_resident.is_none()) {
        args.extend(strings(&["-D", "CAPTURED_SESSION"]));
        if selected.clock {
            args.extend(strings(&["-D", "CAPTURED_CLOCK"]));
        }
        if selected.shown {
            args.extend(strings(&["-D", "CAPTURED_SHOWN"]));
        }
    }
    if simulator || notes_checks {
        sources.push(root().join("apple/swift/Observation.swift"));
    }
    if simulator {
        let paging_fixture = matches!(
            app,
            "nested-paging" | "nested-paging-direct" | "nested-paging-placements"
        );
        if paging_fixture {
            sources.extend(
                ["Witness.swift", "PlacementWitness.swift"]
                    .map(|file| root().join("apple/tool/tests/nested_paging").join(file)),
            );
            args.extend(strings(&["-D", "NESTED_PAGING_FIXTURE"]));
        }
        if app == "scene-admission" || (canvas && development) {
            sources.push(root().join("apple/tool/tests/scene_admission/ScrollGeometry.swift"));
        }
        if app == "scene-admission" {
            sources.push(root().join("apple/tool/tests/scene_admission/Read.swift"));
            args.extend(strings(&["-D", "SCENE_ADMISSION_ACCEPTANCE"]));
        }
        if ["dialog-access", "sheet-access", "nested-sheet-access"].contains(&app) {
            sources.push(root().join("apple/tool/tests/dialog_access/Witness.swift"));
            args.extend(strings(&["-D", "DIALOG_ACCESS_FIXTURE"]));
        }
        if navigation && resident.is_none() {
            sources.push(root().join("apple/tool/tests/navigation/Walk.swift"));
        }
        if app == "phase-urls" || app.starts_with("phase-urls-") {
            args.extend(strings(&["-D", "NAV_POP_ACCEPTANCE"]));
        }
        if app == "native-callbacks" || app.starts_with("native-callbacks-") {
            sources.push(root().join("apple/tool/tests/navigation/NativeCallbacks.swift"));
            args.extend(strings(&["-D", "NATIVE_CALLBACK_ACCEPTANCE"]));
        }
        if !reference {
            sources.push(root().join("apple/swift/AppliedTree.swift"));
        }
        args.extend(strings(SWIFT_OBSERVATION));
        let mut clock = strings(&[
            "--sdk",
            sdk_name,
            "clang",
            "-target",
            triple,
            "-isysroot",
            &sdk,
            "-Oz",
            "-c",
        ]);
        clock.extend([
            root().join("apple/swift/Clock.c").display().to_string(),
            "-I".into(),
            root().join("apple/include").display().to_string(),
            "-o".into(),
            out.join("Clock.o").display().to_string(),
        ]);
        run("xcrun", &clock)?;
        if !compile_only {
            args.push(out.join("Clock.o").display().to_string());
        }
    }
    args.extend(
        sources
            .iter()
            .filter(|path| {
                !compile_only || path.extension().is_none_or(|extension| extension != "a")
            })
            .map(|path| path.display().to_string()),
    );
    let piece = if resident.is_some() {
        "development"
    } else if image_reports {
        "image_reports"
    } else if vectors && clock {
        "vectors"
    } else if images || vectors {
        if clock {
            "images"
        } else {
            "images_shown"
        }
    } else if input_catalogue {
        if !clock {
            "shown"
        } else if typography && !native_hints {
            "images"
        } else {
            "inputs"
        }
    } else if request_catalogue {
        "transport"
    } else {
        "session"
    };
    if compile_only && !reference {
        captured_inputs::check_clock(clock, selected_inputs, piece, &args)?;
    }
    if compile_only {
        args.extend(strings(&["-emit-object", "-o"]));
        args.push(out.join("ExactHello.o").display().to_string());
        run_swift(&args, swift_cache_root)?;
        return Ok(None);
    }
    if let Some(canvas) = canvas_product {
        args.push(canvas.archive.display().to_string());
    } else if !reference {
        let target = catalogue::target(simulator);
        let catalogue = if vectors && scene_admission {
            "rust-vectors-admission"
        } else if vectors && native_hints {
            "rust-vectors-native"
        } else if vectors && typography {
            "rust-vectors-typography"
        } else if vectors {
            "rust-vectors"
        } else if scene_admission {
            "rust-admission"
        } else if native_hints {
            "rust-native"
        } else if typography {
            "rust-typography"
        } else {
            "rust"
        };
        let catalogue = if let Some((_, _, kind)) = resident {
            prebuilt::Recipe::new(kind).archive().into()
        } else if vectors && images {
            format!("{catalogue}-images")
        } else {
            catalogue.into()
        };
        let archive = archive_root.join(format!(
            "{catalogue}/{target}/release/libexact_apple_{piece}.a"
        ));
        if !archive.is_file() {
            return Err(Failure::environment(format!(
                "missing archive for {target}; run exact-apple-tool prebuild {platform}"
            )));
        }
        args.push(archive.display().to_string());
        if unused {
            args.extend(
                [
                    transport::archive(&out, &sdk, triple, development)?,
                    archive.with_file_name("libexact_apple_transport.a"),
                ]
                .iter()
                .map(|p| p.display().to_string()),
            );
        }
    }
    args.extend(strings(SWIFT_FRAMEWORKS));
    args.push("-liconv".into());
    // LLP 1177.013: re-read on a new OS/device; withdraw below 15 ms paired saving,
    // above 5% unexplained first-commit image growth, or on changed byte/memory cost.
    // Other Apple platforms get no argument: the reading is an iPhone's.
    if launch_link {
        for argument in ["-needed_framework", "SafariServices"] {
            args.extend(strings(&["-Xlinker", argument]));
        }
    }
    args.extend(strings(&[
        "-Xlinker",
        "-dead_strip",
        "-Xlinker",
        "-no_adhoc_codesign",
        "-Xlinker",
        "-map",
        "-Xlinker",
    ]));
    // The linker's default UUID hashes the output, so it keeps the bytes reproducible;
    // dyld refuses to launch an executable without LC_UUID, on a phone and in the simulator.
    args.push(out.join("link.map").display().to_string());
    args.extend(["-o".into(), executable.display().to_string()]);
    run_swift(&args, &out)?;
    if let BuildAction::RecordSwift(selection) = action {
        *selection = prebuilt::swift_flag_selection(&args);
    }
    let symbols = run("xcrun", &["nm".into(), executable.display().to_string()])?;
    fs::write(out.join("symbols.txt"), &symbols).map_err(|e| e.to_string())?;
    let binary = fs::read(&executable).map_err(|e| e.to_string())?;
    let image_roots = crate::selection::image_roots(&symbols);
    if !images && !vectors && !image_roots.is_empty() {
        return Err(format!("an app without images reaches {image_roots:?}; select the image catalogue and Swift sources by use").into());
    }
    let holds = |text: &str| binary.windows(text.len()).any(|w| w == text.as_bytes());
    // The self-open is a development instrument and the event log a simulator one. Each marker
    // must be in the build that has the instrument, so that its absence elsewhere is evidence.
    // UIKit's protocol metadata names sceneDidBecomeActive in every build, so the handler is
    // looked for among the symbols; Swift keeps strings of up to 15 bytes in code, so the
    // markers are longer strings and the property's metadata name.
    let sites_symbol = selected_inputs.map_or_else(
        || "exact_session_development_sites".to_owned(),
        |selected| format!("{}development_sites", selected.prefix()),
    );
    let sites_linked = if development {
        symbols.contains(&sites_symbol)
    } else {
        symbols
            .lines()
            .any(|line| line.ends_with("_development_sites"))
    };
    let markers = [
        (
            "exact_host_create",
            symbols.contains("exact_host_create"),
            resident.is_some(),
        ),
        ("--open-own-url", holds("--open-own-url"), development),
        ("ownURL", holds("ownURL"), development),
        (
            sites_symbol.as_str(),
            sites_linked,
            development && !reference,
        ),
        (
            "accessibility automation entry unavailable",
            holds("accessibility automation entry unavailable"),
            notes_checks,
        ),
        (
            "revisionWork",
            !reference && symbols.contains("revisionWork"),
            development && !reference,
        ),
        (
            "sceneDidBecomeActive",
            symbols.contains("sceneDidBecomeActive"),
            development,
        ),
        ("org.exact.skeleton", holds("org.exact.skeleton"), simulator),
    ];
    if let Some((marker, found, _)) = markers.iter().find(|(_, found, want)| found != want) {
        let message = if *found {
            format!("the {flavor} {platform} executable holds {marker:?}; compile the self-open under DEVELOPMENT and the event log under OBSERVATION only")
        } else {
            format!("the {flavor} {platform} executable lacks {marker:?}, so its absence elsewhere proves nothing; name a marker the instrument links")
        };
        return Err(Failure::finding(
            message,
            &[
                "cargo",
                "run",
                "-p",
                "exact-apple-tool",
                "--",
                "build",
                platform,
            ],
        ));
    }
    run("xcrun", &["strip".into(), executable.display().to_string()])?;
    fs::write(bundle.join("Info.plist"), plist(&identifier, images)).map_err(|e| e.to_string())?;
    if simulator {
        run(
            "/usr/bin/codesign",
            &[
                "--force".into(),
                "--sign".into(),
                "-".into(),
                bundle.display().to_string(),
            ],
        )?;
    }
    let executable_bytes = fs::metadata(&executable).map_err(|e| e.to_string())?.len();
    let ledger = ledger::of_bundle(&out.join("link.map"), &bundle, &executable)?;
    let bundle_bytes = directory_bytes(&bundle)?;
    if ledger.values().sum::<u64>() != bundle_bytes {
        return Err(Failure::Internal(format!(
            "the ledger attributes {} of the bundle's {bundle_bytes} bytes",
            ledger.values().sum::<u64>()
        )));
    }
    let product = Product {
        bundle_bytes,
        bundle,
        executable,
        identifier,
        executable_bytes,
        ledger,
    };
    fs::write(
        out.join("product.json"),
        serde_json::to_vec_pretty(&product).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    Ok(Some(product))
}

pub fn outcome(product: &Product) -> Result<Outcome> {
    let mut outcome = Outcome::new(
        serde_json::to_value(product).unwrap(),
        "The Apple bundle is linked.",
    );
    for path in [
        product.executable.clone(),
        product.bundle.join("Info.plist"),
        product.bundle.parent().unwrap().join("link.map"),
    ] {
        outcome.artifacts.push(artifact(&path)?);
    }
    let plan = product.bundle.join("hello.plan");
    if plan.exists() {
        outcome.artifacts.push(artifact(&plan)?);
    }
    Ok(outcome)
}

fn directory_bytes(path: &Path) -> Result<u64> {
    let mut bytes = 0;
    for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        bytes += if entry.path().is_dir() {
            directory_bytes(&entry.path())?
        } else {
            entry.metadata().map_err(|e| e.to_string())?.len()
        };
    }
    Ok(bytes)
}

fn plist(identifier: &str, images: bool) -> String {
    plist_with_network(identifier, "Hello", images, false)
}
fn plist_with_network(identifier: &str, name: &str, images: bool, identifiers: bool) -> String {
    let network = if images {
        "<key>NSAppTransportSecurity</key><dict><key>NSAllowsLocalNetworking</key><true/></dict>"
    } else {
        ""
    };
    let identifiers = if identifiers {
        "<key>ExactTestIdentifiers</key><true/>"
    } else {
        ""
    };
    let name = name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>{identifier}</string>
<key>CFBundleExecutable</key><string>Hello</string>
<key>CFBundleName</key><string>{name}</string><key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string><key>CFBundleShortVersionString</key><string>1.0</string>
<key>MinimumOSVersion</key><string>16.0</string><key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
<key>UILaunchScreen</key><dict/><key>UIStatusBarHidden</key><true/><key>UIViewControllerBasedStatusBarAppearance</key><false/>
<key>CFBundleURLTypes</key><array><dict><key>CFBundleURLSchemes</key><array><string>exact3</string></array></dict></array>
<key>UIApplicationSceneManifest</key><dict><key>UIApplicationSupportsMultipleScenes</key><false/>
<key>UISceneConfigurations</key><dict><key>UIWindowSceneSessionRoleApplication</key><array><dict>
<key>UISceneConfigurationName</key><string>Exact</string><key>UISceneClassName</key><string>UIWindowScene</string>
<key>UISceneDelegateClassName</key><string>ExactHello.SceneDelegate</string></dict></array></dict></dict>
{network}{identifiers}</dict></plist>
"#
    )
}

#[path = "../../transport/build.rs"]
mod transport;
pub use transport::byte_specimens;

fn launch_link(manifest: &serde_json::Value) -> Result<bool> {
    let Some(apple) = manifest.get("apple") else {
        return Ok(true);
    };
    let apple = apple
        .as_object()
        .ok_or("apple must be an object; use {\"launchLink\": false} to opt out")?;
    apple.get("launchLink").map_or(Ok(true), |value| {
        value
            .as_bool()
            .ok_or_else(|| "apple.launchLink must be true or false; use false to opt out".into())
    })
}

#[cfg(test)]
#[path = "launch_link_tests.rs"]
mod launch_link_tests;
