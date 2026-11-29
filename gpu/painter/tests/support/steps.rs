//! The painter on a browser's device: completion arrives only after the
//! caller returns to the event loop, so a caller drives `Painter::step` and
//! `Painter::trim_step` once a turn. Each call polls once and submits at
//! most once (once when it reports `Submitted`, never otherwise), and a list
//! of k submissions completes within k turns, plus the turns completion is
//! held back, and a trim in one. A driver that waits inside one turn is
//! refused by the device double at its first repeated poll. Shared by the
//! native test and the WebAssembly module the browser check runs.
use exact_gpu_device::*;
use exact_gpu_painter::*;

/// Replies, and a one-texel readback for each read, released only at the
/// next turn that does not hold them back, as a browser's device releases
/// them after its event loop runs. Frames are validated as the executor of
/// the target validates them.
pub struct Turns {
    table: ResourceTable,
    held: Vec<Reply>,
    ready: Vec<Reply>,
    pub polls: u32,
    pub submits: u32,
    /// Turns still to pass before what the device finished becomes visible.
    pub hold: u32,
}
impl Turns {
    pub fn new() -> Self {
        Self {
            table: ResourceTable::new(1, Capabilities::default()),
            held: vec![],
            ready: vec![],
            polls: 0,
            submits: 0,
            hold: 0,
        }
    }
    /// Return to the event loop: what the device finished becomes visible
    /// unless completion is held back this turn.
    pub fn turn(&mut self) {
        if self.hold == 0 {
            self.ready.append(&mut self.held);
        } else {
            self.hold -= 1;
        }
        self.polls = 0;
    }
}
impl Device for Turns {
    fn compiles_source(&self) -> bool {
        true
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    fn generation(&self) -> u32 {
        1
    }
    fn submit(&mut self, id: SubmissionId, frame: &Frame) {
        self.submits += 1;
        // On the web the painter names its shaders by source, as the browser
        // executor validates them.
        #[cfg(target_arch = "wasm32")]
        let validated = validate(frame, &self.table);
        #[cfg(not(target_arch = "wasm32"))]
        let validated = validate_native(frame, &self.table, |_, _| Ok(()));
        let body = match validated {
            Ok(changes) => {
                self.table.commit(changes);
                ReplyBody::Committed
            }
            Err(refusal) => ReplyBody::Refused(refusal),
        };
        let refused = matches!(body, ReplyBody::Refused(_));
        self.held.push(Reply {
            submission: id,
            generation: 1,
            body,
        });
        for c in frame.commands.iter().filter(|_| !refused) {
            if let Command::ReadTexture { into, .. } = c {
                self.held.push(Reply {
                    submission: id,
                    generation: 1,
                    body: ReplyBody::Readback {
                        id: *into,
                        width: 1,
                        height: 1,
                        format: Format::R8Unorm,
                        bytes: vec![0],
                    },
                });
            }
        }
    }
    fn poll(&mut self) -> Vec<Reply> {
        self.polls += 1;
        assert!(
            self.polls <= 1,
            "polled twice within one turn: a caller waits where the browser cannot progress"
        );
        std::mem::take(&mut self.ready)
    }
}

/// A `w` by `h` BGRA canvas the painter draws into, with its view.
pub fn canvas(w: u32, h: u32) -> Frame {
    Frame {
        bytes: vec![],
        commands: vec![
            Command::CreateTexture(
                Handle::new(1, 1),
                TextureDesc {
                    size: Size {
                        width: w,
                        height: h,
                    },
                    layers: 0,
                    format: Format::Bgra8Unorm,
                    usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
                    samples: SampleCount::One,
                },
            ),
            Command::CreateTextureView(Handle::new(1, 1), Handle::new(1, 1)),
        ],
    }
}

/// Half-pixel stripes `rows` deep across a 2048-pixel canvas: 2048 coverage
/// bytes a row, so 1,024 rows take several submissions.
pub fn stripes(rows: u32) -> PaintList {
    let mut path = Path::new();
    for y in 0..rows {
        let top = y as f32 + 0.25;
        path.move_to(0., top)
            .line_to(2048., top)
            .line_to(2048., top + 0.5)
            .line_to(0., top + 0.5)
            .close();
    }
    let mut list = PaintList::default();
    let white = Color {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };
    list.0.push(PainterCommand::Fill {
        path,
        rule: FillRule::NonZero,
        transform: Transform::identity(),
        color: white,
        alpha: 1.,
        op: CompositeOp::SourceOver,
    });
    list
}

/// A device with a canvas `rows` deep, ready for the painter.
pub fn ready(rows: u32) -> Turns {
    let mut d = Turns::new();
    d.submit(SubmissionId(1), &canvas(2048, rows));
    d.turn();
    d.poll();
    d.turn();
    d.submits = 0;
    d
}

/// What one list's replay and then a trim took, one call a turn.
#[derive(Debug, PartialEq, Eq)]
pub struct Driven {
    pub turns: u32,
    pub submissions: u32,
    pub pending: u32,
    pub trim_turns: u32,
    pub trim_submissions: u32,
}

/// One call, then one turn. The submissions the call made: one when it
/// reports `Submitted` and none otherwise, and one poll.
pub fn call(d: &mut Turns, step: impl FnOnce(&mut Turns) -> Progress) -> Progress {
    let before = d.submits;
    let progress = step(d);
    let made = d.submits - before;
    assert_eq!(d.polls, 1, "one poll a call");
    let expected = u32::from(progress == Progress::Submitted);
    assert_eq!(made, expected, "{progress:?} made {made} submissions");
    d.turn();
    progress
}

/// Replay stripes `rows` deep and trim, one call a turn, holding completion
/// back for the turns `hold` names (the second and third of the replay, and
/// the trim's first), so the painter meets a turn where both of its
/// submissions are still pending.
pub fn drive(rows: u32) -> Driven {
    let mut d = ready(rows);
    let mut painter = Painter::new(ShaderKey([0; 32]), 16, SubmissionId(10));
    let list = stripes(rows);
    let mut replay = Replay::new(Handle::new(1, 1), Handle::new(1, 1), 2048, rows, &list);
    let (mut turns, mut pending) = (0, 0);
    d.hold = 2;
    loop {
        let progress = call(&mut d, |d| painter.step(d, &mut replay).unwrap());
        turns += 1;
        assert!(turns < 1000, "the replay made no progress");
        match progress {
            Progress::Complete => break,
            Progress::Pending => pending += 1,
            Progress::Submitted => {}
        }
    }
    let submissions = d.submits;
    d.hold = 1;
    let mut trim_turns = 0;
    while call(&mut d, |d| painter.trim_step(d).unwrap()) != Progress::Complete {
        trim_turns += 1;
        assert!(trim_turns < 1000, "the trim made no progress");
    }
    assert_eq!(painter.charged_bytes(), 0);
    Driven {
        turns,
        submissions,
        pending,
        trim_turns,
        trim_submissions: d.submits - submissions,
    }
}

/// The law at one size: a list of k submissions completes within k turns
/// and the two held back, and the step after its last completion reports it;
/// a submission waits for a slot at least once; a trim submits once and
/// completes after the turn it is held back.
pub fn law(rows: u32) -> Driven {
    let driven = drive(rows);
    let Driven {
        turns,
        submissions,
        pending,
        ..
    } = driven;
    assert!(
        (submissions + 1..=submissions + 3).contains(&turns),
        "rows {rows}: {driven:?}"
    );
    assert!(
        pending >= 1,
        "rows {rows}: no turn found completion pending"
    );
    assert_eq!(
        (driven.trim_turns, driven.trim_submissions),
        (2, 1),
        "rows {rows}"
    );
    driven
}

/// What the WebAssembly build must not have: a call that waits inside a
/// turn. With an inherent `replay` or `trim` on the painter, these calls
/// resolve to it, return its type, and this does not compile.
#[cfg(target_arch = "wasm32")]
pub fn no_waiting_calls(painter: &mut Painter, d: &mut Turns) {
    pub struct Absent;
    trait Waiting {
        fn replay(
            &mut self,
            _: &mut Turns,
            _: Handle<Texture>,
            _: Handle<TextureView>,
            _: u32,
            _: u32,
            _: &PaintList,
        ) -> Absent {
            Absent
        }
        fn trim(&mut self, _: &mut Turns) -> Absent {
            Absent
        }
    }
    impl Waiting for Painter {}
    let list = PaintList::default();
    let Absent = painter.replay(d, Handle::new(1, 1), Handle::new(1, 1), 1, 1, &list);
    let Absent = painter.trim(d);
}
