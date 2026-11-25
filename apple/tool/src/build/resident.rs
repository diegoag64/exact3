//! Stamp one cached host from a private copy of the app.
use super::*;
use publication::Output;
pub use publication::Publication;
pub struct Resident;
impl Resident {
    pub fn app_sources(bytes: &[u8]) -> Result<Vec<String>> {
        Ok(exact_engine_interim::Interim::app_sources(bytes)?)
    }
    pub fn check(session: &str, app: &Path) -> Result<()> {
        let valid = session
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if session.is_empty() || session.len() > 40 || !valid {
            return Err("session id needs 1..40 ASCII letters, digits or hyphens".into());
        }
        fs::metadata(app.join("app.contract")).map_err(|e| e.to_string())?;
        reject_swift(app, app)
    }
    pub fn preflight(session: &str, app: &Path) -> Result<Option<PathBuf>> {
        Self::check(session, app)?;
        let id = contract::Manifest::read(app)?.id;
        if !id.split('.').all(|label| {
            !label.is_empty()
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        }) {
            return Err("open ios: invalid app.id; repair ASCII labels in app.json".into());
        }
        let (plan, map) =
            contract::compile_path_mapped(&app.join("app.contract")).map_err(|e| e.to_string())?;
        let mut admission = Admission::default();
        inspect(&plan, &map, app, app, &mut admission)?;
        let names = Self::app_sources(&plan.encode())?;
        let worker = if names.is_empty() {
            None
        } else {
            crate::raise_open_file_limit();
            match exact_engine_carrier::built(app) {
                Ok(worker) => Some(worker),
                Err(error) => {
                    let message = format!(
                        "open ios {id}: app sources {} need a data carrier. {error}",
                        names.join(", ")
                    );
                    admission.push(message.clone().into(), message);
                    None
                }
            }
        };
        admission.finish()?;
        Ok(worker)
    }
    pub fn launch(session: &str, out: &Path, app: &Path) -> Result<Publication> {
        Self::launch_with(session, out, app, |_| Ok(()))
    }
    pub fn launch_with(
        session: &str,
        out: &Path,
        app: &Path,
        stage: impl FnMut(&str) -> Result<()>,
    ) -> Result<Publication> {
        Self::check(session, app)?;
        let output = Output::claim(out)?;
        let source = out.join("source/app.contract");
        if source.parent().unwrap().exists() {
            fs::remove_dir_all(source.parent().unwrap()).map_err(|e| e.to_string())?;
        }
        copy(app, source.parent().unwrap())?;
        prebuilt::stamp_with(session, || Ok(output), &source, app, stage, None, None)
    }
}
pub(super) fn copy(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(from).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let target = to.join(path.file_name().ok_or("source has no file name")?);
        if path.ends_with(".exact") {
            continue;
        }
        if path.is_dir() {
            copy(&path, &target)?;
        } else {
            fs::copy(path, target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
fn reject_swift(app: &Path, directory: &Path) -> Result<()> {
    for entry in fs::read_dir(directory).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("app input is not UTF-8")?;
        if name.starts_with('.') || ["target", "node_modules"].contains(&name) {
            continue;
        }
        if path.is_symlink() {
            continue;
        }
        if path.is_dir() {
            reject_swift(app, &path)?;
        } else if path.extension().and_then(|s| s.to_str()) == Some("swift") {
            return Err(format!("prebuilt iOS development host cannot load app-owned Swift `{}`; supply a native development extension or remove that input", path.strip_prefix(app).map_err(|e| e.to_string())?.display()).into());
        }
    }
    Ok(())
}

#[derive(Default)]
struct Admission(Vec<(Failure, exact_diag::Diagnostic)>);

impl Admission {
    fn push(&mut self, original: Failure, located: String) {
        self.0.push((
            original,
            crate::failure::check_failed(located, &["exact", "open", "ios", "/"]),
        ));
    }

    fn finish(mut self) -> Result<()> {
        match self.0.len() {
            0 => Ok(()),
            1 => Err(self.0.pop().unwrap().0),
            _ => Err(Failure::Admission(
                self.0.into_iter().map(|(_, record)| record).collect(),
            )),
        }
    }
}

/// Run every plan admission check before selecting or linking a resident host.
pub(super) fn admit(
    plan: &exact_plan::Plan,
    map: &contract::SourceMap,
    source_app: &Path,
    data_app: &Path,
) -> Result<(crate::selection::CanvasSelection, Vec<u8>)> {
    let mut admission = Admission::default();
    let qualified = inspect(plan, map, source_app, data_app, &mut admission)?;
    admission.finish()?;
    Ok(qualified)
}

fn inspect(
    plan: &exact_plan::Plan,
    map: &contract::SourceMap,
    source_app: &Path,
    data_app: &Path,
    admission: &mut Admission,
) -> Result<(crate::selection::CanvasSelection, Vec<u8>)> {
    let mut canvas = crate::selection::resident_canvas(plan, data_app)?;
    let located = |node, finding: &str| {
        let message = finding.replace('\n', " ");
        if let Some((file, (start, _))) = map.node(node) {
            let file = file.strip_prefix(source_app).unwrap_or(file);
            format!("{}:{}:{}: {message}", file.display(), start.line, start.col)
        } else {
            message
        }
    };
    let styles = crate::selection::style_refusals(plan);
    for (node, name) in styles {
        let original = format!(
            "UIKit cannot present {:?}; remove those styles or add their scene and applier translation",
            [(node, name)]
        );
        let message = format!(
            "UIKit cannot present {name} on plan node {node}; remove the style or add its scene and applier translation"
        );
        admission.push(original.into(), located(node as usize, &message));
    }
    let canvas_original = canvas.single_refusal.take();
    for (node, message) in std::mem::take(&mut canvas.refusals) {
        let original = Failure::finding(
            canvas_original.as_deref().unwrap_or(&message),
            &["exact", "open", "ios", "/"],
        );
        admission.push(original, located(node, &message));
    }
    if !canvas.drawers.is_empty() {
        for (node, row) in plan.nodes.iter().enumerate() {
            if row.node_type == exact_kernel::NodeType::Svg as u8 {
                let message =
                    "this Canvas 2D catalogue has no Svg companion; separate those compositions";
                admission.push(
                    message.into(),
                    located(node, &format!("{message} (plan node {node})")),
                );
            }
        }
    }
    let vector = exact_vector::bake(plan).unwrap_or_else(|error| {
        let message = format!("SVG bake refused: {error}");
        admission.push(error.into(), message);
        Vec::new()
    });
    Ok((canvas, vector))
}
