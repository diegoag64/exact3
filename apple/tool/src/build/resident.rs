//! Rebuild on the Mac, then replay through the same development records.
use super::*;
use exact_session_host::{Answered, CapabilityInfo, Record, Verdict};
use std::ops::Deref;
pub struct Resident {
    launched: Product,
    source: PathBuf,
    design: String,
    session: String,
    pub journal: Vec<Record>,
}
impl Deref for Resident {
    type Target = Product;
    fn deref(&self) -> &Product {
        &self.launched
    }
}
impl Resident {
    pub fn check(session: &str, app: &Path) -> Result<()> {
        if session.is_empty()
            || session.len() > 40
            || !session
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err("session id needs 1..40 ASCII letters, digits or hyphens".into());
        }
        if app.canonicalize().map_err(|e| e.to_string())? != root().join("apps/notes") {
            return Err("the iOS carrier builds apps/notes only; pass its directory".into());
        }
        Ok(())
    }
    pub fn launch(session: &str, out: &Path, app: &Path) -> Result<Self> {
        Self::check(session, app)?;
        let source = out.join("source/app.contract");
        copy(app, source.parent().unwrap())?;
        let design =
            fs::read_to_string(source.with_extension("forma")).map_err(|e| e.to_string())?;
        let launched = build_resident_from(session, out, &source)?;
        Ok(Self {
            launched,
            source,
            design,
            session: session.into(),
            journal: vec![],
        })
    }
    pub fn reset(&mut self) -> Result<()> {
        fs::write(self.source.with_extension("forma"), &self.design).map_err(|e| e.to_string())?;
        self.journal.clear();
        Ok(())
    }
    pub fn edit(&mut self, name: &str, value: &str) -> std::result::Result<Product, String> {
        let start = std::time::Instant::now();
        let mut product = None;
        contract::forma_params::edit_design_token(&self.source, name, value, |_, _| {
            let out = self
                .source
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .join("edited");
            product = Some(
                build_resident_from(&self.session, &out, &self.source)
                    .map_err(|e| e.to_string())?,
            );
            Ok(())
        })?;
        eprintln!(
            "iOS rebuild plan, sites, registry and Swift product: {:.3}s",
            start.elapsed().as_secs_f64()
        );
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
fn copy(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(from).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let target = to.join(path.file_name().ok_or("source has no file name")?);
        if path.is_dir() {
            if !path.ends_with(".exact") {
                copy(&path, &target)?;
            }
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
    let mut issued: Vec<CapabilityInfo> = vec![];
    for record in journal {
        let mut record = record.clone();
        if let Record::Reply { capability, .. } = &mut record {
            if let Some(now) = issued.iter().find(|c| c.ticket == capability.ticket) {
                *capability = now.clone();
            }
        }
        send(&record)?;
        if let Answered::Requests(work) = send(&Record::Requests)? {
            for work in work {
                if !issued.contains(&work.capability) {
                    issued.push(work.capability);
                }
            }
        }
    }
    Ok(())
}
