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
        reject_swift(app, app)?;
        Ok(())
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
        prebuilt::stamp_with(session, output, &source, app, stage, None, None)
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

/// Refuse styles the resident catalogue cannot present, before building a carrier or bundle.
pub fn check_styles(plan: &exact_plan::Plan) -> Result<()> {
    let refusals = crate::selection::style_refusals(plan);
    if refusals.is_empty() {
        Ok(())
    } else {
        Err(format!("UIKit cannot present {refusals:?}; remove those styles or add their scene and applier translation").into())
    }
}
