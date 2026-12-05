//! The device's warmed asking thread and its kept compile threads (LLP 1187 §9): when they
//! are made, how many, and that none outlives its device or a loss.
use super::*;
use crate::{kept, resources::RUN};
use std::rc::Rc;
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};

fn open(saved: Option<&[u8]>) -> VulkanDevice {
    let validation = std::env::var_os("EXACT_VULKAN_VALIDATION").is_some();
    VulkanDevice::open_cached(Capabilities::default(), validation, saved).unwrap()
}

/// A device with the draw-state shader alone, which holds one vertex entry and no run, and a
/// first frame of so many pipelines.
fn launch(saved: Option<&[u8]>, pipelines: u32) -> (VulkanDevice, Frame) {
    let (wgsl, shader) = draw_state_shader();
    let mut d = open(saved);
    d.register(vec![shader.clone()]).unwrap();
    let frame = rewrite(&draw_states::launch(pipelines), &[(wgsl, shader)]);
    (d, frame)
}

/// The same frame on a device whose registered shaders hold a run of vertex entries.
fn run(saved: Option<&[u8]>, pipelines: u32) -> (VulkanDevice, Frame) {
    let (wgsl, shader) = draw_state_shader();
    let mut d = open(saved);
    register_run(&mut d);
    let frame = rewrite(&draw_states::launch(pipelines), &[(wgsl, shader)]);
    (d, frame)
}

/// Thread starts asked for, and threads kept.
fn threads(d: &VulkanDevice) -> (u64, usize) {
    (d.cx.trace.borrow().spawns_asked, d.launch.kept.count())
}

/// Drops the device and reads, once it is gone: its threads made, returned and joined, and
/// the frame's pipelines and warming pipelines the driver still held.
fn dropped(d: VulkanDevice, name: &str) -> ([u64; 3], [i64; 2]) {
    let (tally, compiler) = (d.launch.kept.tally(), d.cx.compiler());
    assert_clean(d, name);
    let read = (tally.read(), compiler.live());
    eprintln!(
        "{name}: {} threads made, {} returned, {} joined; {:?} pipelines left",
        read.0[0], read.0[1], read.0[2], read.1
    );
    read
}

/// The asking thread makes and destroys the warming pipeline as the device opens, so the
/// first pipeline a product asks for is not that thread's first native call. A lone pipeline
/// is made there, and a device that makes only lone pipelines makes no thread.
#[test]
fn a_device_warms_its_asking_thread_as_it_opens_and_makes_no_thread_for_a_lone_pipeline() {
    let (mut d, frame) = launch(None, 1);
    let here = std::thread::current().id();
    let warmed = d.cx.pipeline_calls();
    assert!(
        matches!(warmed[..], [call] if call.warm && call.thread == here),
        "{warmed:?}"
    );
    replay(&mut d, SubmissionId(1), &frame);
    let calls = d.cx.pipeline_calls();
    assert!(
        matches!(calls[..], [_, call] if !call.warm && call.thread == here),
        "{calls:?}"
    );
    assert_eq!((threads(&d), d.cx.live_pipelines()), ((0, 0), 1));
    assert_eq!(dropped(d, "no pool"), ([0, 0, 0], [0, 0]));
}

/// Below a run of registered vertex entries a device starts no thread for any batch: the
/// asking thread makes every pipeline of a batch of three and of batches of eight and four,
/// each in a native call of that thread's.
#[test]
fn below_a_run_of_vertex_entries_the_asking_thread_compiles_every_batch_alone() {
    let here = std::thread::current().id();
    for pipelines in [3, 12] {
        let (mut d, frame) = launch(None, pipelines);
        replay(&mut d, SubmissionId(1), &frame);
        assert_eq!(
            (threads(&d), d.cx.live_pipelines()),
            ((0, 0), i64::from(pipelines)),
            "{pipelines} pipelines"
        );
        let calls = d.cx.pipeline_calls();
        assert_eq!(calls.len(), 1 + pipelines as usize);
        assert!(calls.iter().all(|call| call.thread == here), "{calls:?}");
        assert_eq!(dropped(d, "below a run"), ([0, 0, 0], [0, 0]));
    }
}

/// A device that holds a run of vertex entries makes its seven threads once, ahead of any
/// frame, and a batch of three and batches of eight and four find them kept; a device whose
/// saved cache loaded makes none. Each is joined as its device is dropped, and nothing is
/// left with the driver.
#[test]
fn a_run_makes_the_threads_once_and_a_loaded_cache_makes_none() {
    let (mut three, frame) = run(None, 3);
    assert_eq!(threads(&three), (7, 7));
    replay(&mut three, SubmissionId(1), &frame);
    assert_eq!(threads(&three), (7, 7));
    assert_eq!(dropped(three, "a batch of three"), ([7, 7, 7], [0, 0]));

    // Batches of eight and four: the second finds its threads kept.
    let (mut twelve, frame) = run(None, 12);
    replay(&mut twelve, SubmissionId(1), &frame);
    assert_eq!(threads(&twelve), (7, 7));
    let saved = twelve.save_pipeline_cache().unwrap();
    assert_eq!(dropped(twelve, "batches of twelve"), ([7, 7, 7], [0, 0]));

    let (mut warm, frame) = run(Some(&saved), 12);
    assert!(warm.pipeline_cache().loaded);
    replay(&mut warm, SubmissionId(1), &frame);
    assert_eq!((threads(&warm), warm.cx.live_pipelines()), ((0, 0), 12));
    assert_eq!(dropped(warm, "a loaded cache"), ([0, 0, 0], [0, 0]));
}

/// A frame with no pipeline for a kept thread wakes none of them: not a frame that makes
/// other objects and no pipeline, whose every batch is empty, nor a lone pipeline, which is
/// the asking thread's. A batch of three wakes the parked threads once, for its two others.
#[test]
fn a_frame_with_no_pipeline_for_a_kept_thread_wakes_none() {
    for (pipelines, wakes, others) in [(0, 0, 0), (1, 0, 0), (3, 1, 2)] {
        let (mut d, mut frame) = run(None, pipelines.max(1));
        if pipelines == 0 {
            // The buffers, texture, layouts and groups a launch makes ahead of its pipelines.
            let made = |c: &Command| matches!(c, Command::CreateRenderPipeline(..));
            let first = frame.commands.iter().position(made).unwrap();
            frame.commands.truncate(first);
        }
        assert_eq!(threads(&d), (7, 7));
        replay(&mut d, SubmissionId(1), &frame);
        let tally = d.launch.kept.tally();
        let read = [&tally.woken, &tally.given].map(|count| count.load(Ordering::Acquire));
        assert_eq!(read, [wakes, others], "{pipelines} pipelines");
        assert_eq!(dropped(d, "woken"), ([7, 7, 7], [0, 0]));
    }
}

/// The rule of when the threads are made ahead of any frame: as the device's registered
/// shaders come to hold a run of vertex entries, and not one entry sooner, nor where a saved
/// cache loaded. Each thread made ahead warms, and each is joined as the device is dropped.
#[test]
fn a_run_of_registered_vertex_entries_makes_the_threads_ahead_of_any_frame() {
    let vertex = |shader: &BakedVulkanShader| {
        let entries = shader.reflection.entries.iter();
        entries.filter(|e| e.stage == Stages::Vertex).count()
    };
    let mut d = open(None);
    let (mut entries, mut registered) = (0, vec![]);
    for (_, shader) in baked() {
        if entries >= RUN || d.register(vec![shader.clone()]).is_err() {
            continue;
        }
        entries += vertex(&shader);
        registered.push(shader);
        let ahead = if entries >= RUN { kept::MOST } else { 0 };
        assert_eq!(
            threads(&d),
            (ahead as u64, ahead),
            "{entries} vertex entries"
        );
    }
    assert!(
        entries >= RUN,
        "the corpus holds {entries} vertex entries, no run"
    );
    let saved = d.save_pipeline_cache().unwrap();
    d.launch.kept.end();
    let warming: Vec<_> = d.cx.pipeline_calls();
    let on: std::collections::HashSet<_> = warming.iter().map(|call| call.thread).collect();
    assert!(warming.iter().all(|call| call.warm));
    assert_eq!((warming.len(), on.len()), (1 + kept::MOST, 1 + kept::MOST));
    assert_eq!(dropped(d, "a pool made ahead"), ([7, 7, 7], [0, 0]));

    let mut warm = open(Some(&saved));
    assert!(warm.pipeline_cache().loaded);
    warm.register(registered).unwrap();
    assert_eq!(threads(&warm), (0, 0));
    assert_eq!(
        dropped(warm, "a run and a loaded cache"),
        ([0, 0, 0], [0, 0])
    );
}

/// A device of a generation of its own on the instance of `first`, whose context is dealt
/// what `deal` deals it before the device warms its asking thread.
fn reopened(
    first: &VulkanDevice,
    deal: impl FnOnce(&Rc<crate::ffi::Context>),
) -> Result<VulkanDevice, String> {
    let caps = Capabilities::default();
    let cx = first
        .cx
        .reopen::<crate::presentation_mode::Plain>(first.timeline, caps)?;
    deal(&cx);
    VulkanDevice::from_context(cx, caps, first.validation, first.timeline)
}

type Deal = fn(&Rc<crate::ffi::Context>);

/// A device lost while it warms its asking thread does not open: not where the loss is met
/// making what the warming pipeline is made from, nor where the native pipeline call returns
/// it. Nothing of it is left with the driver.
#[test]
fn a_device_lost_as_it_warms_its_asking_thread_does_not_open() {
    const LOST: vk::Result = vk::Result::ERROR_DEVICE_LOST;
    let first = open(None);
    let modules: Deal =
        |cx| cx.trace.borrow_mut().faults = vec![(crate::ffi::Point::ShaderModule, LOST, 1)];
    let call: Deal = |cx| cx.deal_warming(1, LOST);
    for (name, deal) in [("its modules", modules), ("its native call", call)] {
        let mut trace = None;
        let opened = reopened(&first, |cx| {
            deal(cx);
            trace = Some(cx.trace.clone());
        });
        let refusal = opened
            .err()
            .unwrap_or_else(|| panic!("lost at {name}: the device opened"));
        assert!(
            refusal.contains("Vulkan device lost as it opened (ERROR_DEVICE_LOST)"),
            "{refusal}"
        );
        let trace = trace.unwrap();
        let trace = trace.borrow();
        assert_eq!(trace.created, trace.destroyed, "lost at {name}");
    }
    assert_clean(first, "lost as it opened");
}

/// A device lost in a kept thread's warming call is lost by the one path for loss, once,
/// though two threads met it and no command of a frame did: the loss is reported at the next
/// poll, the threads are joined, a frame is refused with the recovery, and the generation
/// recovery opens warms anew and launches.
#[test]
fn a_device_lost_in_a_kept_thread_s_warming_call_is_reported_once() {
    let mut d = open(None);
    // The asking thread's warming call was the first; the third and sixth are kept threads'.
    for nth in [3, 6] {
        d.cx.deal_warming(nth, vk::Result::ERROR_DEVICE_LOST);
    }
    register_run(&mut d);
    let deadline = Instant::now() + Duration::from_secs(60);
    while d.cx.warming_calls() < 1 + kept::MOST as u64 {
        assert!(Instant::now() < deadline, "the kept threads did not warm");
        std::thread::yield_now();
    }
    let replies: Vec<_> = d
        .poll()
        .into_iter()
        .map(|r| (r.submission, r.body))
        .collect();
    let lost = (SubmissionId(0), ReplyBody::DeviceLost { generation: 1 });
    assert_eq!(replies, [lost]);
    assert!(d.is_lost() && d.cx.native_loss.get());
    assert_eq!(d.cx.trace.borrow().losses_observed, 1);
    assert!(d.poll().is_empty());
    assert_eq!(
        (threads(&d), d.launch.kept.tally().read()),
        ((7, 0), [7; 3])
    );

    let (wgsl, shader) = draw_state_shader();
    let frame = rewrite(&draw_states::launch(3), &[(wgsl, shader)]);
    d.submit(SubmissionId(1), &frame);
    let replies = d.poll();
    assert!(
        matches!(&replies[..], [Reply { body: ReplyBody::Refused(r), .. }]
            if r.reason.contains("fix: recover and rebuild")),
        "{replies:?}"
    );
    assert_eq!(d.cx.trace.borrow().losses_observed, 1);
    d.recover_device().unwrap();
    let empty = Frame {
        commands: vec![],
        bytes: vec![],
    };
    let replies = replay(&mut d, SubmissionId(2), &empty);
    assert!(
        matches!(
            &replies[..],
            [Reply {
                generation: 2,
                body: ReplyBody::Committed,
                ..
            }]
        ),
        "{replies:?}"
    );
    assert_eq!(threads(&d), (7, 7));
    assert_eq!(
        dropped(d, "recovered from a warming loss"),
        ([7; 3], [0, 0])
    );
}

/// Any failure of warming but a loss leaves the device whole and its threads cold. Under the
/// render-pass profile, a device refused the render pass its warming pipeline needs has
/// nothing to warm from, and a device whose every warming call is refused has warmed no
/// thread. Each still makes its seven threads, launches the frame a warmed device launches,
/// pixel for pixel, and is not lost.
#[test]
fn a_warming_pipeline_refused_under_a_restricted_profile_leaves_the_device_whole_and_its_threads_cold()
 {
    const REFUSED: vk::Result = vk::Result::ERROR_FEATURE_NOT_PRESENT;
    crate::model::select(Some(crate::model::Model::RenderPass1));
    let first = open(None);
    assert_eq!(first.profile().rendering, Path::Legacy);
    let pass: Deal =
        |cx| cx.trace.borrow_mut().faults = vec![(crate::ffi::Point::RenderPass, REFUSED, 1)];
    let call: Deal = |cx| (1..=8).for_each(|nth| cx.deal_warming(nth, REFUSED));
    let (wgsl, shader) = draw_state_shader();
    let frame = rewrite(&draw_states::launch(12), &[(wgsl, shader)]);
    let image = |replies: &[Reply]| {
        let read = replies.iter().find_map(|r| match &r.body {
            ReplyBody::Readback { bytes, .. } => Some(bytes.clone()),
            _ => None,
        });
        read.expect("the frame reads its target back")
    };
    let mut warmed = reopened(&first, |_| {}).unwrap();
    register_run(&mut warmed);
    let expected = image(&replay(&mut warmed, SubmissionId(1), &frame));
    let cases = [
        ("its render pass", pass, false, 0),
        ("its native call", call, true, 8),
    ];
    for (name, deal, kit, attempts) in cases {
        let mut d = reopened(&first, deal).unwrap_or_else(|e| panic!("refused {name}: {e}"));
        assert_eq!(d.launch.kit.is_some(), kit, "refused {name}");
        register_run(&mut d);
        assert_eq!(threads(&d), (7, 7));
        assert_eq!(image(&replay(&mut d, SubmissionId(1), &frame)), expected);
        let deadline = Instant::now() + Duration::from_secs(60);
        while d.cx.warming_calls() < attempts {
            assert!(Instant::now() < deadline, "the kept threads did not start");
            std::thread::yield_now();
        }
        // No thread made a warming pipeline, and each made the product's all the same.
        let calls = d.cx.pipeline_calls();
        assert!(
            calls.len() == 12 && calls.iter().all(|c| !c.warm),
            "{calls:?}"
        );
        assert!(!d.is_lost() && d.cx.trace.borrow().losses_observed == 0);
        assert!(d.poll().is_empty());
        assert_eq!(dropped(d, name), ([7; 3], [0, 0]));
    }
    crate::model::select(None);
    assert_clean(warmed, "warmed under the render-pass profile");
    assert_clean(first, "the render-pass profile");
}

/// Runs a body on a thread of its own, under the test's name, and holds it to end: the
/// deadlock watchdog, outside whatever the body tests. A device that waits without bound for
/// a thread that is held never returns.
fn watched(body: impl FnOnce() + Send + 'static) {
    let (done, ended) = mpsc::channel();
    let name = std::thread::current().name().unwrap().to_owned();
    let run = move || {
        body();
        let _ = done.send(());
    };
    let _body = std::thread::Builder::new().name(name).spawn(run).unwrap();
    let ended = ended.recv_timeout(Duration::from_secs(90));
    ended.expect("the body ended neither whole nor in time");
}

/// Makes the device one kept thread and holds it inside its warming task, which has begun
/// when this returns. Sending on the first channel releases it; it then makes and destroys
/// the warming pipeline on the device it was left, and says so on the second.
fn held_thread(d: &mut VulkanDevice) -> (mpsc::Sender<()>, mpsc::Receiver<()>) {
    let (release, released) = mpsc::channel::<()>();
    let (began, begun) = mpsc::channel();
    let (warmed, warms) = mpsc::channel();
    let warm = d.launch.kit.as_ref().expect("the warming kit");
    let warm = warm.task(&d.cx.compiler());
    let mut task = Some(Box::new(move || {
        began.send(()).unwrap();
        released.recv().unwrap();
        warm();
        warmed.send(()).unwrap();
    }) as kept::Task);
    d.launch.kept.grow(1, || task.take(), || Ok(()));
    begun.recv().unwrap();
    (release, warms)
}

/// A kept thread held inside its task past the closure's bound holds neither a loss nor a
/// drop (LLP 1187 R2). The loss is published while the thread is still held. Recovery
/// cannot close the generation and keeps it for a retry, which succeeds once the thread has
/// returned. A device dropped while its thread is held returns, and gives the generation up
/// whole: its context, and so the native device, outlives it, nothing it owned is destroyed,
/// and the thread, released afterwards, makes and destroys its pipeline on that device.
#[test]
fn a_kept_thread_held_in_its_task_past_the_bound_holds_neither_a_loss_nor_a_drop() {
    watched(|| {
        // Below a run, so the one thread is the held one.
        let (mut d, frame) = launch(None, 3);
        let (release, warmed) = held_thread(&mut d);
        let lost = crate::ffi::Dealt {
            fault: Some(vk::Result::ERROR_DEVICE_LOST),
            ..Default::default()
        };
        d.cx.trace.borrow_mut().pipelines = vec![(2, lost)];
        d.submit(SubmissionId(1), &frame);
        let replies = d.poll();
        let loss = ReplyBody::DeviceLost { generation: 1 };
        assert!(replies.iter().any(|r| r.body == loss), "{replies:?}");
        assert_eq!((d.launch.kept.count(), d.cx.live_pipelines()), (1, 0));
        let refusal = d.recover_device().unwrap_err();
        assert!(
            refusal.contains("could not finish (TIMEOUT); fix: retry recover_device"),
            "{refusal}"
        );
        assert!(d.is_lost() && d.generation() == 1);
        // Nothing was released under the thread: it warms on the device it was left.
        release.send(()).unwrap();
        warmed.recv().unwrap();
        while d.launch.kept.tally().read()[1] < 1 {
            std::thread::yield_now();
        }
        d.recover_device().unwrap();
        assert_eq!((d.generation(), d.launch.kept.count()), (2, 0));
        assert_eq!(dropped(d, "recovered once its thread returned").1, [0, 0]);

        let (mut d, _) = launch(None, 3);
        let (release, warmed) = held_thread(&mut d);
        let (context, trace) = (Rc::downgrade(&d.cx), d.cx.trace.clone());
        let (tally, compiler) = (d.launch.kept.tally(), d.cx.compiler());
        let destroyed = trace.borrow().destroyed;
        drop(d);
        assert!(context.upgrade().is_some(), "the device was released");
        assert_eq!(trace.borrow().destroyed, destroyed);
        assert_eq!(tally.read(), [1, 0, 0]);
        release.send(()).unwrap();
        warmed.recv().unwrap();
        while tally.read()[1] < 1 {
            std::thread::yield_now();
        }
        assert_eq!((tally.read(), compiler.live()), ([1, 1, 0], [0, 0]));
    });
}

/// What a test's tasks say of themselves: the thread each running one began on, the
/// waiting ones that ran, and whether a waiting one has been dropped, run or unrun.
#[derive(Default)]
struct Said {
    began: Mutex<Vec<std::thread::ThreadId>>,
    ran: AtomicUsize,
    finished: AtomicUsize,
    dropped: (Mutex<bool>, Condvar),
}

/// Says a waiting task was dropped, run or unrun.
struct Dropped(Arc<Said>);

impl Drop for Dropped {
    fn drop(&mut self) {
        *self.0.dropped.0.lock().unwrap() = true;
        self.0.dropped.1.notify_all();
    }
}

/// Leaves the device's threads a task each that is running when this returns, and one more
/// that waits behind them. A running task ends only once the waiting one has been dropped:
/// it then makes and destroys a pipeline on the device, and counts itself finished. The
/// waiting one counts itself if it is ever run.
fn left_running_and_waiting(d: &mut VulkanDevice) -> Arc<Said> {
    let said = Arc::new(Said::default());
    let (began, begun) = mpsc::channel();
    let compiler = d.cx.compiler();
    let kit = d.launch.kit.as_ref().expect("the warming kit");
    let threads = d.launch.kept.count();
    let mut tasks: Vec<kept::Task> = Vec::new();
    for _ in 0..threads {
        let (said, began, make) = (said.clone(), began.clone(), kit.task(&compiler));
        tasks.push(Box::new(move || {
            said.began.lock().unwrap().push(std::thread::current().id());
            began.send(()).unwrap();
            let mut dropped = said.dropped.0.lock().unwrap();
            while !*dropped {
                dropped = said.dropped.1.wait(dropped).unwrap();
            }
            drop(dropped);
            make();
            said.finished.fetch_add(1, Ordering::AcqRel);
        }));
    }
    let waiting = (said.clone(), Dropped(said.clone()));
    tasks.push(Box::new(move || {
        waiting.0.ran.fetch_add(1, Ordering::AcqRel);
        drop(waiting.1);
    }));
    d.launch.kept.leave(tasks);
    (0..threads).for_each(|_| begun.recv().unwrap());
    said
}

/// What the tasks said: the threads the running ones began on, how many finished, and how
/// many times the waiting one ran.
fn said(said: &Said) -> (usize, usize, usize) {
    let began: std::collections::HashSet<_> = said.began.lock().unwrap().iter().copied().collect();
    let count = |count: &AtomicUsize| count.load(Ordering::Acquire);
    (began.len(), count(&said.finished), count(&said.ran))
}

/// A device dropped with a task running on each of its threads and one waiting ends its
/// threads first: the waiting task is dropped unrun, each running task ends, having made and
/// destroyed a pipeline on a device still whole, and each thread is joined, before the
/// device is gone. The driver holds no pipeline of theirs.
#[test]
fn a_device_dropped_with_tasks_waiting_and_running_joins_its_threads_and_leaves_nothing() {
    let (mut d, frame) = run(None, 3);
    replay(&mut d, SubmissionId(1), &frame);
    let left = left_running_and_waiting(&mut d);
    assert_eq!(said(&left), (7, 0, 0));
    assert_eq!(dropped(d, "dropped mid-run"), ([7, 7, 7], [0, 0]));
    assert_eq!(said(&left), (7, 7, 0));
}

/// A lost device keeps no thread. The loss is met by a frame that makes no pipeline, while a
/// task is running on each thread and one waits: as the loss is taken the waiting task is
/// dropped unrun, each running one ends and each thread is joined. The generation that
/// recovery opens warms its own asking thread, makes its own threads, and they serve its
/// first batch.
#[test]
fn a_lost_device_keeps_no_thread_and_its_replacement_warms_anew() {
    let (mut d, frame) = run(None, 3);
    let tally = d.launch.kept.tally();
    let left = left_running_and_waiting(&mut d);
    assert_eq!(said(&left), (7, 0, 0));
    // The frame's first buffer loses the device: no batch of pipelines stands between the
    // tasks left and the loss.
    let lost = vk::Result::ERROR_DEVICE_LOST;
    d.cx.trace.borrow_mut().faults = vec![(crate::ffi::Point::CreateBuffer, lost, 1)];
    d.submit(SubmissionId(1), &frame);
    let replies = d.poll();
    let loss = ReplyBody::DeviceLost { generation: 1 };
    assert!(replies.iter().any(|r| r.body == loss), "{replies:?}");
    assert_eq!((threads(&d), tally.read()), ((7, 0), [7, 7, 7]));
    assert_eq!((said(&left), d.cx.live_pipelines()), ((7, 7, 0), 0));

    d.recover_device().unwrap();
    let here = std::thread::current().id();
    let warmed = d.cx.pipeline_calls();
    assert!(
        warmed.iter().all(|call| call.warm) && warmed.iter().any(|call| call.thread == here),
        "{warmed:?}"
    );
    let tally = d.launch.kept.tally();
    assert_eq!((threads(&d), tally.read()), ((7, 7), [7, 0, 0]));
    // The recovered device's threads are given its first batch's two other pipelines.
    let (wgsl, shader) = draw_state_shader();
    let again = rewrite(&draw_states::launch_in(2, 3), &[(wgsl, shader)]);
    replay(&mut d, SubmissionId(2), &again);
    let given = tally.given.load(Ordering::Acquire);
    assert_eq!((given, d.cx.live_pipelines()), (2, 3));
    assert_eq!(dropped(d, "recovered"), ([7, 7, 7], [0, 0]));
}
