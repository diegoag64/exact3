//! Atomic monotonic `(mount_id, save_seq)` save writer implementing
//! `exact_game_mount::FrameHost::envelope` (`LLP 1183.014` N8, LLP 1183.026 A5).

use exact_game_host::Refusal;
use std::fs;
use std::path::{Path, PathBuf};

/// Monotonic save sequence identifier preventing stale mounts/writers from
/// overwriting a newer save envelope.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct SaveSeq {
    pub mount_id: u64,
    pub seq: u64,
}

/// Writes numbered save envelopes atomically via temp-file + rename and sets
/// refused/corrupt envelopes aside without clobbering good data.
#[derive(Clone, Debug)]
pub struct AtomicSaveWriter {
    dir: PathBuf,
    game_name: String,
    last_written: SaveSeq,
}

impl AtomicSaveWriter {
    pub fn open(dir: impl AsRef<Path>, game_name: impl Into<String>) -> Result<Self, Refusal> {
        let dir = dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir)
            .map_err(|e| Refusal(format!("create Android save dir failed: {e}")))?;
        let game_name = game_name.into();
        let last_written = Self::read_latest_seq(&dir, &game_name);
        Ok(Self {
            dir,
            game_name,
            last_written,
        })
    }

    pub fn last_written(&self) -> SaveSeq {
        self.last_written
    }

    fn meta_path(&self) -> PathBuf {
        self.dir.join(format!("{}.seq", self.game_name))
    }

    fn save_path(&self) -> PathBuf {
        self.dir.join(format!("{}.save", self.game_name))
    }

    fn aside_path(&self, seq: SaveSeq) -> PathBuf {
        self.dir.join(format!(
            "{}.aside-{}-{}.save",
            self.game_name, seq.mount_id, seq.seq
        ))
    }

    fn read_latest_seq(dir: &Path, game_name: &str) -> SaveSeq {
        let path = dir.join(format!("{game_name}.seq"));
        let Ok(text) = fs::read_to_string(path) else {
            return SaveSeq::default();
        };
        let mut parts = text.trim().split(':');
        let mount_id = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let seq = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        SaveSeq { mount_id, seq }
    }

    /// Writes `bytes` at `seq` atomically, refusing any `seq <= last_written`.
    /// When `aside` is `Some(_)`, preserves the refused original bytes in a
    /// sidecar `.aside-*` file before returning.
    pub fn write_envelope(
        &mut self,
        seq: SaveSeq,
        bytes: &[u8],
        aside: Option<&Refusal>,
    ) -> Result<(), Refusal> {
        if let Some(_reason) = aside {
            let aside_file = self.aside_path(seq);
            let tmp = self.dir.join(format!("{}.aside.tmp", self.game_name));
            fs::write(&tmp, bytes)
                .map_err(|e| Refusal(format!("write aside temp save failed: {e}")))?;
            fs::rename(&tmp, &aside_file)
                .map_err(|e| Refusal(format!("rename aside save failed: {e}")))?;
            return Ok(());
        }
        if seq <= self.last_written {
            return Err(Refusal(format!(
                "refused stale save sequence {seq:?} (newest written is {:?})",
                self.last_written
            )));
        }
        let tmp_save = self.dir.join(format!("{}.save.tmp", self.game_name));
        fs::write(&tmp_save, bytes).map_err(|e| Refusal(format!("write temp save failed: {e}")))?;
        fs::rename(&tmp_save, self.save_path())
            .map_err(|e| Refusal(format!("rename save failed: {e}")))?;

        let tmp_meta = self.dir.join(format!("{}.seq.tmp", self.game_name));
        fs::write(&tmp_meta, format!("{}:{}\n", seq.mount_id, seq.seq))
            .map_err(|e| Refusal(format!("write temp seq failed: {e}")))?;
        fs::rename(&tmp_meta, self.meta_path())
            .map_err(|e| Refusal(format!("rename seq failed: {e}")))?;
        self.last_written = seq;
        Ok(())
    }

    pub fn read_latest(&self) -> Option<Vec<u8>> {
        fs::read(self.save_path()).ok()
    }
}
