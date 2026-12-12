//! A slow disk ends the prefix instead of blocking the next frame or dropping inputs.
use crate::{log, Game, Result};
use exact_game_xr::{
    trace::{Frame, Recording, MAX_FRAMES},
    XrInput,
};
use std::{
    fs::File,
    sync::mpsc::{sync_channel, SyncSender},
    thread::{self, JoinHandle},
};

pub(crate) struct Capture {
    sender: Option<SyncSender<Frame>>,
    worker: Option<JoinHandle<()>>,
}
impl Capture {
    pub fn start(file: File, id: &str) -> Result<Self> {
        let build = std::env::var("EXACT_XR_BUILD")
            .unwrap_or_else(|_| option_env!("EXACT_XR_BUILD").unwrap_or("local").to_owned());
        let mut tape = Recording::new(file, id, &build)?;
        let (sender, receiver) = sync_channel(180);
        let worker = thread::Builder::new()
            .name("XR recording".into())
            .spawn(move || {
                for frame in receiver.iter().take(MAX_FRAMES) {
                    if let Err(e) = tape.append(&frame) {
                        log(true, &format!("recording stopped: {e}"));
                        break;
                    }
                }
            })?;
        log(false, "recording XR input");
        Ok(Self {
            sender: Some(sender),
            worker: Some(worker),
        })
    }
    pub fn frame(
        &self,
        game: &impl Game,
        time: i64,
        input: XrInput,
        focused: bool,
        epoch: u64,
    ) -> bool {
        let f = Frame {
            time,
            input,
            focused,
            epoch,
            tick: game.replay_tick(),
            digest: game.replay_digest(),
            scene: game.performance_scene().into(),
        };
        if self.sender.as_ref().unwrap().try_send(f).is_err() {
            log(
                true,
                "recording stopped at size limit or writer unavailable",
            );
            return false;
        }
        true
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
