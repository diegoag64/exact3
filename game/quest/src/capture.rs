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
        &mut self,
        game: &impl Game,
        time: i64,
        input: XrInput,
        focused: bool,
        epoch: u64,
    ) -> bool {
        self.enqueue(|| Frame {
            time,
            input,
            focused,
            epoch,
            tick: game.replay_tick(),
            digest: game.replay_digest(),
            scene: game.performance_scene().into(),
        })
    }

    fn enqueue(&mut self, frame: impl FnOnce() -> Frame) -> bool {
        let Some(sender) = &self.sender else {
            return false;
        };
        if sender.try_send(frame()).is_err() {
            // Close the prefix immediately. Only session teardown joins the writer.
            self.sender.take();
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

#[test]
fn saturated_queue_closes_the_prefix_without_waiting_for_disk() {
    let (sender, receiver) = sync_channel::<Frame>(1);
    let (release, stalled) = sync_channel(1);
    let worker = thread::spawn(move || {
        stalled.recv().unwrap();
        assert_eq!(receiver.recv().unwrap().time, 1);
        assert!(receiver.recv().is_err());
    });
    let mut capture = Capture {
        sender: Some(sender),
        worker: Some(worker),
    };
    let sample = |time| Frame {
        time,
        input: XrInput::default(),
        focused: true,
        epoch: 1,
        tick: 0,
        digest: None,
        scene: String::new(),
    };
    assert!(capture.enqueue(|| sample(1)));
    assert!(!capture.enqueue(|| sample(2)));
    assert!(capture.sender.is_none());
    assert!(!capture.enqueue(|| panic!("stopped capture sampled game state")));
    let worker = capture.worker.take().unwrap();
    assert!(!worker.is_finished());
    release.send(()).unwrap();
    worker.join().unwrap();
}
