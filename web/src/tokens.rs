use std::path::{Path, PathBuf};

/// A host's launched design and the edits it has accepted; no file writes.
pub struct Design {
    app: PathBuf,
    launched: String,
    current: String,
}
impl Design {
    pub fn read(app: &Path) -> Result<Self, String> {
        let current = match std::fs::read_to_string(app.join("app.forma")) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("Read the launched design: {e}; restore app.forma")),
        };
        Ok(Self {
            app: app.into(),
            launched: current.clone(),
            current,
        })
    }
    pub fn prepare(&self, name: &str, value: &str) -> Result<(String, serde_json::Value), String> {
        edit_tokens(&self.app, &self.current, name, value)
    }
    pub fn accept(&mut self, checked: Option<String>) -> Result<(), String> {
        self.current = checked.ok_or("The edit has no checked design; retry the edit")?;
        Ok(())
    }
    pub fn reset(&mut self) {
        self.current = self.launched.clone();
    }
}

/// Check against the host's design, then rebuild the development styles without writing
/// the session's file. The same constant-style lowering prints the publication's table.
fn edit_tokens(
    app: &Path,
    before: &str,
    name: &str,
    value: &str,
) -> Result<(String, serde_json::Value), String> {
    let app = app.canonicalize().map_err(|e| e.to_string())?;
    let path = app.join("app.forma");
    let params = contract::with_design_text(&path, before.into(), || {
        contract::forma_params::params_of(&app.join("app.contract"))
    });
    if params.failed {
        return Err("The launched app did not load; repair its source before editing".into());
    }
    let op = exact_forma::Op::SetToken {
        name: name.into(),
        value: value.into(),
        when: vec![],
        at: None,
        comment: None,
    };
    let edit = exact_forma::apply_all_with(
        before,
        &[op],
        &contract_lower::forma_vocab(),
        &params.folds(&path.to_string_lossy()),
    )
    .map_err(|e| format!("{name}: {e:?}; use a known token and its declared kind"))?;
    let mut census = crate::census::Census::default();
    let build = crate::Build {
        app,
        out: Default::default(),
        development: true,
        fragment: None,
    };
    contract::with_design_text(&path, edit.text.clone(), || {
        crate::prepare_recorded(&build, &mut census)
    })
    .map_err(|e| format!("{name}: {}; repair the design before editing", e.message))?;
    Ok((
        edit.text,
        serde_json::json!({"styles":census.styles,"sites":census.sites}),
    ))
}
