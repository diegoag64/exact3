//! A window's present, on a layer with no window (LLP 1187 D4.2): an RGBA8
//! picture presented to a BGRA8 layer reaches the drawable as the same colours in
//! the layer's order, the drawable read back after the picture is in it is that
//! picture, and a drawable acquired early is the one the present takes, once.
use super::tests::Seed;
use super::*;
use objc2_quartz_core::CAMetalLayer;
use std::time::Duration;

const SURFACE: SurfaceId = SurfaceId(5);
const PICTURE: Handle<Texture> = Handle::new(0, 1);
const SIDE: u32 = 8;

fn frame(commands: Vec<Command>) -> Frame {
    Frame {
        commands,
        bytes: vec![],
    }
}

/// Each pixel's RGBA bytes: a gradient no two pixels share.
fn picture() -> Vec<u8> {
    (0..SIDE * SIDE)
        .flat_map(|i| [(i * 4) as u8, (255 - i * 3) as u8, (i * 7 % 256) as u8, 255])
        .collect()
}

pub(super) fn wait(
    d: &mut MetalDevice,
    id: u64,
    read: Option<u64>,
) -> Result<(bool, Option<Vec<u8>>), String> {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let (mut skipped, mut committed, mut got) = (false, false, None);
    while std::time::Instant::now() < deadline
        && !(committed && (got.is_some() || skipped || read.is_none()))
    {
        for reply in d.poll() {
            match reply.body {
                _ if reply.submission != SubmissionId(id) => {}
                ReplyBody::Committed => committed = true,
                ReplyBody::PresentSkipped { .. } => skipped = true,
                ReplyBody::Readback { id, bytes, .. } if Some(id) == read => got = Some(bytes),
                ReplyBody::Refused(r) => return Err(r.reason),
                ReplyBody::Fault { reason, .. } => return Err(reason),
                _ => {}
            }
        }
        std::thread::yield_now();
    }
    match committed && (got.is_some() || skipped || read.is_none()) {
        true => Ok((skipped, got)),
        false => Err(format!(
            "submission {id} did not answer in ten seconds (committed {committed}, read {})",
            got.is_some()
        )),
    }
}

/// Presents the picture to a BGRA8 layer through a drawable acquired early, read
/// back; then presents once more with none held.
fn presents(seed: Seed) -> Result<(), String> {
    let mut d = MetalDevice::new(Capabilities::default())?;
    d.seed = seed;
    let layer = CAMetalLayer::new();
    let config = MetalSurfaceConfig {
        width: SIDE,
        height: SIDE,
        format: crate::WINDOW_FORMAT,
        allows_next_drawable_timeout: true,
    };
    d.convert_presents()?;
    d.attach_metal_layer(SURFACE, layer, config)?;
    let desc = TextureDesc {
        size: Size {
            width: SIDE,
            height: SIDE,
        },
        samples: SampleCount::One,
        usage: TextureUsage::COPY_DST | TextureUsage::COPY_SRC | TextureUsage::RENDER_ATTACHMENT,
        format: Format::Rgba8Unorm,
        layers: 0,
    };
    let rgba = picture();
    let bytes = ByteRange {
        offset: 0,
        length: rgba.len() as u32,
    };
    let rect = Rect {
        x: 0,
        y: 0,
        width: SIDE,
        height: SIDE,
    };
    let present = Command::Present {
        target: PresentTarget::Surface {
            surface: SURFACE,
            texture: PICTURE,
        },
    };
    let make = Frame {
        commands: vec![
            Command::CreateTexture(PICTURE, desc),
            Command::WriteTexture(PICTURE, rect, bytes, SIDE * 4, 0),
        ],
        bytes: rgba.clone(),
    };
    d.submit(SubmissionId(1), &make);
    wait(&mut d, 1, None)?;
    if !d.acquire_drawable(SURFACE, Duration::from_secs(1))? || !d.holds_drawable(SURFACE) {
        return Err("no drawable was held".into());
    }
    d.read_window(SURFACE, 9)?;
    d.submit(SubmissionId(2), &frame(vec![present.clone()]));
    let (skipped, read) = wait(&mut d, 2, Some(9))?;
    let read = read
        .filter(|_| !skipped)
        .ok_or("the held drawable was not presented")?;
    let swapped: Vec<u8> = rgba
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0], p[3]])
        .collect();
    if read != swapped {
        let at = read
            .chunks(4)
            .zip(swapped.chunks(4))
            .position(|(a, b)| a != b);
        return Err(format!(
            "the drawable is not the picture in the layer's order; first differing pixel {at:?}"
        ));
    }
    if d.holds_drawable(SURFACE) {
        return Err("the presented drawable is still held".into());
    }
    // A drawable acquired and released is not presented; the present takes its own.
    d.acquire_drawable(SURFACE, Duration::from_secs(1))?;
    d.release_drawable(SURFACE)?;
    if d.holds_drawable(SURFACE) {
        return Err("a released drawable is still held".into());
    }
    d.submit(SubmissionId(3), &frame(vec![present]));
    if wait(&mut d, 3, None)?.0 {
        return Err("a present on nextDrawable found no drawable".into());
    }
    Ok(())
}

#[test]
fn an_rgba_picture_reaches_a_bgra_layer_as_its_colours() {
    presents(Seed::None).unwrap();
}

#[test]
fn seeded_a_present_that_skips_the_conversion_is_refused() {
    let refusal = presents(Seed::SkipsConversion).unwrap_err();
    assert!(refusal.contains("not the picture"), "{refusal}");
}

#[test]
fn seeded_a_window_read_before_the_picture_is_in_it_is_refused() {
    let refusal = presents(Seed::ReadsBeforePicture).unwrap_err();
    assert!(refusal.contains("not the picture"), "{refusal}");
}

/// A layer of another format than the picture's, with no conversion between
/// them, is refused before anything is encoded.
#[test]
fn a_picture_no_conversion_reaches_is_refused() {
    let mut d = MetalDevice::new(Capabilities::default()).unwrap();
    let config = MetalSurfaceConfig {
        width: SIDE,
        height: SIDE,
        format: Format::Bgra8UnormSrgb,
        allows_next_drawable_timeout: true,
    };
    d.attach_metal_layer(SURFACE, CAMetalLayer::new(), config)
        .unwrap();
    let desc = TextureDesc {
        size: Size {
            width: SIDE,
            height: SIDE,
        },
        samples: SampleCount::One,
        usage: TextureUsage::COPY_SRC | TextureUsage::RENDER_ATTACHMENT,
        format: Format::Rgba8Unorm,
        layers: 0,
    };
    let present = Command::Present {
        target: PresentTarget::Surface {
            surface: SURFACE,
            texture: PICTURE,
        },
    };
    d.submit(
        SubmissionId(1),
        &frame(vec![Command::CreateTexture(PICTURE, desc), present]),
    );
    let refusal = wait(&mut d, 1, None).unwrap_err();
    assert!(
        refusal.contains("present texture differs from layer"),
        "{refusal}"
    );
}

/// Every state in which a window shows nothing, of those public CoreGraphics
/// reports, is named, and the one in which it can be seen is not.
fn names_unseen(unseen: impl Fn(crate::Session) -> Option<&'static str>) -> Result<(), String> {
    let seen = crate::Session {
        present: true,
        on_console: true,
        asleep: false,
    };
    let cases = [
        (
            crate::Session {
                present: false,
                ..seen
            },
            "no window server session",
        ),
        (
            crate::Session {
                on_console: false,
                ..seen
            },
            "not on the console",
        ),
        (
            crate::Session {
                asleep: true,
                ..seen
            },
            "asleep",
        ),
    ];
    for (state, why) in cases {
        match unseen(state) {
            Some(named) if named.contains(why) => {}
            other => return Err(format!("{state:?} reads as {other:?}, not {why}")),
        }
    }
    match unseen(seen) {
        None => Ok(()),
        Some(named) => Err(format!("a screen that can be seen reads as {named}")),
    }
}

#[test]
fn a_session_off_the_console_or_asleep_is_named_and_one_that_can_be_seen_is_not() {
    names_unseen(crate::Session::unseen).unwrap();
}

#[test]
fn seeded_a_sleeping_display_left_unread_is_refused() {
    let seeded = |s: crate::Session| crate::Session { asleep: false, ..s }.unseen();
    let refusal = names_unseen(seeded).unwrap_err();
    assert!(refusal.contains("not asleep"), "{refusal}");
}

#[test]
fn seeded_every_screen_named_unseen_is_refused() {
    let seeded = |s: crate::Session| s.unseen().or(Some("the display is asleep"));
    let refusal = names_unseen(seeded).unwrap_err();
    assert!(refusal.contains("can be seen"), "{refusal}");
}

/// The machine this runs on, as the windowed checks read it before a window:
/// a logged-in session's on-console entry is read, not taken as false.
#[cfg(target_os = "macos")]
#[test]
fn this_session_is_read() {
    let now = crate::Session::now().unwrap();
    eprintln!("this session: {now:?}, unseen {:?}", now.unseen());
}
