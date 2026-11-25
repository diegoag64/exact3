use super::*;
use exact_engine_api::{Answered, Question};
#[cfg(exact_canvas_draw)]
use exact_engine_api::{CanvasAcknowledgement, CanvasPublication, DrawSession, Draws};
use exact_engine_images::Imaged;
use exact_engine_interim::Publish;
#[cfg(exact_canvas_draw)]
use exact_engine_interim::{Calling, Declared, Drawing};
#[cfg(exact_canvas_draw)]
use exact_engine_interim::{Linked, Links, DEFAULT_VIEWPORT};

#[derive(Debug, Clone, Copy)]
pub(super) enum Kind {
    Ordinary,
    Image,
    #[cfg(exact_canvas_draw)]
    Canvas,
}

pub(super) const ALL: &[Kind] = &[
    Kind::Ordinary,
    Kind::Image,
    #[cfg(exact_canvas_draw)]
    Kind::Canvas,
];

pub(super) enum Door {
    Ordinary(Interim),
    Image(Imaged),
    #[cfg(exact_canvas_draw)]
    Canvas(Drawing),
}

pub(super) enum Frame {
    Ordinary(Revision),
    Image(exact_scene_images::Revision),
    #[cfg(exact_canvas_draw)]
    Canvas(CanvasPublication),
}

#[derive(Clone)]
pub(super) enum Stamp {
    Ordinary(Acknowledgement),
    Image(Acknowledgement),
    #[cfg(exact_canvas_draw)]
    Canvas(Acknowledgement, CanvasAcknowledgement),
}

pub(super) enum Displayed {
    Standard(Snapshot),
    Image(exact_scene_images::Snapshot),
}

impl Kind {
    pub(super) fn open(self, plan: &[u8], canvas_plan: &[u8], publish: Publish, url: &str) -> Door {
        use super::delivery::{open, SESSION};
        #[cfg(not(exact_canvas_draw))]
        let _ = canvas_plan;
        match self {
            Self::Ordinary => Door::Ordinary(open(plan, publish, url)),
            Self::Image => Door::Image(Imaged::new(open(plan, publish, url), SESSION).unwrap()),
            #[cfg(exact_canvas_draw)]
            Self::Canvas => {
                let mut core = Calling::<Declared>::new(
                    canvas_plan,
                    SESSION,
                    Box::new(crate::harness::Fixed),
                    DEFAULT_VIEWPORT,
                    Linked(Links::ALL, publish),
                )
                .unwrap();
                assert!(core.select_dialog_commands().unwrap());
                let mut engine = Drawing::new(
                    core,
                    DrawSession::new(SESSION).advance(),
                    &["rectangle"],
                    1.,
                )
                .unwrap();
                engine.open(url).unwrap();
                Door::Canvas(engine)
            }
        }
    }

    pub(super) fn displayed(self) -> Displayed {
        match self {
            Self::Image => Displayed::Image(Default::default()),
            _ => Displayed::Standard(Default::default()),
        }
    }
}

impl Door {
    pub(super) fn core(&self) -> &Interim {
        match self {
            Self::Ordinary(engine) => engine,
            Self::Image(engine) => &engine.engine,
            #[cfg(exact_canvas_draw)]
            Self::Canvas(engine) => engine,
        }
    }

    #[cfg(debug_assertions)]
    pub(super) fn core_mut(&mut self) -> &mut Interim {
        match self {
            Self::Ordinary(engine) => engine,
            Self::Image(engine) => &mut engine.engine,
            #[cfg(exact_canvas_draw)]
            Self::Canvas(engine) => engine,
        }
    }

    pub(super) fn find(&mut self, name: &str) -> Option<u32> {
        let query = Question::Find {
            test_id: name.into(),
        };
        match match self {
            Self::Ordinary(engine) => engine.sync(query),
            Self::Image(engine) => engine.sync(query),
            #[cfg(exact_canvas_draw)]
            Self::Canvas(engine) => engine.sync(query),
        } {
            Ok(Answered::Node(node)) => node,
            _ => None,
        }
    }

    pub(super) fn press(&mut self, name: &str) -> Verdict {
        let node = self.find(name).unwrap_or_else(|| panic!("missing {name}"));
        self.input(Event::Press { node })
    }

    pub(super) fn input(&mut self, input: Event) -> Verdict {
        match self {
            Self::Ordinary(engine) => event(engine, input),
            Self::Image(engine) => {
                assert_eq!(engine.post(input), Verdict::Queued);
                engine.run()
            }
            #[cfg(exact_canvas_draw)]
            Self::Canvas(engine) => event(engine, input),
        }
    }

    pub(super) fn take(&mut self) -> Result<Option<Frame>, String> {
        match self {
            Self::Ordinary(engine) => engine.take_revision().map(|r| r.map(Frame::Ordinary)),
            Self::Image(engine) => engine.take_revision().map(|r| r.map(Frame::Image)),
            #[cfg(exact_canvas_draw)]
            Self::Canvas(engine) => engine.take_canvas_revision().map(|r| r.map(Frame::Canvas)),
        }
    }

    pub(super) fn acknowledge(&mut self, stamp: &Stamp) -> Result<Vec<DialogCommand>, Verdict> {
        match (self, stamp) {
            (Self::Ordinary(engine), Stamp::Ordinary(stamp)) => engine.acknowledge_dialogs(*stamp),
            (Self::Image(engine), Stamp::Image(stamp)) => engine.acknowledge_dialogs(*stamp),
            #[cfg(exact_canvas_draw)]
            (Self::Canvas(engine), Stamp::Canvas(_, stamp)) => {
                engine.acknowledge_canvas_dialogs(stamp)
            }
            _ => unreachable!("the same publisher stamps each take"),
        }
    }

    pub(super) fn probe_foreign_release(&mut self, stamp: &Stamp) -> Result<(), String> {
        let stamp = stamp.header();
        let core = match self {
            Self::Ordinary(engine) => {
                return if engine.release_companion_dialogs(stamp).is_empty() {
                    Ok(())
                } else {
                    Err(format!(
                        "I2: a companion released an ordinary stamp {stamp:?}"
                    ))
                };
            }
            Self::Image(engine) => &mut engine.engine,
            #[cfg(exact_canvas_draw)]
            Self::Canvas(engine) => &mut **engine,
        };
        let early = core.acknowledge_dialogs(stamp).unwrap_or_default();
        let companion = core.release_companion_dialogs(stamp);
        if !early.is_empty() || !companion.is_empty() {
            return Err(format!(
                "I2: a foreign door released {early:?} {companion:?} for {stamp:?}"
            ));
        }
        Ok(())
    }

    pub(super) fn draw(&mut self) -> Result<(), String> {
        #[cfg(exact_canvas_draw)]
        if let Self::Canvas(engine) = self {
            use exact_engine_api::DrawList;
            for draw in engine.take_draws()? {
                let result = engine.deliver(
                    &draw.capability,
                    Reply::Drawn(Ok(DrawList {
                        lists: vec![],
                        wants_frame: false,
                    })),
                );
                if result != Verdict::Accepted {
                    return Err(format!("drawing refused: {result:?}"));
                }
            }
        }
        Ok(())
    }

    pub(super) fn drawing_only(&self) -> bool {
        match self {
            #[cfg(exact_canvas_draw)]
            Self::Canvas(engine) => engine.drawing_only(),
            _ => false,
        }
    }

    pub(super) fn silent(&mut self, stamp: &Stamp) -> Verdict {
        match (self, stamp) {
            (Self::Ordinary(engine), Stamp::Ordinary(stamp)) => engine.acknowledge(*stamp),
            (Self::Image(engine), Stamp::Image(stamp)) => engine.acknowledge(*stamp),
            #[cfg(exact_canvas_draw)]
            (Self::Canvas(engine), Stamp::Canvas(_, stamp)) => engine.acknowledge_canvas(stamp),
            _ => unreachable!("the same publisher stamps each take"),
        }
    }

    pub(super) fn finish_replay(&mut self) -> bool {
        match self {
            Self::Ordinary(engine) => engine.finish_journal_replay(),
            Self::Image(engine) => engine.finish_journal_replay(),
            #[cfg(exact_canvas_draw)]
            Self::Canvas(engine) => engine.finish_journal_replay(),
        }
    }

    pub(super) fn refuse(&mut self, stamp: &Stamp) -> Verdict {
        match (self, stamp) {
            (Self::Ordinary(engine), Stamp::Ordinary(stamp)) => engine.refuse(*stamp),
            (Self::Image(engine), Stamp::Image(stamp)) => engine.scene.refuse(*stamp),
            #[cfg(exact_canvas_draw)]
            (Self::Canvas(engine), Stamp::Canvas(_, stamp)) => engine.refuse_canvas(stamp),
            _ => unreachable!("the same publisher stamps each take"),
        }
    }

    pub(super) fn report(&mut self, open: &[u32]) {
        match self {
            Self::Ordinary(engine) => engine.set_presented_dialogs(open),
            Self::Image(engine) => engine.set_presented_dialogs(open),
            #[cfg(exact_canvas_draw)]
            Self::Canvas(engine) => engine.update_presented_dialogs(open),
        }
    }
}

impl Frame {
    pub(super) fn whole(&self) -> bool {
        match self {
            Self::Ordinary(revision) => revision.header.whole == 1,
            Self::Image(revision) => revision.header.whole == 1,
            #[cfg(exact_canvas_draw)]
            Self::Canvas(frame) => frame.scene.header.whole == 1,
        }
    }

    pub(super) fn stamp(&self) -> Stamp {
        match self {
            Self::Ordinary(revision) => Stamp::Ordinary(super::delivery::stamp(revision)),
            Self::Image(revision) => Stamp::Image(super::companion::image_stamp(revision)),
            #[cfg(exact_canvas_draw)]
            Self::Canvas(frame) => Stamp::Canvas(
                super::delivery::stamp(&frame.scene),
                frame.acknowledgement.clone(),
            ),
        }
    }
}

impl Stamp {
    pub(super) fn revision(&self) -> u64 {
        self.header().revision
    }

    fn header(&self) -> Acknowledgement {
        match self {
            Self::Ordinary(stamp) | Self::Image(stamp) => *stamp,
            #[cfg(exact_canvas_draw)]
            Self::Canvas(stamp, _) => *stamp,
        }
    }
}

impl Displayed {
    pub(super) fn apply(&mut self, frame: &Frame) -> Result<(), String> {
        match (self, frame) {
            (Self::Standard(snapshot), Frame::Ordinary(revision)) => snapshot.apply(revision),
            (Self::Image(snapshot), Frame::Image(revision)) => snapshot.apply(revision),
            #[cfg(exact_canvas_draw)]
            (Self::Standard(snapshot), Frame::Canvas(frame)) => snapshot.apply(&frame.scene),
            _ => unreachable!("the same publisher makes each revision"),
        }
    }

    pub(super) fn revision(&self) -> u64 {
        match self {
            Self::Standard(snapshot) => snapshot.header.revision,
            Self::Image(snapshot) => snapshot.header.revision,
        }
    }

    pub(super) fn dialog(&self, node: u32) -> bool {
        match self {
            Self::Standard(snapshot) => snapshot.row::<Dialog>(node).is_some(),
            Self::Image(snapshot) => snapshot.row::<exact_scene_images::Dialog>(node).is_some(),
        }
    }

    pub(super) fn generation(&self, node: u32) -> Option<u32> {
        match self {
            Self::Standard(snapshot) => snapshot.item(node).map(|item| item.node.generation),
            Self::Image(snapshot) => snapshot.item(node).map(|item| item.node.generation),
        }
    }
}
