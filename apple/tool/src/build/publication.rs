//! The signed product and the decisions returned by its build.
use super::*;
use exact_session_host::{BuildInput, BuildRecord};

#[derive(Serialize)]
#[serde(transparent)]
pub struct Publication {
    product: Product,
    #[serde(skip)]
    build: BuildRecord,
    #[serde(skip)]
    _output: fs::File,
}

pub(super) struct Output<'a> {
    pub(super) path: &'a Path,
    lock: fs::File,
}

impl<'a> Output<'a> {
    pub(super) fn claim(path: &'a Path) -> Result<Self> {
        fs::create_dir_all(path).map_err(|e| e.to_string())?;
        let lock = fs::File::open(path).map_err(|e| e.to_string())?;
        lock.try_lock().map_err(|e| {
            format!("resident output {} is unavailable: {e}; wait for its owning session or use another output directory", path.display())
        })?;
        Ok(Self { path, lock })
    }
}

impl std::ops::Deref for Publication {
    type Target = Product;

    fn deref(&self) -> &Product {
        &self.product
    }
}

impl Publication {
    pub(super) fn new(product: Product, build: BuildRecord, output: Output<'_>) -> Self {
        Self {
            product,
            build,
            _output: output.lock,
        }
    }

    pub fn build(&self) -> &BuildRecord {
        &self.build
    }

    pub fn replace(
        &self,
        session: &str,
        out: &Path,
        source: &Path,
        input: Option<BuildInput>,
    ) -> Result<Self> {
        prebuilt::stamp_with(
            session,
            Output::claim(out)?,
            source,
            |_| Ok(()),
            Some(self),
            input,
        )
    }
}
