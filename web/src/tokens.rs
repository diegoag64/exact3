use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

// Covered rows keep their accepted lexical values. Their fixed style is read at the DOM write.
pub(crate) fn retained(flat: bool) -> String {
    let (name, site) = if flat {
        (" retainedRegion", ",site")
    } else {
        ("", "")
    };
    format!("function{name}(id,key,visible,version,compute,members{site}){{\nconst old=regionCache.get(id+'|'+key);\nreturn region(id,key,visible||!old||!old.value.length||(typeof hostReading!=='undefined'&&hostReading),version,compute,members{site});\n}}")
}

#[derive(PartialEq, Eq)]
pub(crate) struct EditScript {
    pub viewport: String,
    pub viewport_meta: String,
    pub startup: String,
    pub rows: String,
    pub activation: String,
    pub tab_keys: Option<bool>,
}

#[derive(PartialEq, Eq)]
struct Shape {
    paired_documents: BTreeSet<String>,
    mode_css: BTreeMap<String, String>,
    scripts: BTreeMap<String, EditScript>,
}

/// A host's launched design and source and the edits it has accepted; no file writes.
pub struct Design {
    app: PathBuf,
    fragment: Option<String>,
    launched: (String, String),
    current: String,
    source: String,
    /// The current development page's scripts with their style and site tables taken out,
    /// once a typed edit has needed them.
    shape: Option<Shape>,
}
impl Design {
    pub fn read(app: &Path) -> Result<Self, String> {
        let current = match std::fs::read_to_string(app.join("app.forma")) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("Read the launched design: {e}; restore app.forma")),
        };
        let source = std::fs::read_to_string(app.join("app.contract"))
            .map_err(|e| format!("Read the launched source: {e}; restore app.contract"))?;
        Ok(Self {
            app: app.into(),
            fragment: None,
            launched: (current.clone(), source.clone()),
            current,
            source,
            shape: None,
        })
    }
    /// Read the design of a fragment published into this mount id.
    pub fn read_fragment(app: &Path, mount: &str) -> Result<Self, String> {
        Ok(Self {
            fragment: Some(mount.into()),
            ..Self::read(app)?
        })
    }
    pub fn prepare(&self, name: &str, value: &str) -> Result<(String, serde_json::Value), String> {
        edit_tokens(self, name, value)
    }
    pub fn accept(&mut self, checked: Option<String>) -> Result<(), String> {
        self.current = checked.ok_or("The edit has no checked design; retry the edit")?;
        self.shape = None;
        Ok(())
    }
    /// The source the running page was built from.
    pub fn source(&self) -> &str {
        &self.source
    }
    /// The development styles and sites of the page built from `edited`, refused unless its
    /// scripts, which render the live page, differ from the running page's only in those
    /// tables, so applying them in place leaves it as a rebuilt page would be.
    pub fn prepare_source(&mut self, edited: &str) -> Result<serde_json::Value, String> {
        let (mut candidate, hash) = rebuilt(self, edited)?;
        let shape = take_shape(&mut candidate);
        let same = match &self.shape {
            Some(current) => *current == shape,
            None => take_shape(&mut rebuilt(self, &self.source)?.0) == shape,
        };
        if !same {
            return Err("The edited page differs beyond its styles, so it cannot be kept in place; reopen the page on the edited source".into());
        }
        self.shape.get_or_insert(shape);
        Ok(
            serde_json::json!({"styles":candidate.styles,"sites":candidate.sites,"inputs_sha256":hash}),
        )
    }
    pub fn accept_source(&mut self, checked: Option<String>) -> Result<(), String> {
        self.source = checked.ok_or("The edit has no checked source; retry the edit")?;
        Ok(())
    }
    pub fn reset(&mut self) {
        (self.current, self.source) = self.launched.clone();
        self.shape = None;
    }
}

fn prepare_design(
    app: &Path,
    host: &Design,
    design: &str,
    source: &str,
    census: &mut crate::census::Census,
) -> Result<crate::Prepared, Vec<exact_diag::Diagnostic>> {
    let build = crate::Build {
        app: app.into(),
        out: Default::default(),
        development: true,
        fragment: host.fragment.clone(),
    };
    contract::with_contract_texts(vec![(app.join("app.contract"), source.into())], || {
        contract::with_design_text(&app.join("app.forma"), design.into(), || {
            crate::prepare_recorded(&build, census)
        })
    })
}

/// Prepare the live view with its editable tables held apart from its scripts.
fn rebuilt(design: &Design, source: &str) -> Result<(crate::census::Census, String), String> {
    let app = design.app.canonicalize().map_err(|e| e.to_string())?;
    let mut census = crate::census::Census::design(true);
    let prepared =
        prepare_design(&app, design, &design.current, source, &mut census).map_err(|e| {
            format!(
                "{}; repair the source before editing",
                e.iter()
                    .map(|d| d.message.as_str())
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        })?;
    Ok((census, prepared.inputs_sha256))
}

fn take_shape(census: &mut crate::census::Census) -> Shape {
    Shape {
        paired_documents: census
            .shadow_edit
            .take()
            .expect("edit shadow census")
            .paired_documents,
        mode_css: std::mem::take(&mut census.edit_mode_css),
        scripts: census.edit_scripts.take().expect("edit script census"),
    }
}

/// Check against the host's design, then rebuild the development styles without writing
/// the session's file. The same constant-style lowering prints the publication's table.
fn edit_tokens(
    design: &Design,
    name: &str,
    value: &str,
) -> Result<(String, serde_json::Value), String> {
    let app = design.app.canonicalize().map_err(|e| e.to_string())?;
    let (before, source) = (design.current.as_str(), design.source.as_str());
    let path = app.join("app.forma");
    let entry = app.join("app.contract");
    let texts = || vec![(entry.clone(), source.to_string())];
    let params = contract::with_contract_texts(texts(), || {
        contract::with_design_text(&path, before.into(), || {
            contract::forma_params::params_of(&app.join("app.contract"))
        })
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
    let mut census = crate::census::Census::design(false);
    let prepared = prepare_design(&app, design, &edit.text, source, &mut census).map_err(|e| {
        format!(
            "{name}: {}; repair the design before editing",
            e.iter()
                .map(|d| d.message.as_str())
                .collect::<Vec<_>>()
                .join("; ")
        )
    })?;
    let mut original = crate::census::Census::design(false);
    prepare_design(&app, design, before, source, &mut original)
        .map_err(|_| format!("{name}: rebuild the launched page before editing tokens"))?;
    if original.edit_mode_css != census.edit_mode_css {
        return Err(format!(
            "{name}: editing this token changes a live mode rule; rebuild the page"
        ));
    }
    if original.has_omitted_styles() != census.has_omitted_styles() {
        return Err(format!(
            "{name}: editing this token changes omitted style readers. Change the design and reopen the page."
        ));
    }
    let edited = census
        .shadow_edit
        .take()
        .expect("design emission records shadows");
    if edited.used {
        let original = original
            .shadow_edit
            .expect("design emission records shadows");
        if original.paired_documents != edited.paired_documents {
            return Err(format!(
                "{name}: editing this token changes the document scheme for a paired box-shadow; rebuild the page"
            ));
        }
        if original.alternatives != edited.alternatives {
            return Err(format!(
                "{name}: editing this token changes a live box-shadow; rebuild the page"
            ));
        }
    }
    Ok((
        edit.text,
        serde_json::json!({"styles":census.styles,"sites":census.sites,"inputs_sha256":prepared.inputs_sha256}),
    ))
}
