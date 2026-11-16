use super::*;
pub const DEFAULT_VIEWPORT: Viewport = Viewport {
    width: 390.,
    height: 844.,
    font: 17.,
};
impl<S: Answering> Interim<S> {
    pub fn new(app: &Path, session: u64) -> Result<Self, String> {
        let (plan, map) = contract::compile_path_mapped(app).map_err(|e| e.to_string())?;
        let mut engine = Self::planned(
            plan,
            session,
            Box::new(|| Box::new(exact_kernel::MonospaceMeasurer::default())),
            DEFAULT_VIEWPORT,
            Links::ALL.into(),
            Self::input,
        )?;
        let directory = app
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .canonicalize()
            .map_err(|e| e.to_string())?;
        engine.app = directory.clone();
        let json = map.json(&engine.plan.encode());
        engine.declarations = record::declarations(&json, &directory);
        let table = map.development_table(&engine.plan.encode(), &directory)?;
        engine.development_sites(&table)?;
        engine.edit = Some(edit::<S>);
        Ok(engine)
    }
    /// Replace only the design publication of the running plan. Node and code sites stay valid.
    /// The runner refuses a structural change before touching state or pending work.
    pub fn replace_design_plan(&mut self, bytes: &[u8]) -> Result<(), String> {
        let plan = Plan::decode(bytes).map_err(|e| e.to_string())?;
        self.runner
            .as_mut()
            .ok_or("open the app before editing")?
            .replace_design_plan(plan.clone())
            .map_err(|e| format!("{e:?}"))?;
        self.plan = plan;
        Ok(())
    }
    /// Install the delivered plan's development table; release callers omit this operation.
    pub fn development_sites(&mut self, bytes: &[u8]) -> Result<(), String> {
        let table = contract::SourceMap::read_development_table(bytes, &self.plan.encode())?;
        self.map = Some(Box::new(move |at, files| {
            let (kind, id) = match at {
                At::Write(pc) => (1, pc),
                At::Node(node) => (0, node as u64),
            };
            let site = table.get(kind, id)?;
            let file = PathBuf::from(&site.path);
            let index = files.iter().position(|f| f == &file).unwrap_or(files.len());
            if index == files.len() {
                files.push(file);
            }
            Some(Source {
                file: index as u32,
                start: site.range[0],
                end: site.range[1],
            })
        }));
        Ok(())
    }
}
fn edit<S: Answering>(
    me: &mut Interim<S>,
    name: String,
    value: String,
) -> Result<Answered, Verdict> {
    let edit = contract::forma_params::edit_design_token(
        &me.app.join("app.contract"),
        &name,
        &value,
        |plan, map| {
            let table = map.development_table(&plan.encode(), &me.app)?;
            me.replace_design_plan(&plan.encode())?;
            me.development_sites(&table)?;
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
