//! What a run of draws keeps is held to the whole check: on every frame a test validates,
//! on generated frames of binds and draws, and under a seed for each change that must
//! forget it.
use super::runs::*;
use super::validate_whole as whole;
use super::*;
use Command::*;

fn at<K>(index: u32) -> Handle<K> {
    Handle::new(index, 1)
}

type Answer = Result<ResourceChanges, Refusal>;

/// A validator that keeps what a run answered across one change.
fn stale(frame: &Frame, table: &ResourceTable, change: Changed) -> Answer {
    let seeds = Seeds {
        stale: Some(change),
        ..Seeds::default()
    };
    validate_with(frame, table, &mut Portable, seeds)
}

/// Each frame a test validates is answered as the whole check answers it: the same refusal
/// at the same command, or the same changes and the same count of entries visited.
pub(super) fn held_to_the_whole_check(frame: &Frame, table: &ResourceTable, answer: &Answer) {
    assert_eq!(answer, &whole(frame, table), "the whole check differs");
}

#[test]
fn seeded_stale_answers_accept_the_draw_their_change_made_wrong() {
    let table = scene();
    let frames = wrong();
    for (name, change) in [
        ("a pass begun anew", Changed::Pass),
        ("another pipeline", Changed::Pipeline),
        ("another group", Changed::Group),
        ("an index buffer of another format", Changed::Index),
    ] {
        let wrong = frames.iter().find(|w| w.name == name).unwrap();
        let refusal = validate(&wrong.frame, &table).unwrap_err();
        assert_eq!(refusal.command_index, wrong.index, "{name}");
        assert!(stale(&wrong.frame, &table, change).is_ok(), "{name}");
        // Each seed keeps only across its own change.
        for other in &frames {
            let kept = stale(&other.frame, &table, change);
            assert_eq!(kept.is_ok(), other.name == name, "{name}: {}", other.name);
        }
    }
}

/// The entries a run's answers stood for, where they are counted.
fn kept_entries(_changes: &ResourceChanges) -> u64 {
    #[cfg(debug_assertions)]
    return _changes.entries_kept();
    #[cfg(not(debug_assertions))]
    0
}

/// `draws` pairs of a bind and a draw in one pass, as the 2,000-draw frame makes them.
#[cfg(debug_assertions)]
fn pairs(draws: u64) -> Frame {
    let mut commands = vec![pass(false), SetPipeline(at(0))];
    for _ in 0..draws {
        commands.extend([SetBindGroup(0, at(0)), draw()]);
    }
    commands.push(EndRenderPass);
    Frame {
        commands,
        bytes: vec![],
    }
}

/// The first pair reads its entries and each later pair reads none.
#[cfg(debug_assertions)]
fn reads_one_pair(answer: &ResourceChanges, draws: u64) -> bool {
    let table = scene();
    let visited = |draws| whole(&pairs(draws), &table).unwrap().entries_visited();
    let pair = visited(1) - visited(0);
    pair > 1
        && answer.entries_visited() == visited(0) + draws * pair
        && answer.entries_kept() == (draws - 1) * pair
}

#[cfg(debug_assertions)]
#[test]
fn a_run_of_draws_reads_its_state_once() {
    let table = scene();
    for draws in [1, 4, 2000] {
        let answer = validate(&pairs(draws), &table).unwrap();
        eprintln!(
            "RUN draws={draws} visited={} kept={}",
            answer.entries_visited(),
            answer.entries_kept()
        );
        assert!(reads_one_pair(&answer, draws), "{draws} draws");
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_whole_check_reads_every_draw_s_state() {
    let table = scene();
    assert!(!reads_one_pair(&whole(&pairs(4), &table).unwrap(), 4));
    assert!(reads_one_pair(&whole(&pairs(1), &table).unwrap(), 1));
}

/// A generator of frames over the scene: passes of binds and draws, with now and then a
/// handle that names nothing, a destruction between two passes, or a command out of place.
struct Generated {
    state: u64,
    /// Whether the pipeline bound last is the indexed strip, whose draws are mostly indexed.
    strip: bool,
}

impl Generated {
    fn below(&mut self, n: u32) -> u32 {
        self.state = self
            .state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.state >> 33) % u64::from(n)) as u32
    }

    fn pipeline(&mut self) -> Command {
        let index = match self.below(16) {
            0..=6 => 0,
            7..=9 => 3,
            10..=11 => 2,
            12 => 9,
            _ => self.below(PIPELINES),
        };
        self.strip = index == 2;
        SetPipeline(at(index))
    }

    fn group(&mut self) -> Command {
        let index = match self.below(16) {
            0..=6 => 0,
            7..=11 => 2,
            12 => 9,
            _ => self.below(GROUPS),
        };
        SetBindGroup(u32::from(self.below(8) == 0), at(index))
    }

    /// What most passes bind before they draw.
    fn bound(&mut self) -> Vec<Command> {
        let rest = [
            SetBindGroup(0, at(2 * self.below(2))),
            SetVertexBuffer(0, at(0), 0, 16),
            index_buffer(IndexFormat::Uint16),
        ];
        [self.pipeline()].into_iter().chain(rest).collect()
    }

    /// A pass begun, mostly with something bound.
    fn begin(&mut self) -> Vec<Command> {
        self.strip = false;
        let begin = pass(self.below(2) == 0);
        let bound = if self.below(8) == 0 {
            vec![]
        } else {
            self.bound()
        };
        [begin].into_iter().chain(bound).collect()
    }

    fn frame(&mut self) -> Frame {
        let mut commands = self.begin();
        for _ in 0..4 + self.below(20) {
            let step = self.below(64);
            match step {
                // The strip's draws are indexed where another pipeline's are plain.
                0..=37 if (step < 30) == self.strip => commands.push(indexed()),
                0..=37 => commands.push(draw()),
                38..=39 => commands.push(DrawIndirect(at(0), 4 * u64::from(self.below(16)))),
                40..=41 => commands.push(DrawIndexedIndirect(at(0), 0)),
                42..=44 => commands.push(self.pipeline()),
                45..=50 => commands.push(self.group()),
                51..=52 => commands.push(SetVertexBuffer(self.below(2), at(0), 0, 16)),
                53..=55 => commands.push(index_buffer(if self.below(3) == 0 {
                    IndexFormat::Uint32
                } else {
                    IndexFormat::Uint16
                })),
                56 => commands.push(SetBlendConstant(BlendConstant {
                    red: Scalar::new(0.5),
                    green: Scalar::new(0.5),
                    blue: Scalar::new(0.5),
                    alpha: Scalar::new(1.),
                })),
                57 => commands.push(SetScissor(Rect {
                    x: 0,
                    y: 0,
                    width: 1 + self.below(4),
                    height: 1,
                })),
                58..=60 => {
                    commands.push(EndRenderPass);
                    commands.extend(self.begin());
                }
                61..=62 => {
                    let (kind, count) = match self.below(5) {
                        0 => (Kind::BindGroup, GROUPS),
                        1 => (Kind::RenderPipeline, PIPELINES),
                        2 => (Kind::Buffer, 1),
                        3 => (Kind::PipelineLayout, 2),
                        _ => (Kind::TextureView, 2),
                    };
                    commands.extend([EndRenderPass, Destroy(kind, at(self.below(count)))]);
                    commands.extend(self.begin());
                }
                _ => commands.push(match self.below(8) {
                    0 => EndRenderPass,
                    1 => Destroy(Kind::Sampler, at(0)),
                    _ => draw(),
                }),
            }
        }
        commands.push(EndRenderPass);
        Frame {
            commands,
            bytes: vec![],
        }
    }
}

/// Whether the frame's command at `index` is a draw that follows another draw of its pass:
/// a draw a run's answer could have answered.
fn follows_a_draw(frame: &Frame, index: usize) -> bool {
    let is_draw = |c: &Command| {
        matches!(
            c,
            Draw(..) | DrawIndexed(..) | DrawIndirect(..) | DrawIndexedIndirect(..)
        )
    };
    frame.commands.get(index).is_some_and(is_draw)
        && frame.commands[..index]
            .iter()
            .rev()
            .take_while(|c| !matches!(c, BeginRenderPass(_)))
            .any(is_draw)
}

const FRAMES: usize = 20_000;

#[test]
fn generated_frames_are_answered_as_the_whole_check_answers_them() {
    let table = scene();
    let mut generated = Generated {
        state: 1,
        strip: false,
    };
    // Frames accepted, refused, and refused at a draw that follows a draw of its pass.
    let mut counts = [0usize; 3];
    let mut kept = 0;
    for _ in 0..FRAMES {
        let frame = generated.frame();
        let answer = validate_with(&frame, &table, &mut Portable, Seeds::default());
        held_to_the_whole_check(&frame, &table, &answer);
        match &answer {
            Ok(changes) => {
                counts[0] += 1;
                kept += usize::from(kept_entries(changes) > 0);
            }
            Err(refusal) => {
                counts[1] += 1;
                let index = refusal.command_index as usize;
                counts[2] += usize::from(follows_a_draw(&frame, index));
            }
        }
    }
    eprintln!(
        "GENERATED frames={FRAMES} accepted={} refused={} refused_after_a_draw={} accepted_with_kept_entries={kept}",
        counts[0], counts[1], counts[2]
    );
    assert!(counts.iter().all(|&n| n >= FRAMES / 10), "{counts:?}");
    assert!(cfg!(not(debug_assertions)) || kept >= FRAMES / 10, "{kept}");
}

#[test]
fn seeded_stale_answers_differ_from_the_whole_check_on_generated_frames() {
    let table = scene();
    for change in [
        Changed::Pass,
        Changed::Pipeline,
        Changed::Group,
        Changed::Index,
    ] {
        let mut generated = Generated {
            state: 1,
            strip: false,
        };
        let differing = (0..FRAMES / 4)
            .filter(|_| {
                let frame = generated.frame();
                stale(&frame, &table, change) != whole(&frame, &table)
            })
            .count();
        eprintln!(
            "GENERATED stale change={} differing={differing}",
            change as u8
        );
        assert!(differing > 0, "change {}", change as u8);
    }
}
