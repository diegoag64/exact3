//! Stamp one cached host, then replay through the same development records.
use super::*;
use exact_session_host::{Answered, CapabilityInfo, Record, Verdict};
pub struct Resident {
    launched: Product,
    source: PathBuf,
    design: Option<String>,
    session: String,
    pub journal: Vec<Record>,
}
impl std::ops::Deref for Resident {
    type Target = Product;
    fn deref(&self) -> &Product {
        &self.launched
    }
}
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
    pub fn launch(session: &str, out: &Path, app: &Path) -> Result<Self> {
        Self::launch_with(session, out, app, |_| Ok(()))
    }
    pub fn launch_with(
        session: &str,
        out: &Path,
        app: &Path,
        stage: impl FnMut(&str) -> Result<()>,
    ) -> Result<Self> {
        Self::check(session, app)?;
        let source = out.join("source/app.contract");
        if source.parent().unwrap().exists() {
            fs::remove_dir_all(source.parent().unwrap()).map_err(|e| e.to_string())?;
        }
        copy(app, source.parent().unwrap())?;
        let design = match fs::read_to_string(source.with_extension("forma")) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string().into()),
        };
        let launched = prebuilt::stamp_with(session, out, &source, stage)?;
        Ok(Self {
            launched,
            source,
            design,
            session: session.into(),
            journal: vec![],
        })
    }
    pub fn reset(&mut self) -> Result<()> {
        if let Some(design) = &self.design {
            fs::write(self.source.with_extension("forma"), design).map_err(|e| e.to_string())?;
        }
        self.journal.clear();
        Ok(())
    }
    pub fn edit(&mut self, name: &str, value: &str) -> std::result::Result<Product, String> {
        let mut product = None;
        contract::forma_params::edit_design_token(&self.source, name, value, |_, _| {
            let out = self.source.parent().unwrap().with_file_name("edited");
            product =
                Some(self::product(&self.session, &out, &self.source).map_err(|e| e.to_string())?);
            Ok(())
        })?;
        product.ok_or("the compiler published no product; rebuild the app".into())
    }
    pub fn record(&mut self, record: Record, answer: &Answered) {
        if matches!(
            (&record, answer),
            (Record::Open(_), Answered::Opened(Ok(_)))
                | (
                    Record::Press(_) | Record::Type { .. } | Record::Back,
                    Answered::Input { .. }
                )
                | (Record::Reply { .. }, Answered::Replied(Verdict::Accepted))
                | (Record::Cancelled, Answered::Cancelled(_))
        ) {
            self.journal.push(record);
        }
    }
}
fn product(session: &str, out: &Path, source: &Path) -> Result<Product> {
    prebuilt::stamp(session, out, source)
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
pub fn replay<E>(
    journal: &[Record],
    mut send: impl FnMut(&Record) -> std::result::Result<Answered, E>,
) -> std::result::Result<(), E> {
    let mut issued: BTreeMap<_, CapabilityInfo> = BTreeMap::new();
    for mut record in journal.iter().cloned() {
        if let Record::Reply { capability, .. } = &mut record {
            if let Some(now) = issued.get(&capability.ticket) {
                *capability = now.clone();
            }
        }
        send(&record)?;
        if let Answered::Requests(work) = send(&Record::Requests)? {
            issued.extend(
                work.into_iter()
                    .map(|w| (w.capability.ticket, w.capability)),
            );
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
