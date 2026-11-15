use super::*;

#[derive(Clone, Debug)]
struct Payload {
    entered: mpsc::Sender<()>,
    release: Arc<Mutex<Receiver<()>>>,
}
impl Drop for Payload {
    fn drop(&mut self) {
        self.entered.send(()).unwrap();
        self.release.lock().unwrap().recv().unwrap();
    }
}
struct Empty;
impl Engine for Empty {
    type Capability = Payload;
    fn info(_: &Payload) -> CapabilityInfo {
        unreachable!()
    }
    fn post(&mut self, _: Event) -> Verdict {
        unreachable!()
    }
    fn run(&mut self) -> Verdict {
        unreachable!()
    }
    fn sync(&mut self, _: Question) -> Result<Answered, Verdict> {
        unreachable!()
    }
    fn deliver(&mut self, _: &Payload, _: Reply) -> Verdict {
        unreachable!()
    }
    fn resize(&mut self, _: Viewport) -> Verdict {
        unreachable!()
    }
    fn acknowledge(&mut self, _: Acknowledgement) -> Verdict {
        unreachable!()
    }
    fn refuse(&mut self, _: Acknowledgement) -> Verdict {
        unreachable!()
    }
    fn open(&mut self, _: &str) -> Result<String, Refusal> {
        unreachable!()
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        Ok(None)
    }
    fn take_work(&mut self) -> Vec<Work<Payload>> {
        vec![]
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        vec![]
    }
    fn url(&self) -> String {
        "/".into()
    }
    fn turns(&self, _: u64) -> Vec<Turn> {
        unreachable!()
    }
}
#[test]
fn queued_payload_destruction_leaves_terminal_mailbox_readable() {
    let (construct, wait) = channel();
    let (entered, dropping) = channel();
    let (release, released) = channel();
    let w = Worker::start(
        8,
        move || {
            wait.recv().unwrap();
            Empty
        },
        || {},
    )
    .unwrap();
    let sequence = w
        .deliver(
            Payload {
                entered,
                release: Arc::new(Mutex::new(released)),
            },
            reply(),
        )
        .unwrap();
    let mailbox = w.mailbox();
    drop(w);
    construct.send(()).unwrap();
    dropping.recv_timeout(Duration::from_secs(2)).unwrap();
    let (read, result) = channel();
    let reader = std::thread::spawn(move || {
        let start = Instant::now();
        let publication = mailbox.drain();
        let _ = read.send((start.elapsed(), publication.notifications));
    });
    let seen = result.recv_timeout(Duration::from_millis(5));
    release.send(()).unwrap();
    reader.join().unwrap();
    let (elapsed, notifications) = seen.expect("mailbox read waits for a queued destructor");
    println!("terminal mailbox read during blocked destruction: {elapsed:?}");
    assert!(elapsed < Duration::from_millis(5));
    assert!(
        matches!(notifications.as_slice(), [Notification::Stopped { unrun, panicked: false }] if *unrun == [sequence])
    );
}
