use exact_game_core::*;
use exact_game_lantern_field::{start, Args, LanternField};
use exact_game_render_core::Renderer;
use exact_game_web::WebGame;
use exact_gpu_device::{Command, Frame, Handle, PresentTarget, SurfaceId};

pub fn frames(repeats: u32) -> Vec<Frame> {
    let mut s = start(Args::default(), 17);
    let mut r = Renderer::new(Default::default(), 1, 1);
    LanternField::producers(&mut r);
    let mut v = View::new(
        ViewId(0),
        Size {
            width: 640.0,
            height: 360.0,
        },
        1.0,
    );
    let mut frames = Vec::new();
    for tick in [0, 40, 41, 50, 64, 80] {
        let steps = tick - s.tick().0;
        r.advance(&mut s, &mut [&mut v], steps, &Settings::default());
        if tick == 40 {
            s.input(InputEvent {
                at: Tick(40),
                player: Player(0),
                kind: InputKind::Pressed("ring".into()),
            })
            .unwrap();
        }
        let target = PresentTarget::Surface {
            surface: SurfaceId(0),
            texture: Handle::new(0, 1),
        };
        frames.push(r.frame(&s, &v, 1.0, target.clone()));
        if tick == 50 || tick == 80 {
            for _ in 0..repeats {
                std::hint::black_box(r.frame(&s, &v, 1.0, target.clone()));
            }
        }
    }
    frames
}
pub fn encoded() -> Vec<u8> {
    let mut bytes = Vec::new();
    for mut frame in frames(0) {
        frame.commands.insert(
            frame.commands.len() - 1,
            Command::ReadTexture {
                texture: Handle::new(0, 1),
                into: 1,
            },
        );
        let frame = exact_gpu_device::encode(&frame);
        bytes.extend((frame.len() as u32).to_le_bytes());
        bytes.extend(frame);
    }
    bytes
}

pub type Reading = (Renderer, Sim, View);
pub fn prepare(tick: u64) -> Reading {
    prepare_report(tick, false)
}
fn prepare_report(tick: u64, report: bool) -> Reading {
    let mut s = start(Args::default(), 17);
    let mut r = Renderer::new(Default::default(), 1, 1);
    if report {
        r.add(exact_game_lantern_field::sprites_with_report::<true>());
    } else {
        LanternField::producers(&mut r);
    }
    let mut v = View::new(
        ViewId(0),
        Size {
            width: 640.0,
            height: 360.0,
        },
        1.0,
    );
    r.advance(&mut s, &mut [&mut v], 40, &Settings::default());
    s.input(InputEvent {
        at: Tick(40),
        player: Player(0),
        kind: InputKind::Pressed("ring".into()),
    })
    .unwrap();
    r.advance(&mut s, &mut [&mut v], tick - 40, &Settings::default());
    let mut reading = (r, s, v);
    measure(&mut reading, 2);
    reading
}
pub fn measure((r, s, v): &mut Reading, repeats: u32) {
    for _ in 0..repeats {
        std::hint::black_box(r.frame(s, v, 1.0, PresentTarget::SharedTexture(Handle::new(0, 1))));
    }
}

pub fn report_digest(tick: u64, omit: bool) -> u64 {
    let (r, s, v) = prepare_report(tick, true);
    let report = r.report(&s, &v, 1.0);
    let mut bytes = Vec::new();
    let mut count = 0u32;
    for (at, row) in report.seen.iter().enumerate() {
        if let Some((_, particle)) = report
            .particles
            .iter()
            .flatten()
            .find(|(index, _)| *index == at)
        {
            if omit && count == 0 {
                count += 1;
                continue;
            }
            bytes.extend((at as u32).to_le_bytes());
            bytes.extend(row.record.sort.to_le_bytes());
            for value in row
                .placed
                .rect
                .into_iter()
                .chain([row.placed.depth, particle.0])
            {
                bytes.extend(value.to_bits().to_le_bytes());
            }
            bytes.extend(row.placed.layer.to_le_bytes());
            bytes.extend(particle.1);
            bytes.extend(particle.2 .0 .0.to_le_bytes());
            bytes.push(particle.2 .1);
            count += 1;
        }
    }
    assert_eq!(count, 24, "all living sparks appear in the report");
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}
