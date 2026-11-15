use super::*;
pub const DEFAULT_VIEWPORT: Viewport = Viewport {
    width: 390.,
    height: 844.,
    font: 17.,
};
impl Interim {
    pub fn new(app: &Path, session: u64) -> Result<Self, String> {
        let (plan, map) = contract::compile_path_mapped(app).map_err(|e| e.to_string())?;
        let mut engine = Self::planned(plan, session, None, DEFAULT_VIEWPORT, Links::ALL)?;
        let directory = app.parent().ok_or("name the app's app.contract")?;
        engine.app = directory.into();
        engine.development_sites(map);
        engine.edit = Some(edit);
        Ok(engine)
    }
    /// Install the delivered plan's development table; release callers omit this operation.
    pub fn development_sites(&mut self, map: contract::SourceMap) {
        self.map = Some(Box::new(move |at, files| {
            let (file, span) = match at {
                At::Write(pc) => map.write(pc),
                At::Node(node) => map.node_extent(node),
            }?;
            source(files, file, span)
        }));
    }
}
fn edit(me: &mut Interim, name: String, value: String) -> Result<Answered, Verdict> {
    let edit = contract::forma_params::edit_design_token(
        &me.app.join("app.contract"),
        &name,
        &value,
        |plan, map| {
            me.runner
                .as_mut()
                .ok_or("open the app before editing")?
                .replace_design_plan(plan.clone())
                .map_err(|e| format!("{e:?}"))?;
            me.plan = plan;
            me.development_sites(map);
            Ok(())
        },
    )
    .map_err(|_| Verdict::AppRefused)?;
    Ok(Answered::Texts(edit.changed_lines()))
}
pub(super) enum At {
    Write(u64),
    Node(usize),
}
pub(super) type Sites = dyn Fn(At, &mut Vec<PathBuf>) -> Option<Source>;
