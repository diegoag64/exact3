use crate::*;
use std::path::PathBuf;

type Sites = dyn Fn(u8, u64) -> Option<(PathBuf, u32, u32)>;
pub(crate) struct At {
    pub app: Option<PathBuf>,
    pub map: Box<Sites>,
    pub files: Vec<PathBuf>,
}
impl At {
    pub fn locate(&mut self, index: u64, write: bool) -> Option<Source> {
        let (file, start, end) = (self.map)(u8::from(write), index)?;
        let file_id = self
            .files
            .iter()
            .position(|f| *f == file)
            .unwrap_or(self.files.len());
        if file_id == self.files.len() {
            self.files.push(file);
        }
        Some(Source {
            file: file_id as u32,
            start,
            end,
        })
    }
}
impl Shell {
    /// Install the delivered plan's development table; release callers omit this operation.
    pub fn development_sites(&mut self, bytes: &[u8]) -> Result<(), String> {
        let table = contract::SourceMap::read_development_table(bytes, &self.plan.encode())?;
        let map: Box<Sites> = Box::new(move |kind, id| {
            let site = table.get(kind, id)?;
            Some((PathBuf::from(&site.path), site.range[0], site.range[1]))
        });
        if let Some(at) = self.at.as_mut() {
            at.map = map;
        } else {
            self.at = Some(At {
                app: None,
                map,
                files: vec![],
            });
        }
        Ok(())
    }
    pub(crate) fn inspect(&mut self, question: Question) -> Result<Answered, Verdict> {
        let at = self.at.as_mut().ok_or(Verdict::AppRefused)?;
        match question {
            Question::Sources => Ok(Answered::Texts(
                at.files.iter().map(|f| f.display().to_string()).collect(),
            )),
            Question::Site { node } => {
                let site = self
                    .views
                    .raw(node)
                    .and_then(|raw| self.ids.site(raw))
                    .ok_or(Verdict::AppRefused)?;
                let source = at.locate(site.0 as u64, false).ok_or(Verdict::AppRefused)?;
                let tokens = exact_kernel::StyleId::ALL
                    .iter()
                    .filter_map(|id| {
                        let row = self.ids.theme.row(self.views.raw(node)?, *id)?;
                        Some((id.name().into(), row.text.text().into()))
                    })
                    .collect();
                Ok(Answered::Site(Site { source, tokens }))
            }
            Question::SetToken { name, value } => {
                let app = at.app.clone().ok_or(Verdict::AppRefused)?;
                let edit =
                    contract::forma_params::edit_design_token(&app, &name, &value, |plan, map| {
                        if self.plan.structure() != plan.structure() {
                            return Err("reload the app after a structure change".into());
                        }
                        let old = std::mem::replace(&mut self.plan, plan);
                        self.strings = vm::intern(&self.plan);
                        let memo = self.state.memo.clone();
                        self.state.memo.clear();
                        if self.turn(Cause::Edit(name.clone()), |_, _, _| Ok(()))
                            != Verdict::Accepted
                        {
                            self.plan = old;
                            self.state.memo = memo;
                            self.strings = vm::intern(&self.plan);
                            return Err("repair the refused design before retrying".into());
                        }
                        let table = map.development_table(
                            &self.plan.encode(),
                            app.parent().ok_or("name the app directory")?,
                        )?;
                        self.development_sites(&table)?;
                        Ok(())
                    })
                    .map_err(|_| Verdict::AppRefused)?;
                Ok(Answered::Texts(edit.changed_lines()))
            }
            _ => Err(Verdict::AppRefused),
        }
    }
}
