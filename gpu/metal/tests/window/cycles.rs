//! What each lifecycle event on a paced layer should cause, and what stopping
//! a link leaves behind, counted from the first cycle (LLP 1187 D4.2, D7).
use super::*;
#[cfg(debug_assertions)]
use exact_gpu_metal::PacingProbe;

#[cfg(debug_assertions)]
fn threads() -> usize {
    let out = std::process::Command::new("/bin/ps")
        .args(["-M", "-p", &std::process::id().to_string()])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).lines().count() - 1
}

#[cfg(debug_assertions)]
/// The fewest threads over `seconds`, once the process has settled.
fn settled_threads(seconds: usize) -> usize {
    pump();
    (0..seconds * 4)
        .map(|_| {
            std::thread::sleep(Duration::from_millis(250));
            threads()
        })
        .min()
        .unwrap()
}

/// Waits until the process has no more threads than `first`. The system's
/// idle worker threads leave within seconds; a thread a stopped link left
/// behind never does. Returns the wait, or the fewest seen in 30 s.
#[cfg(debug_assertions)]
fn returns_to(first: usize) -> Result<Duration, usize> {
    pump();
    let begun = Instant::now();
    let mut fewest = usize::MAX;
    while begun.elapsed() < Duration::from_secs(30) {
        fewest = fewest.min(threads());
        if fewest <= first {
            return Ok(begun.elapsed());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err(fewest)
}

#[cfg(debug_assertions)]
/// Waits until nothing the probe watches is alive.
fn released(probe: &PacingProbe) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    while probe.alive() != 0 {
        if Instant::now() > deadline {
            return false;
        }
        pump();
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

#[cfg(debug_assertions)]
/// What an event on a paced layer should cause.
pub(super) enum Expect {
    /// The next update arrives and its frame presents.
    Presents,
    /// The link's updates are spaced at the rate the cycle set.
    Rate(fn(usize) -> f64),
    /// The link stops and everything it owned is released.
    Stops,
}

#[cfg(debug_assertions)]
/// The rate of the link's updates, from the spacing of their targets.
fn update_rate(d: &mut MetalDevice, id: &mut u64) -> Result<f64, String> {
    let mut targets = vec![];
    for i in 0..5 {
        let update = d
            .next_display_update(SURFACE, Duration::from_secs(2))?
            .ok_or("no update while measuring the rate")?;
        targets.push(update.target);
        *id += 1;
        submit(d, *id, &frame(i));
        pump();
    }
    let spacing = targets
        .windows(2)
        .map(|w| w[1] - w[0])
        .fold(f64::MAX, f64::min);
    Ok(1.0 / spacing)
}

#[cfg(debug_assertions)]
/// Runs `cycles` of an event on a paced layer, asserting each cycle's
/// outcome, then that no thread, pacing object or drawable pool outlived its
/// cycle, counted from the end of the first. Returns every failure.
pub(super) fn lifecycle(
    w: &Window,
    label: &str,
    cycles: usize,
    event: impl Fn(&mut MetalDevice, &Window, usize),
    expect: Expect,
) -> Vec<String> {
    let mut d = MetalDevice::new(Capabilities::default()).unwrap();
    attach(&mut d, &w.layer, true);
    let mut errors = vec![];
    let mut first = None;
    let mut id = BASE;
    for i in 0..cycles {
        if d.metal_pacing(SURFACE) != Some(Pacing::DisplayLink)
            && let Err(e) = d.pace_metal_layer(SURFACE, None)
        {
            errors.push(format!("{label} cycle {i}: pacing refused: {e}"));
        }
        let Ok(probe) = d.pacing_probe(SURFACE) else {
            errors.push(format!("{label} cycle {i}: the layer is not paced"));
            break;
        };
        event(&mut d, w, i);
        let outcome = match &expect {
            Expect::Presents => match d.next_display_update(SURFACE, Duration::from_secs(2)) {
                Ok(Some(_)) => {
                    id += 1;
                    match skipped(&submit(&mut d, id, &frame(i))) {
                        0 => Ok(()),
                        _ => Err("its frame skipped the present".to_string()),
                    }
                }
                Ok(None) => Err("no update came".into()),
                Err(e) => Err(e),
            },
            Expect::Rate(rate) => match update_rate(&mut d, &mut id) {
                Ok(measured) if (measured - rate(i)).abs() <= 0.25 * rate(i) => Ok(()),
                Ok(measured) => Err(format!(
                    "updates at {measured:.1} Hz after setting {}",
                    rate(i)
                )),
                Err(e) => Err(e),
            },
            Expect::Stops => {
                if d.metal_surface(SURFACE).is_some() {
                    Err("the layer is still attached".into())
                } else if !released(&probe) {
                    Err(format!(
                        "{} pacing objects outlived the stop",
                        probe.alive()
                    ))
                } else {
                    d = MetalDevice::new(Capabilities::default()).unwrap();
                    attach(&mut d, &w.layer, true);
                    Ok(())
                }
            }
        };
        if let Err(e) = outcome {
            errors.push(format!("{label} cycle {i}: {e}"));
            if errors.len() >= 3 {
                break;
            }
        }
        pump();
        if i == 0 {
            first = Some((settled_threads(1), d.current_allocated_size().unwrap_or(0)));
        }
    }
    if let Ok(probe) = d.pacing_probe(SURFACE) {
        d.detach_surface(SURFACE);
        if !released(&probe) {
            errors.push(format!(
                "{label}: {} pacing objects outlived the detach",
                probe.alive()
            ));
        }
    }
    let (threads_first, bytes_first) = first.unwrap_or_default();
    let (threads_end, bytes_end) = (settled_threads(1), d.current_allocated_size().unwrap_or(0));
    println!(
        "cycles {label}: {cycles}; threads {threads_first} after the first, {threads_end} at the end; device bytes {bytes_first}, {bytes_end}"
    );
    // System worker pools grow by a thread or two however many cycles run;
    // a thread left by each cycle would add two hundred. The teardown cycles,
    // which stop a link before or at its first update, allow none.
    if threads_end > threads_first + 2 {
        errors.push(format!(
            "{label}: {} threads outlived their cycles",
            threads_end - threads_first
        ));
    }
    // The layer's pool of at most three drawables is counted by the device and
    // filled lazily.
    if bytes_end > bytes_first + 3 * u64::from(SIDE * SIDE * 4) {
        errors.push(format!(
            "{label}: {} device bytes outlived their cycles",
            bytes_end - bytes_first
        ));
    }
    errors
}

#[cfg(debug_assertions)]
/// The events of a paced layer and what each should cause.
pub(super) fn events(w: &Window) -> Vec<String> {
    let side = |i: usize| SIDE / 2 + (i % 4) as u32 * 16;
    let mut errors = vec![];
    errors.extend(lifecycle(
        w,
        "resize away and back",
        200,
        |d, _, i| {
            d.resize_metal_layer(SURFACE, side(i), side(i)).unwrap();
            d.resize_metal_layer(SURFACE, SIDE, SIDE).unwrap();
        },
        Expect::Presents,
    ));
    let rate = |i: usize| if i.is_multiple_of(2) { 30.0 } else { 60.0 };
    errors.extend(lifecycle(
        w,
        "rate change",
        200,
        move |d, _, i| {
            d.set_metal_frame_rate(SURFACE, Some(rate(i) as f32))
                .unwrap();
        },
        Expect::Rate(rate),
    ));
    errors.extend(lifecycle(
        w,
        "occlusion",
        200,
        |_, w, i| {
            if i.is_multiple_of(2) {
                w.window.orderOut(None);
            } else {
                w.window.orderFrontRegardless();
            }
            pump();
        },
        Expect::Presents,
    ));
    w.window.orderFrontRegardless();
    errors.extend(lifecycle(
        w,
        "suspension and return",
        200,
        |_, w, i| {
            if i.is_multiple_of(2) {
                w.layer.removeFromSuperlayer();
                w.view.setLayer(None);
            } else {
                w.view.setLayer(Some(&w.layer));
            }
            pump();
        },
        Expect::Presents,
    ));
    w.view.setLayer(Some(&w.layer));
    errors.extend(lifecycle(
        w,
        "lost device",
        200,
        |d, _, _| {
            d.lose_device();
            d.poll();
        },
        Expect::Stops,
    ));
    // Seeds: a rate setter that sets nothing, and a resize behind the
    // executor after which every present is skipped. Each must be refused.
    let seeds = [
        lifecycle(
            w,
            "seeded rate setter that sets nothing",
            4,
            |_, _, _| {},
            Expect::Rate(rate),
        ),
        lifecycle(
            w,
            "seeded resize that skips every present",
            4,
            |d, w, i| {
                // From the second cycle the executor refuses its own resize by name:
                // the cycle before changed the layer's size behind it.
                for s in [side(i), SIDE] {
                    if let Err(e) = d.resize_metal_layer(SURFACE, s, s) {
                        assert!(
                            e.contains("drawableSize changed outside the executor"),
                            "{e}"
                        );
                    }
                }
                let behind = f64::from(side(i) + 8);
                w.layer.setDrawableSize(CGSize::new(behind, behind));
            },
            Expect::Presents,
        ),
    ];
    for (seed, refused) in ["rate setter", "resize"].iter().zip(seeds) {
        match refused.first() {
            Some(e) => println!("cycles seed {seed}: refused: {e}"),
            None => errors.push(format!("the seeded {seed} was not refused")),
        }
    }
    errors
}

#[cfg(debug_assertions)]
/// Stopping a link before its first update leaves nothing behind: the host
/// paces slowly enough that the first update comes after the stop; a layer
/// stays suspended; a device is lost at once. Two hundred cycles each.
pub(super) fn teardown(w: &Window) -> Vec<String> {
    let mut errors = vec![];
    let mut run = |label: &str, rate: Option<f32>, lose: bool| {
        let mut first = None;
        for i in 0..200 {
            let mut d = MetalDevice::new(Capabilities::default()).unwrap();
            attach(&mut d, &w.layer, true);
            let probe = match d.pace_metal_layer(SURFACE, rate) {
                Ok(Pacing::DisplayLink) => d.pacing_probe(SURFACE).unwrap(),
                other => {
                    errors.push(format!("{label} cycle {i}: {other:?}"));
                    break;
                }
            };
            if lose {
                d.lose_device();
                d.poll();
            } else {
                d.detach_surface(SURFACE);
            }
            if !released(&probe) {
                errors.push(format!(
                    "{label} cycle {i}: {} pacing objects outlived the stop",
                    probe.alive()
                ));
                break;
            }
            if i == 0 {
                first = Some(settled_threads(2));
            }
        }
        let first = first.unwrap_or_default();
        match returns_to(first) {
            Ok(waited) => println!(
                "teardown {label}: 200 cycles; threads back to the first cycle's {first} after {waited:?}"
            ),
            Err(fewest) => errors.push(format!(
                "{label}: threads never came back to the first cycle's {first}: {fewest} at the fewest over 30 s"
            )),
        }
    };
    run("first update after the stop", Some(SLOW), false);
    w.layer.removeFromSuperlayer();
    w.view.setLayer(None);
    pump();
    run("a layer that stays suspended", None, false);
    w.view.setLayer(Some(&w.layer));
    pump();
    run("a device lost at once", None, true);
    errors
}

/// A missed update, on a layer whose host disabled its timeout: the next frame
/// is skipped rather than waiting on the layer, and once the link has let go,
/// the layer's `nextDrawable` waits at most its timeout.
pub(super) fn missed_update(w: &Window) -> Vec<String> {
    let mut d = MetalDevice::new(Capabilities::default()).unwrap();
    attach(&mut d, &w.layer, false);
    if d.pace_metal_layer(SURFACE, None) != Ok(Pacing::DisplayLink) {
        return vec!["missed update: the layer is not paced by the link".into()];
    }
    for i in 0..10 {
        if let Ok(Some(_)) = d.next_display_update(SURFACE, Duration::from_secs(1)) {
            submit(&mut d, BASE + i, &frame(i as usize));
        }
        pump();
    }
    let mut errors = vec![];
    while let Ok(Some(_)) = d.next_display_update(SURFACE, Duration::ZERO) {}
    let replies = submit(&mut d, BASE + 10, &frame(10));
    if skipped(&replies) != 1 {
        errors.push("missed update: the next frame presented through the layer".into());
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while !matches!(d.metal_pacing(SURFACE), Some(Pacing::NextDrawable(_))) {
        if Instant::now() > deadline {
            errors.push("missed update: the stopped link never let go of the layer".into());
            return errors;
        }
        pump();
        std::thread::sleep(Duration::from_millis(5));
    }
    if !w.layer.allowsNextDrawableTimeout() {
        errors.push("missed update: the layer's nextDrawable waits without bound".into());
    }
    if skipped(&submit(&mut d, BASE + 11, &frame(11))) != 0 {
        errors.push("missed update: the layer did not present through nextDrawable".into());
    }
    errors
}

/// A frame that arrives while a stopped link has not let go of the layer
/// acquires no drawable and waits for none; once it has, the layer presents
/// through `nextDrawable`. The host paces slowly, so the stop comes before
/// the link's first update.
pub(super) fn switch_back(w: &Window) -> Vec<String> {
    let mut d = MetalDevice::new(Capabilities::default()).unwrap();
    attach(&mut d, &w.layer, true);
    if d.pace_metal_layer(SURFACE, Some(SLOW)) != Ok(Pacing::DisplayLink) {
        return vec!["switch back: the layer is not paced by the link".into()];
    }
    let mut errors = vec![];
    if let Ok(Some(_)) = d.next_display_update(SURFACE, Duration::ZERO) {
        errors.push("switch back: an update came at once".into());
    }
    let begun = Instant::now();
    let replies = submit(&mut d, BASE, &frame(0));
    if skipped(&replies) != 1 || begun.elapsed() > Duration::from_millis(50) {
        errors.push(format!(
            "switch back: a frame during the switch presented {} times after {:?}",
            1 - skipped(&replies),
            begun.elapsed()
        ));
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while !matches!(d.metal_pacing(SURFACE), Some(Pacing::NextDrawable(_))) {
        if Instant::now() > deadline {
            errors.push("switch back: the stopped link never let go of the layer".into());
            return errors;
        }
        pump();
        std::thread::sleep(Duration::from_millis(5));
    }
    if skipped(&submit(&mut d, BASE + 1, &frame(1))) != 0 {
        errors.push("switch back: the layer did not present through nextDrawable".into());
    }
    errors
}
