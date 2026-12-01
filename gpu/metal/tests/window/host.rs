//! A host lends the backing layer of its view to its frame thread.
use super::*;
use exact_gpu_metal::HostLayer;

pub(super) fn cross_thread(w: &Window, main: MainThreadMarker) -> Result<(), String> {
    let host = HostLayer::new(&w.layer, main)?;
    host.set_pixel_size([SIDE, SIDE], main)?;
    let thread = std::thread::spawn(move || -> Result<_, String> {
        let (host, why) = host.release().expect_err("release must require main");
        assert!(why.contains("main thread"));
        let mut device = MetalDevice::for_host(&host, Default::default())?;
        for second in [
            MetalDevice::new(Default::default()),
            MetalDevice::for_host(&host, Default::default()),
        ] {
            assert!(
                second
                    .err()
                    .expect("second device")
                    .contains("already owns")
            );
        }
        device.attach_host_layer(SURFACE, &host, [SIDE, SIDE], true)?;
        assert!(
            device
                .attach_host_layer(SurfaceId(8), &host, [SIDE, SIDE], true)
                .unwrap_err()
                .contains("already attached")
        );
        setup_texture(&mut device);
        let mut submissions = Submissions::default();
        let mut shown = 0;
        let mut submitted = 0;
        let deadline = Instant::now() + Duration::from_secs(45);
        while shown < FRAMES {
            if Instant::now() >= deadline {
                return Err(format!(
                    "{shown} of {submitted} frames were shown; {}",
                    exact_gpu_metal::UNSEEN_CAUSES
                ));
            }
            let id = submissions.submit(&mut device, &frame(submitted));
            submitted += 1;
            let end = Instant::now() + Duration::from_secs(3);
            let mut answer = None;
            while answer.is_none() {
                for reply in device.poll() {
                    match reply.body {
                        ReplyBody::Presentation(value) => {
                            assert_eq!(reply.submission, id);
                            assert!(answer.replace(value).is_none(), "double presentation reply");
                        }
                        ReplyBody::Refused(_)
                        | ReplyBody::Fault { .. }
                        | ReplyBody::DeviceLost { .. } => return Err(format!("{reply:?}")),
                        _ => (),
                    }
                }
                if Instant::now() >= end {
                    return Err(format!("unanswered submission {id:?}"));
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            match answer.unwrap() {
                Presentation::Presented { at } if at > 0 => shown += 1,
                Presentation::PresentSkipped => (),
                other => return Err(format!("invalid receipt {other:?} for {id:?}")),
            }
        }
        assert_eq!(device.presentation_evictions(), 0);
        device.resize_metal_layer(SURFACE, 0, 0)?;
        let id = submissions.submit(&mut device, &frame(0));
        assert_eq!(
            device
                .poll()
                .iter()
                .filter(|r| r.submission == id
                    && r.body == ReplyBody::Presentation(Presentation::PresentSkipped))
                .count(),
            1
        );
        device.detach_surface(SURFACE);
        Ok(host)
    });
    while !thread.is_finished() {
        pump();
        std::thread::sleep(Duration::from_millis(1));
    }
    let host = thread.join().expect("frame thread")?;
    host.release().map_err(|(_, why)| why.to_owned())
}

/// The host's layer can remain offscreen for the whole attach/return cycle.
pub(super) fn lifecycle(main: MainThreadMarker) {
    sibling_layout_during_resize(main);
    for end in ["detach", "loss", "drop"] {
        release_with_a_picture_in_flight(main, end);
    }
    setter_threads(main);
    game_window_size(main);
    resize_order(main);
    persistent_size_mismatch(main);
    reattach_hidden(main);
    visibility_during_encode(main);
    let layer = CAMetalLayer::new();
    assert!(!layer.isHidden());
    let host = HostLayer::new(&layer, main).unwrap();
    host.set_pixel_size([SIDE, SIDE], main).unwrap();
    let (wait, take) = std::sync::mpsc::sync_channel(1);
    let (ready, change) = std::sync::mpsc::sync_channel(1);
    let thread = std::thread::spawn(move || {
        let (host, why) = host.release().expect_err("off-main release");
        assert!(why.contains("main thread"));
        let mut d = MetalDevice::for_host(&host, Default::default()).unwrap();
        assert!(
            MetalDevice::new(Default::default())
                .err()
                .unwrap()
                .contains("already owns")
        );
        d.attach_host_layer(SURFACE, &host, [SIDE, SIDE], true)
            .unwrap();
        assert!(
            d.attach_host_layer(SurfaceId(8), &host, [SIDE, SIDE], true)
                .unwrap_err()
                .contains("already attached")
        );
        d.set_surface_visible(SURFACE, false).unwrap();
        setup_texture(&mut d);
        for i in 0..2 {
            if i == 1 {
                d.resize_metal_layer(SURFACE, 0, SIDE).unwrap();
                wait.send(()).unwrap();
                change.recv().unwrap();
                d.set_surface_visible(SURFACE, true).unwrap();
            }
            let id = SubmissionId(10 + i);
            d.submit(id, &frame(0));
            let replies = d.poll();
            assert!(
                replies
                    .iter()
                    .any(|r| r.submission == id && r.body == ReplyBody::Committed)
            );
            assert_eq!(
                replies
                    .iter()
                    .filter(|r| r.submission == id
                        && r.body == ReplyBody::Presentation(Presentation::PresentSkipped))
                    .count(),
                1
            );
        }
        d.resize_metal_layer(SURFACE, SIDE, SIDE).unwrap();
        d.record_presentations(SURFACE).unwrap();
        let id = SubmissionId(20);
        d.submit(id, &frame(0));
        let mut received = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            for r in d.poll() {
                if let ReplyBody::Presentation(answer) = r.body {
                    assert_eq!(r.submission, id);
                    received.push(answer);
                }
            }
            let records = d.presentations(SURFACE);
            if let [record] = &records[..]
                && !received.is_empty()
            {
                assert_eq!(record.submission, id);
                let (_, seconds) = record.shown.as_ref().unwrap();
                let expected = if *seconds == 0.0 {
                    Presentation::PresentSkipped
                } else {
                    Presentation::Presented {
                        at: Duration::from_secs_f64(*seconds).as_nanos() as u64,
                    }
                };
                assert_eq!(received, [expected]);
                break;
            }
            assert!(Instant::now() < deadline, "unanswered drawable");
            std::thread::sleep(Duration::from_millis(1));
        }
        d.detach_surface(SURFACE);
        drop(d);
        assert!(MetalDevice::for_host(&host, Default::default()).is_ok());
        host
    });
    take.recv().unwrap();
    assert!(layer.isOpaque());
    assert_eq!(layer.maximumDrawableCount(), 3);
    layer.setHidden(false);
    ready.send(()).unwrap();
    let host = thread.join().unwrap();
    assert!(host.release().is_ok());

    // Dropping the frame thread's handle posts its retain to the main queue.
    let releases = std::sync::Arc::new(observed::Calls::default());
    let layer = observed::ObservedLayer::observing(releases.clone());
    let weak = objc2::rc::Weak::from_retained(&layer);
    let host = HostLayer::new(&layer, main).unwrap();
    host.set_pixel_size([SIDE, SIDE], main).unwrap();
    drop(layer);
    std::thread::spawn(move || drop(host)).join().unwrap();
    assert!(weak.load().is_some());
    let limit = Instant::now() + Duration::from_secs(2);
    while weak.load().is_some() {
        assert!(
            Instant::now() < limit,
            "main did not release the host layer"
        );
        pump();
    }
    assert_eq!(
        *releases.final_release.lock().unwrap(),
        [std::thread::current().id()]
    );
}

/// A later pass overwrites the presented image. The earlier output pauses late
/// acquisition so main can show the hidden target after snapshot planning.
fn visibility_during_encode(main: MainThreadMarker) {
    use std::sync::{Arc, Mutex, mpsc};
    let (arrived, at_acquire) = mpsc::channel();
    let (resume, wait) = mpsc::channel();
    let (state, visibility) = mpsc::channel();
    state.send(false).unwrap();
    let control = observed::ObservedLayer::observing(Arc::new(observed::Calls {
        acquire: Some((arrived, Mutex::new(wait))),
        ..Default::default()
    }));
    let control = HostLayer::new(&control, main).unwrap();
    control.set_pixel_size([SIDE, SIDE], main).unwrap();
    let target = CAMetalLayer::new();
    target.setHidden(true);
    let host = HostLayer::new(&target, main).unwrap();
    host.set_pixel_size([SIDE, SIDE], main).unwrap();
    let thread = std::thread::spawn(move || {
        let mut d = MetalDevice::for_host(&host, Default::default()).unwrap();
        let other = SurfaceId(8);
        d.attach_host_layer(other, &control, [SIDE, SIDE], true)
            .unwrap();
        d.attach_host_layer(SURFACE, &host, [SIDE, SIDE], visibility.recv().unwrap())
            .unwrap();
        setup_texture(&mut d);
        let mut picture = frame(1);
        picture.commands.insert(
            2,
            Command::Present {
                target: PresentTarget::Surface {
                    surface: other,
                    texture: TEX,
                },
            },
        );
        picture
            .commands
            .extend(frame(2).commands.into_iter().take(2));
        d.submit(SubmissionId(5), &picture);
        let replies = d.poll();
        d.set_surface_visible(SURFACE, visibility.recv().unwrap())
            .unwrap();
        assert!(
            d.acquire_drawable(SURFACE, Duration::ZERO).unwrap(),
            "the next frame missed Show"
        );
        replies
    });
    at_acquire
        .recv_timeout(Duration::from_secs(3))
        .expect("late acquisition");
    target.setHidden(false);
    state.send(true).unwrap();
    resume.send(()).unwrap();
    let replies = thread.join().unwrap();
    assert!(
        replies
            .iter()
            .any(|r| r.body == ReplyBody::PresentSkipped { surface: SURFACE }),
        "show during acquisition changed the picture: {replies:?}"
    );
}

fn sibling_layout_during_resize(main: MainThreadMarker) {
    use std::sync::{Arc, mpsc};
    let view = NSView::new(main);
    let root = objc2_quartz_core::CALayer::new();
    view.setLayer(Some(&root));
    view.setWantsLayer(true);
    let layer = observed::ObservedLayer::observing(Arc::default());
    let layouts = Arc::new(observed::Calls::default());
    let sibling = observed::ObservedLayer::observing(layouts.clone());
    root.addSublayer(&layer);
    root.addSublayer(&sibling);
    let host = HostLayer::new(&layer, main).unwrap();
    host.set_pixel_size([SIDE, SIDE], main).unwrap();
    let layout = host.clone();
    let (attached, ready) = mpsc::channel();
    let (resize, sizes) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let mut device = MetalDevice::for_host(&host, Default::default()).unwrap();
        device
            .attach_host_layer(SURFACE, &host, [SIDE, SIDE], true)
            .unwrap();
        attached.send(()).unwrap();
        let [width, height] = sizes.recv().unwrap();
        device.resize_metal_layer(SURFACE, width, height).unwrap();
    });
    ready.recv().unwrap();
    root.layoutIfNeeded();
    layouts.layouts.lock().unwrap().clear();
    sibling.setNeedsLayout();
    layout.set_pixel_size([12, 16], main).unwrap();
    resize.send([12, 16]).unwrap();
    thread.join().unwrap();
    sibling.layoutIfNeeded();
    let all = layouts.layouts.lock().unwrap();
    let main_id = std::thread::current().id();
    assert!(
        !all.is_empty() && all.iter().all(|id| *id == main_id),
        "{all:?}"
    );
}

fn setter_threads(main: MainThreadMarker) {
    let calls = std::sync::Arc::new(observed::Calls::default());
    let layer = observed::ObservedLayer::observing(calls.clone());
    let weak = objc2::rc::Weak::from_retained(&layer);
    let host = HostLayer::new(&layer, main).unwrap();
    host.set_pixel_size([SIDE, SIDE], main).unwrap();
    calls
        .refuse_size
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let error = host.set_pixel_size([12, 16], main).unwrap_err();
    assert!(
        error.contains("resize layer: Objective-C exception"),
        "{error}"
    );
    assert_eq!(layer.drawableSize(), CGSize::new(SIDE.into(), SIDE.into()));
    host.set_pixel_size([12, 16], main).unwrap();
    // Exercise the hierarchy selectors even though this layer lives outside a view.
    layer.superlayer();
    layer.isOpaque();
    layer.removeFromSuperlayer();
    let thread = std::thread::spawn(move || {
        let mut d = MetalDevice::for_host(&host, Default::default()).unwrap();
        d.attach_host_layer(SURFACE, &host, [SIDE, SIDE], true)
            .unwrap();
        d.resize_metal_layer(SURFACE, 12, 16).unwrap();
        assert!(d.acquire_drawable(SURFACE, Duration::ZERO).unwrap());
        d.release_drawable(SURFACE).unwrap();
        let replies = submit(&mut d, 20, &sized_present(20, [12, 16]));
        assert_eq!(skipped(&replies), 0, "{replies:?}");
        if MetalDevice::has_display_link() {
            assert_eq!(
                d.pace_metal_layer(SURFACE, None).unwrap(),
                Pacing::DisplayLink
            );
            #[cfg(debug_assertions)]
            assert!(d.pacing_probe(SURFACE).unwrap().created_on_pacing_thread());
            d.next_display_update(SURFACE, Duration::from_secs(2))
                .unwrap()
                .expect("a paced update on the observed layer");
            let replies = submit(&mut d, 21, &sized_present(21, [12, 16]));
            assert_eq!(skipped(&replies), 0, "{replies:?}");
        }
        d.lose_device();
        d.recover_device().unwrap();
        d.attach_host_layer(SURFACE, &host, [12, 16], true).unwrap();
        d.detach_surface(SURFACE);
    });
    let frame = thread.thread().id();
    thread.join().unwrap();
    let main = std::thread::current().id();
    drop(layer);
    let deadline = Instant::now() + Duration::from_secs(3);
    while weak.load().is_some() {
        assert!(
            Instant::now() < deadline,
            "pacing teardown still holds the observed layer"
        );
        pump();
    }
    let messages = calls.messages.lock().unwrap();
    for name in [
        "setMaximumDrawableCount:",
        "setColorspace:",
        "setFramebufferOnly:",
        "setPixelFormat:",
        "setAllowsNextDrawableTimeout:",
        "setDevice:",
    ] {
        assert_eq!(
            messages
                .iter()
                .filter(|m| m.0 == name)
                .copied()
                .collect::<Vec<_>>(),
            [(name, main)]
        );
    }
    for name in [
        "setDrawableSize:",
        "device",
        "drawableSize",
        "pixelFormat",
        "colorspace",
        "framebufferOnly",
        "allowsNextDrawableTimeout",
        "maximumDrawableCount",
        "superlayer",
        "isOpaque",
        "removeFromSuperlayer",
    ] {
        assert!(messages.contains(&(name, main)), "{name}: {messages:?}");
    }
    assert!(messages.contains(&("nextDrawable", frame)));
    assert!(
        messages
            .iter()
            .all(|&(name, id)| id == main || (name == "nextDrawable" && id == frame)),
        "{messages:?}"
    );
}

/// The world can request several render sizes before the window processes layout.
fn game_window_size(main: MainThreadMarker) {
    use std::sync::{Arc, mpsc};
    let calls = Arc::new(observed::Calls::default());
    let layer = observed::ObservedLayer::observing(calls.clone());
    let view = NSView::new(main);
    view.setLayer(Some(&layer));
    view.setWantsLayer(true);
    let window = exact_gpu_metal::WindowLayer::from_window(&observed::view_handle(&view)).unwrap();
    let (posted, requests) = mpsc::channel();
    let (applied, ready) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let mut d = MetalDevice::new(Default::default()).unwrap();
        d.attach_window(SURFACE, &window, [SIDE, SIDE], true)
            .unwrap();
        d.resize_metal_layer(SURFACE, 20, 30).unwrap();
        d.resize_metal_layer(SURFACE, 12, 16).unwrap();
        posted.send(()).unwrap();
        ready.recv().unwrap();
        // This extent travelled from the world to main's layout queue.
        let mut drawn = false;
        for id in 30..35 {
            if d.acquire_drawable(SURFACE, Duration::from_secs(2)).unwrap()
                && skipped(&submit(&mut d, id, &sized_present(id, [12, 16]))) == 0
            {
                drawn = true;
                break;
            }
        }
        assert!(drawn, "no picture at the world's posted extent");

        d.resize_metal_layer(SURFACE, 40, 50).unwrap();
        d.detach_surface(SURFACE);
    });
    requests.recv().unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while layer.drawableSize() != CGSize::new(12., 16.) {
        assert!(Instant::now() < deadline, "main missed the window resize");
        pump();
    }
    applied.send(()).unwrap();
    thread.join().unwrap();
    pump();
    assert_eq!(layer.drawableSize(), CGSize::new(12., 16.));
    let messages = calls.messages.lock().unwrap();
    for setter in [
        "setDevice:",
        "setDrawableSize:",
        "setOpaque:",
        "setContentsGravity:",
    ] {
        let threads: Vec<_> = messages
            .iter()
            .filter(|m| m.0 == setter)
            .map(|m| m.1)
            .collect();
        assert_eq!(
            threads,
            [std::thread::current().id()],
            "{setter}: {messages:?}"
        );
    }
}

fn sized_present(id: u64, [width, height]: [u32; 2]) -> Frame {
    let texture = Handle::new(id as u32, 1);
    Frame {
        commands: vec![
            Command::CreateTexture(
                texture,
                TextureDesc {
                    size: Size { width, height },
                    format: Format::Bgra8Unorm,
                    samples: SampleCount::One,
                    usage: TextureUsage::RENDER_ATTACHMENT,
                    layers: 0,
                },
            ),
            Command::Present {
                target: PresentTarget::Surface {
                    surface: SURFACE,
                    texture,
                },
            },
        ],
        bytes: vec![],
    }
}

/// A size value ahead of layout and a layout ahead of the size value each cost a
/// skipped present. The next matching submission encodes into a real drawable.
fn resize_order(main: MainThreadMarker) {
    use std::sync::mpsc;
    let layer = CAMetalLayer::new();
    let layout = HostLayer::new(&layer, main).unwrap();
    let small = [12, 16];
    let target = [SIDE, SIDE];
    layout.set_pixel_size(small, main).unwrap();
    let host = layout.clone();
    let (request, sizes) = mpsc::channel();
    let (applied, ready) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let mut d = MetalDevice::for_host(&host, Default::default()).unwrap();
        d.attach_host_layer(SURFACE, &host, small, true).unwrap();
        let layout = |size| {
            request.send(size).unwrap();
            ready.recv().unwrap();
        };
        let picture = |d: &mut MetalDevice, id, [width, height]: [u32; 2], mismatch: bool| {
            let replies = submit(d, id, &sized_present(id, [width, height]));
            assert_eq!(skipped(&replies), usize::from(mismatch), "{replies:?}");
            if mismatch {
                assert_eq!(
                    replies
                        .iter()
                        .filter(|r| r.submission == SubmissionId(id)
                            && r.body == ReplyBody::Presentation(Presentation::PresentSkipped))
                        .count(),
                    1
                );
            }
        };
        d.resize_metal_layer(SURFACE, SIDE, SIDE).unwrap();
        picture(&mut d, 30, target, true);
        layout(target);
        picture(&mut d, 31, target, false);
        layout(small);
        picture(&mut d, 32, target, true);
        d.resize_metal_layer(SURFACE, small[0], small[1]).unwrap();
        picture(&mut d, 33, small, false);
    });
    for size in sizes {
        layout.set_pixel_size(size, main).unwrap();
        applied.send(()).unwrap();
    }
    thread.join().unwrap();
}

/// The layout sends new pixels but leaves the drawable pool at its original size.
fn persistent_size_mismatch(main: MainThreadMarker) {
    use std::sync::mpsc;
    let layer = CAMetalLayer::new();
    layer.setDrawableSize(CGSize::new(12., 16.));
    let host = HostLayer::new(&layer, main).unwrap();
    let layout = host.clone();
    let (request, sizes) = mpsc::channel();
    let (applied, ready) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let mut d = MetalDevice::for_host(&host, Default::default()).unwrap();
        d.attach_host_layer(SURFACE, &host, [31, 32], true).unwrap();
        let mut id = 100;
        let mut picture = |d: &mut MetalDevice, pixels| {
            id += 1;
            d.submit(SubmissionId(id), &sized_present(id, pixels));
            d.poll()
        };
        let skips = |replies: &[Reply]| {
            assert_eq!(skipped(replies), 1, "{replies:?}");
            assert!(replies.iter().any(|r| r.body == ReplyBody::Committed));
        };
        // Changing the expected extent starts a fresh allowance.
        for _ in 0..4 {
            skips(&picture(&mut d, [31, 32]));
        }
        for _ in 0..4 {
            d.resize_metal_layer(SURFACE, 32, 32).unwrap();
            skips(&picture(&mut d, [32, 32]));
        }
        let replies = picture(&mut d, [32, 32]);
        assert!(
            matches!(&replies[..], [Reply { body: ReplyBody::Refused(r), .. }]
            if r.reason.contains("12×16") && r.reason.contains("32×32")
                && r.reason.contains("HostLayer::set_pixel_size on the main thread")
                && r.reason.contains("automatic drawable resizing")),
            "{replies:?}"
        );

        let layout = |size| {
            request.send(size).unwrap();
            ready.recv().unwrap();
        };
        // A matching drawable clears the count even at the same frame extent.
        for _ in 0..2 {
            layout([32, 32]);
            let replies = picture(&mut d, [32, 32]);
            assert_eq!(skipped(&replies), 0, "{replies:?}");
            assert!(replies.iter().any(|r| r.body == ReplyBody::Committed));
            layout([12, 16]);
            for _ in 0..4 {
                skips(&picture(&mut d, [32, 32]));
            }
        }
    });
    for size in sizes {
        layout.set_pixel_size(size, main).unwrap();
        applied.send(()).unwrap();
    }
    thread.join().unwrap();
}

/// Main writes the following extent while the frame is taking the current one.
/// Alternate resizes with the current update still in the slot and already handed off.
pub(super) fn paced_live_resize(window: &Window, main: MainThreadMarker) -> Result<(), String> {
    if !MetalDevice::has_display_link() {
        return Ok(());
    }
    use std::sync::mpsc;
    let pixels = |i: u32| [32 + i, 24 + i];
    let layout = HostLayer::new(&window.layer, main)?;
    layout.set_pixel_size(pixels(1), main)?;
    let host = layout.clone();
    let (request, sizes) = mpsc::channel();
    let (applied, ready) = mpsc::channel();
    let thread = std::thread::spawn(move || -> Result<(), String> {
        let mut d = MetalDevice::for_host(&host, Default::default())?;
        d.attach_host_layer(SURFACE, &host, pixels(0), true)?;
        assert_eq!(d.pace_metal_layer(SURFACE, Some(30.))?, Pacing::DisplayLink);
        let next = |d: &mut MetalDevice| {
            d.next_display_update(SURFACE, Duration::from_secs(2))?
                .ok_or("no live resize update".to_string())
        };
        let mut update = next(&mut d)?;
        let mut misses = skipped(&submit(&mut d, 100, &sized_present(100, pixels(0))));
        assert_eq!(misses, 1, "the first frame precedes the layout value");
        for i in 1..=60 {
            // The first update belongs to the following frame. Thereafter wait for
            // the callback for this step before main starts the next layout.
            if i > 1 {
                let end = Instant::now() + Duration::from_secs(2);
                while d.display_link_updates(SURFACE)?.0 == update.serial {
                    if Instant::now() >= end {
                        return Err(format!("no display link update for live resize {i}"));
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            let held = i % 2 == 0;
            if held {
                update = next(&mut d)?;
            }
            let [w, h] = pixels(i);
            d.resize_metal_layer(SURFACE, w, h)?;
            request.send(pixels(i + 1)).unwrap();
            ready.recv().unwrap();
            if !held {
                update = next(&mut d)?;
            }
            let id = 100 + u64::from(i);
            misses += skipped(&submit(&mut d, id, &sized_present(id, [w, h])));
        }
        println!("live resize: {misses}/61 pictures skipped");
        if misses > 1 {
            return Err(format!("{misses}/61 pictures skipped during live resize"));
        }
        Ok(())
    });
    while !thread.is_finished() {
        if let Ok(size) = sizes.recv_timeout(Duration::from_millis(1)) {
            layout.set_pixel_size(size, main).unwrap();
            applied.send(()).unwrap();
        }
        pump();
    }
    thread.join().expect("live resize frame thread")
}

fn reattach_hidden(main: MainThreadMarker) {
    let calls = std::sync::Arc::new(observed::Calls::default());
    let layer = observed::ObservedLayer::observing(calls.clone());
    let host = HostLayer::new(&layer, main).unwrap();
    host.set_pixel_size([SIDE, SIDE], main).unwrap();
    std::thread::spawn(move || {
        let mut d = MetalDevice::for_host(&host, Default::default()).unwrap();
        d.attach_host_layer(SURFACE, &host, [SIDE, SIDE], true)
            .unwrap();
        d.set_surface_visible(SURFACE, false).unwrap();
        for lost in [false, true] {
            if lost {
                d.lose_device();
                d.recover_device().unwrap();
            } else {
                d.detach_surface(SURFACE);
            }
            let why = d.set_surface_visible(SURFACE, false).unwrap_err();
            assert!(why.contains("fix:") && why.contains("attach"), "{why}");
            d.attach_host_layer(SURFACE, &host, [SIDE, SIDE], false)
                .unwrap();
            assert!(!d.acquire_drawable(SURFACE, Duration::ZERO).unwrap());
        }
        assert!(
            !calls
                .messages
                .lock()
                .unwrap()
                .iter()
                .any(|m| m.0 == "nextDrawable")
        );
        d.set_surface_visible(SURFACE, true).unwrap();
        assert!(d.acquire_drawable(SURFACE, Duration::ZERO).unwrap());
    })
    .join()
    .unwrap();
}

/// At least one executor retain must reach main after the in-flight buffer drops.
/// The system may still hold the layer through the drawable it is presenting.
fn release_with_a_picture_in_flight(main: MainThreadMarker, end: &'static str) {
    use dispatch2::DispatchQueue;
    let calls = std::sync::Arc::new(observed::Calls::default());
    let layer = observed::ObservedLayer::observing(calls.clone());
    let host = HostLayer::new(&layer, main).unwrap();
    host.set_pixel_size([SIDE, SIDE], main).unwrap();
    drop(layer);
    let events = calls.clone();
    let thread = std::thread::spawn(move || {
        let mut d = MetalDevice::for_host(&host, Default::default()).unwrap();
        d.attach_host_layer(SURFACE, &host, [SIDE, SIDE], true)
            .unwrap();
        drop(host);
        setup_texture(&mut d);
        assert!(d.acquire_drawable(SURFACE, Duration::ZERO).unwrap());
        d.submit(SubmissionId(10), &frame(1));
        assert!(d.acquire_drawable(SURFACE, Duration::ZERO).unwrap());
        if end == "detach" {
            d.detach_surface(SURFACE);
        }
        let main_releases = || {
            DispatchQueue::main().exec_sync(|| ());
            events
                .releases
                .lock()
                .unwrap()
                .iter()
                .filter(|on_main| **on_main)
                .count()
        };
        let before = main_releases();
        if end == "loss" {
            d.lose_device();
        }
        drop(d);
        let after = main_releases();
        assert!(
            after > before,
            "{end}: no main-thread retain outlived the flight: {before} -> {after}"
        );
    });
    while !thread.is_finished() {
        pump();
        std::thread::sleep(Duration::from_millis(1));
    }
    let frame_thread = thread.thread().id();
    thread.join().unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while calls.final_release.lock().unwrap().is_empty() && Instant::now() < deadline {
        pump();
    }
    // Metal can keep another retain past teardown and release it on a system thread.
    let final_release = calls.final_release.lock().unwrap();
    assert!(
        matches!(&final_release[..], [last] if *last != frame_thread),
        "{end}: {final_release:?}"
    );
}
