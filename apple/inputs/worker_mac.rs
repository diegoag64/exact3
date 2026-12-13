//! AppKit projections and queued input for the Apple engine owner (LLP 1252 §8).
use super::*;
use exact_apple_session::identifiers;

// The caller transfers an unmeasured context with immutable font descriptors.
// Only the engine thread may create or access the lazy measurement caches.
struct MacFontSeed(ContextStyledMeasure);

// SAFETY: The entry point requires a unique transferable seed. Its drop callback
// also handles a rejected plan or a worker that never started.
unsafe impl Send for MacFontSeed {}

impl MacFontSeed {
    fn into_platform(self) -> Box<dyn StyledPlatform> {
        Box::new(self.0)
    }
}

/// # Safety
/// Supply readable plan bytes and transfer one retained, thread-safe font seed.
/// The callbacks must measure on the owner thread and release the seed exactly once.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_create_mac_fonts(
    bytes: *const u8,
    len: usize,
    id: u64,
    width: f32,
    height: f32,
    font: f32,
    ctx: *mut c_void,
    drop_fn: WorkerCtxDrop,
    measure: WorkerStyledMeasure,
    links: *mut c_void,
) -> *mut c_void {
    let seed = MacFontSeed(ContextStyledMeasure {
        ctx,
        measure,
        drop_fn,
    });
    start_styled(
        bytes,
        len,
        id,
        Viewport {
            width,
            height,
            font,
        },
        links,
        move || seed.into_platform(),
    )
}

/// # Safety
/// The app is live for this call. Transfer either an unused retained font seed
/// or a worker-only context factory. Its callbacks must match the seed or factory.
#[cfg(all(exact_host_appkit, exact_core_product))]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_create_mac_window(
    app: *mut c_void,
    id: u64,
    primary: bool,
    rooted: bool,
    width: f32,
    height: f32,
    font: f32,
    ctx: *mut c_void,
    create: Option<WorkerCtxCreate>,
    drop_fn: WorkerCtxDrop,
    measure: WorkerStyledMeasure,
) -> *mut c_void {
    let seed = MacFontSeed(ContextStyledMeasure {
        ctx,
        measure,
        drop_fn,
    });
    let Some(app) = exact_apple_session::retain_app(app) else {
        return ptr::null_mut();
    };
    let session = WorkerSession::start(
        move |mailbox| {
            let platform = match create {
                Some(factory) => Box::new(ContextStyledMeasure {
                    ctx: factory(),
                    measure,
                    drop_fn,
                }) as Box<dyn StyledPlatform>,
                None => seed.into_platform(),
            };
            exact_apple_session::styled_window(
                app,
                id,
                primary,
                rooted,
                Viewport {
                    width,
                    height,
                    font,
                },
                platform,
                move || mailbox.request_revision(),
            )
        },
        false,
        f64::from(height).max(200.0),
    );
    Box::into_raw(Box::new(session)).cast()
}

#[cfg(all(exact_host_appkit, exact_core_product))]
#[derive(Default)]
struct WindowIntents {
    pending: VecDeque<WindowIntent>,
    output: exact_apple_session::WindowIo,
}

#[cfg(all(exact_host_appkit, exact_core_product))]
impl WorkerCore {
    pub(super) fn publish_window_intents(&mut self) -> bool {
        let pending = self.loaded.engine.take_window_intents();
        if pending.is_empty() {
            return false;
        }
        let mut meta = self.meta.0.lock().unwrap();
        let queue = &mut meta.appkit.windows.get_or_insert_default().pending;
        let first = queue.is_empty();
        queue.extend(pending);
        first
    }
}

/// # Safety
/// Main owns the session and writable out parameters. Only main replaces the
/// output strings. Their storage remains valid until the next take or teardown.
#[cfg(all(exact_host_appkit, exact_core_product))]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_take_window_intent(
    raw: *mut c_void,
    url: *mut *const u8,
    url_len: *mut usize,
    target: *mut *const u8,
    target_len: *mut usize,
    flag: *mut bool,
    epoch: *mut u64,
) -> u32 {
    let session = &*raw.cast::<WorkerSession>();
    let mut meta = session.meta.0.lock().unwrap();
    let Some(windows) = meta.appkit.windows.as_mut() else {
        return 0;
    };
    exact_apple_session::write_window_intent_out(
        &mut windows.output,
        windows.pending.pop_front(),
        url,
        url_len,
        target,
        target_len,
        flag,
        epoch,
    )
}

#[cfg(exact_host_appkit)]
pub(super) fn apply_window(
    core: &mut WorkerCore,
    event: exact_engine_worker::WindowEvent,
) -> Verdict {
    use exact_engine_worker::WindowEvent;
    core.new_input();
    match event {
        #[cfg(exact_native)]
        WindowEvent::ResizeWithInsets(viewport, insets) => {
            core.apply_pending_fixtures();
            core.advance_loader_clock();
            let result = core.loaded.engine.resize_with_insets(viewport, insets);
            let now = core.loaded.now();
            core.loaded.settle(now);
            core.refresh_meta();
            result
        }
        WindowEvent::Focus(focused) if exact_apple_session::PAGE_LINKED => {
            match core.loaded.engine.set_window_focus(focused) {
                Verdict::Accepted => core.run(),
                other => other,
            }
        }
        #[cfg(exact_native)]
        WindowEvent::PresentedDialogs(open) => {
            core.loaded.engine.set_presented_dialogs(&open);
            Verdict::Accepted
        }
        _ => Verdict::AppRefused,
    }
}

/// # Safety
/// The caller owns this live worker session on the main thread.
#[cfg(exact_host_appkit)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_window_focus(raw: *mut c_void, focused: bool) -> i32 {
    let session = &mut *raw.cast::<WorkerSession>();
    let Some(worker) = &session.worker else {
        return 0;
    };
    match worker.set_window_focus(focused) {
        Ok(_) => 1,
        Err(Verdict::QueueFull) => -1,
        Err(error) => {
            session.error = format!("window focus refused ({error:?})");
            0
        }
    }
}

#[cfg(exact_native)]
pub(super) enum WindowUpdate {
    Dialog(DialogCommand),
    Host((u32, u32)),
    Decision(exact_scene::NativeDecision),
    Menu(u64),
}

#[cfg(all(exact_native, exact_host_appkit))]
#[derive(Default)]
pub(super) struct WindowRequests {
    last_close: u64,
    aiming: Option<u64>,
    menu: Option<u64>,
    in_flight: bool,
}

#[cfg(all(exact_native, exact_host_appkit))]
impl WorkerCore {
    pub(super) fn post_window_input(&mut self, event: Event) -> Verdict {
        let request = match &event {
            Event::Shown { input, .. } => match **input {
                Event::Native {
                    kind: exact_scene::NativeEvent::Contextmenu,
                    request,
                    ..
                } if request != 0 => Some(request),
                _ => None,
            },
            _ => None,
        };
        let verdict = self.post(event);
        if verdict == Verdict::Queued {
            self.requests.aiming = request;
        }
        verdict
    }

    pub(super) fn acknowledge_window(&mut self, ack: Acknowledgement) -> Verdict {
        let commands = match self.loaded.engine.acknowledge_dialogs(ack) {
            Ok(commands) => commands,
            Err(verdict) => return verdict,
        };
        self.requests.in_flight = false;
        let host = self.loaded.engine.take_acknowledged_host_commands(ack);
        if !commands.is_empty() || !host.is_empty() {
            let dialogs = commands.into_iter().map(WindowUpdate::Dialog);
            let effects = host.into_iter().map(exact_apple_session::host_command_wire);
            self.publish_updates(dialogs.chain(effects.map(WindowUpdate::Host)));
        }
        Verdict::Accepted
    }

    // A take with no revision can mean an older frame still awaits acknowledgement.
    // Release the latest menu only once all visual changes have reached AppKit.
    pub(super) fn finish_window_projection(&mut self, has_frame: bool) {
        if has_frame {
            self.requests.in_flight = true;
            return;
        }
        if self.requests.in_flight {
            return;
        }
        let host = self.loaded.engine.take_host_commands();
        if !host.is_empty() {
            let effects = host.into_iter().map(exact_apple_session::host_command_wire);
            self.publish_updates(effects.map(WindowUpdate::Host));
        }
        if let Some(request) = self.requests.menu.take() {
            self.publish_updates([WindowUpdate::Menu(request)]);
        }
    }

    pub(super) fn finish_window_input(&mut self, verdict: Verdict) {
        if let Some(request) = self.requests.aiming.take() {
            self.requests.menu = (verdict == Verdict::Accepted).then_some(request);
        }
        let decision = self.loaded.engine.native_decision();
        if decision.request > self.requests.last_close {
            self.requests.last_close = decision.request;
            self.publish_updates([WindowUpdate::Decision(decision)]);
        }
    }

    // Neither a successful acknowledgement nor a cancel decision needs a new frame.
    fn publish_updates(&self, updates: impl IntoIterator<Item = WindowUpdate>) {
        let wake = {
            let mut meta = self.meta.0.lock().unwrap();
            let empty = meta.appkit.updates.is_empty();
            meta.appkit.updates.extend(updates);
            if !empty {
                return;
            }
            meta.wake.clone()
        };
        if let Some(wake) = wake {
            wake.call();
        }
    }
}

/// # Safety
/// Main owns the worker session. The receiver only copies updates during the call.
/// Kind zero carries a dialog command (request zero) or a close decision.
/// Kinds 1 to 3 are host commands. Kind 4 releases a context menu request.
#[cfg(exact_native)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_take_window_updates(
    raw: *mut c_void,
    ctx: *mut c_void,
    receive: extern "C" fn(*mut c_void, u32, u32, bool, u64, u32),
) {
    let session = &*raw.cast::<WorkerSession>();
    let updates = std::mem::take(&mut session.meta.0.lock().unwrap().appkit.updates);
    for update in updates {
        match update {
            WindowUpdate::Host((kind, arg)) => receive(ctx, kind, arg, false, 0, 0),
            WindowUpdate::Menu(request) => receive(ctx, 4, 0, false, request, 0),
            WindowUpdate::Dialog(c) => {
                receive(ctx, 0, c.target, c.action == DialogAction::ShowModal, 0, 0)
            }
            WindowUpdate::Decision(d) => {
                receive(ctx, 0, d.node, d.allowed != 0, d.request, d.generation)
            }
        }
    }
}

/// # Safety
/// The session is live. A nonempty stack supplies count readable node IDs.
#[cfg(exact_native)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_set_presented_dialogs(
    raw: *mut c_void,
    nodes: *const u32,
    count: usize,
) -> i32 {
    let session = &mut *raw.cast::<WorkerSession>();
    let Some(worker) = &session.worker else {
        return 0;
    };
    let open = if count == 0 {
        Vec::new()
    } else {
        slice::from_raw_parts(nodes, count).to_vec()
    };
    match worker.set_presented_dialogs(open) {
        Ok(_) => 1,
        Err(Verdict::QueueFull) => -1,
        Err(error) => {
            session.error = format!("dialog stack refused ({error:?})");
            0
        }
    }
}

#[cfg(exact_mac_reader)]
pub(super) use reader::ReaderSize;
#[cfg(exact_mac_reader)]
use reader::Readers;
#[cfg(exact_mac_reader)]
mod reader {
    use super::*;

    #[derive(Clone)]
    struct Document {
        since: u64,
        generation: u32,
        number: u32,
        source: Arc<str>,
    }

    #[derive(Default)]
    pub(super) struct Readers {
        session: u64,
        revision: u64,
        documents: BTreeMap<u32, Document>,
    }

    impl Readers {
        pub(super) fn project(engine: &CoreEngine, previous: Option<&Frame>, r: &Revision) -> Self {
            let mut next = Self {
                session: r.header.session,
                revision: r.header.revision,
                ..Self::default()
            };
            let previous = previous.filter(|f| f.readers.session == next.session);
            if let Some(last) = previous.filter(|_| r.header.whole == 0) {
                next.documents.clone_from(&last.readers.documents);
            }
            if !next.documents.is_empty() {
                for removed in &r.removals {
                    if removed.table == exact_scene::Table::Node as u32
                        || removed.table == exact_scene::Table::WebViewSource as u32
                    {
                        next.documents.remove(&(removed.key as u32));
                    }
                }
                for node in &r.nodes {
                    if next
                        .documents
                        .get(&node.node)
                        .is_some_and(|d| d.generation != node.generation)
                    {
                        next.update(engine, previous, node.node);
                    }
                }
            }
            for row in &r.webview_sources {
                next.update(engine, previous, row.node);
            }
            next
        }

        fn update(&mut self, engine: &CoreEngine, previous: Option<&Frame>, node: u32) {
            if let Some((target, number, source)) = engine.webview_grant(node) {
                let since = previous
                    .and_then(|frame| frame.readers.documents.get(&node))
                    .filter(|doc| {
                        doc.generation == target.generation
                            && doc.number == number
                            && doc.source == source
                    })
                    .map_or(self.revision, |doc| doc.since);
                self.documents.insert(
                    node,
                    Document {
                        since,
                        generation: target.generation,
                        number,
                        source,
                    },
                );
            } else {
                self.documents.remove(&node);
            }
        }

        fn lookup(&self, session: u64, target: Target) -> Option<&Document> {
            let doc = self.documents.get(&target.node)?;
            (session == self.session
                && target.revision >= doc.since
                && target.revision <= self.revision
                && target.generation == doc.generation)
                .then_some(doc)
        }
    }

    pub(crate) struct ReaderSize {
        session: u64,
        target: Target,
        document: Document,
        width: f32,
        height: f32,
    }

    impl ReaderSize {
        pub(crate) fn apply(self, engine: &mut CoreEngine) -> Verdict {
            if engine.webview_size_for_source(
                self.session,
                self.target,
                self.document.number,
                &self.document.source,
                self.width,
                self.height,
            ) {
                Verdict::Accepted
            } else {
                Verdict::Dropped
            }
        }
    }

    /// # Safety
    /// Main owns the live worker session and target is readable.
    #[no_mangle]
    pub unsafe extern "C" fn exact_worker_webview_policy(
        raw: *mut c_void,
        session: u64,
        target: *const Target,
    ) -> u32 {
        let worker = &*raw.cast::<WorkerSession>();
        let meta = worker.meta.0.lock().unwrap();
        meta.appkit
            .visible
            .as_ref()
            .and_then(|frame| frame.readers.lookup(session, *target))
            .map_or(0, |doc| doc.number)
    }

    /// # Safety
    /// The session and target are live. A full queue leaves the observation with the caller.
    #[no_mangle]
    pub unsafe extern "C" fn exact_worker_webview_sizes(
        raw: *mut c_void,
        session: u64,
        target: *const Target,
        document: u32,
        width: f32,
        height: f32,
    ) -> i32 {
        let worker = &*raw.cast::<WorkerSession>();
        let target = *target;
        let current = worker
            .meta
            .0
            .lock()
            .unwrap()
            .appkit
            .visible
            .as_ref()
            .and_then(|frame| frame.readers.lookup(session, target))
            .cloned();
        let Some(document) = current.filter(|doc| doc.number == document) else {
            return 0;
        };
        let size = ReaderSize {
            session,
            target,
            document,
            width,
            height,
        };
        match worker.queue_signal(WorkerSignal::ReaderSize(size)) {
            Ok(_) => 1,
            Err(Verdict::QueueFull) => -1,
            Err(_) => 0,
        }
    }
}

// Refusing a delta requests a full replacement. Reissuing the same rejected
// whole frame would wake AppKit forever. New input can make it presentable.
pub(super) enum Recovery {
    Ready,
    Whole,
    Waiting,
}

impl Recovery {
    pub(super) fn resume(&mut self) {
        *self = Self::Ready;
    }

    pub(super) fn refused(&mut self, verdict: Verdict) {
        if matches!(self, Self::Whole) && verdict == Verdict::Accepted {
            *self = Self::Waiting;
        }
    }
}

#[derive(Default)]
pub(super) struct Projection {
    #[cfg(all(exact_host_appkit, exact_core_product))]
    windows: Option<Box<WindowIntents>>,
    pub(super) pending: Option<Arc<Frame>>,
    pub(super) visible: Option<Arc<Frame>>,
    #[cfg(exact_native)]
    bound: Option<fn(exact_scene::NativeEvent, usize) -> Result<(), &'static str>>,
    #[cfg(exact_native)]
    pub(super) updates: Vec<WindowUpdate>,
    #[cfg(exact_mac_calls)]
    calls: Vec<Call<<CoreEngine as Engine>::Capability>>,
}

#[derive(Default)]
pub(super) struct Frame {
    pub(super) quiet: BTreeMap<u32, (f64, f64)>,
    #[cfg(exact_native)]
    revision: u64,
    #[cfg(exact_native)]
    cover: bool,
    #[cfg(exact_native)]
    clearance: Vec<(u32, ScrollClearance)>,
    pub(super) shown: Option<ShownIdentity>,
    #[cfg(exact_mac_reader)]
    readers: Readers,
    stamp: Option<(u64, u64)>,
    rows: Vec<(u32, u32, Box<str>)>,
}

impl Projection {
    pub(super) fn take(&mut self) {
        self.visible = self.pending.take();
    }
}

impl WorkerCore {
    // The one-in-flight rule keeps this table pinned until the presenter
    // finishes applying and acknowledges or refuses the revision.
    pub(super) fn prepare_frame(&mut self, revision: &Revision) {
        self.recovery = if revision.header.whole != 0 {
            Recovery::Whole
        } else {
            Recovery::Ready
        };
        let mut names = Frame {
            shown: Some(self.loaded.engine.shown_identity()),
            quiet: self.quiet_intervals(),
            #[cfg(exact_native)]
            revision: revision.header.revision,
            #[cfg(exact_native)]
            cover: self.loaded.engine.viewport_cover(),
            #[cfg(exact_native)]
            clearance: self.loaded.engine.navigation_scroll_clearances(),
            ..Frame::default()
        };
        #[cfg(exact_mac_reader)]
        {
            let visible = self.meta.0.lock().unwrap().appkit.visible.clone();
            names.readers = Readers::project(&self.loaded.engine, visible.as_deref(), revision);
        }
        names.stamp = self.loaded.engine.test_identifiers(None, |slot, id, text| {
            names.rows.push((slot, id, text.into()))
        });
        self.meta.0.lock().unwrap().appkit.pending = Some(Arc::new(names));
    }

    #[cfg(exact_mac_calls)]
    pub(super) fn publish_calls(&mut self) {
        let calls = self.loaded.engine.take_calls();
        if calls.is_empty() {
            return;
        }
        // A request may have no accompanying visual revision.
        let wake = {
            let mut meta = self.meta.0.lock().unwrap();
            meta.appkit.calls.extend(calls);
            meta.wake.clone()
        };
        if let Some(wake) = wake {
            wake.call();
        }
    }
}

/// # Safety
/// Main owns the worker handle and cursor. The callback borrows its bytes during the call.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_identifiers(
    raw: *mut c_void,
    cursor: *mut identifiers::Cursor,
    ctx: *mut c_void,
    receive: identifiers::Receive,
) -> *mut identifiers::Cursor {
    let s = &*raw.cast::<WorkerSession>();
    let Some(names) = s.meta.0.lock().unwrap().appkit.visible.clone() else {
        return cursor;
    };
    identifiers::read_test_identifiers(
        |since, visit| {
            if since == names.stamp {
                return None;
            }
            for (slot, id, name) in &names.rows {
                visit(*slot, *id, name)
            }
            names.stamp
        },
        cursor,
        ctx,
        receive,
    )
}

/// # Safety
/// The session and application worker are live and belong to this window.
#[cfg(exact_mac_calls)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_mac_calls_pump(
    raw: *mut c_void,
    session: *mut c_void,
) -> bool {
    let s = &mut *session.cast::<WorkerSession>();
    let Some(worker) = &s.worker else {
        return false;
    };
    let result = exact_apple_session::mac_calls::exchange_worker_calls(raw, |answers| {
        for (cap, reply) in answers {
            let info = CoreEngine::info(&cap);
            let token = WorkerCapability {
                ticket: info.ticket,
                info,
                app_call: Some(cap),
            };
            s.pending_replies.push_back((token, reply));
        }
        if !s.pending_replies.is_empty() {
            worker
                .deliver_pending(&mut s.pending_replies)
                .map_err(|e| format!("app reply refused: {e:?}"))?;
        }
        Ok(std::mem::take(&mut s.meta.0.lock().unwrap().appkit.calls))
    });
    if let Err(error) = result {
        s.error = error;
        return false;
    }
    true
}

#[cfg(exact_native)]
pub(super) fn install_inputs(
    mut engine: CoreEngine,
    meta: &Arc<(Mutex<PublishedMeta>, Condvar)>,
) -> Result<CoreEngine, String> {
    engine.select_dialog_commands()?;
    engine.install_key_receiver();
    engine.install_hover_receiver();
    engine.install_field_policy();
    engine.install_field_submit();
    meta.0.lock().unwrap().appkit.bound = engine.key_payload_bound();
    Ok(engine)
}

/// # Safety
/// The session and shown target are live. The value is readable and queued is writable.
#[cfg(exact_native)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_native(
    raw: *mut c_void,
    target: *const Target,
    identity: *const ShownIdentity,
    kind: u32,
    request: u64,
    value: *const u8,
    len: usize,
    queued: *mut bool,
) -> bool {
    let s = &mut *raw.cast::<WorkerSession>();
    *queued = false;
    let bound = s.meta.0.lock().unwrap().appkit.bound;
    match exact_apple_session::captured_session::native_input(
        *target, kind, request, value, len, bound,
    ) {
        Ok(input) => s.queue_input(*target, *identity, input, queued),
        Err(error) => {
            s.error = error;
            false
        }
    }
}

/// # Safety
/// The caller holds the live session and shown target. queued is writable.
#[cfg(exact_native)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_submit(
    raw: *mut c_void,
    target: *const Target,
    identity: *const ShownIdentity,
    queued: *mut bool,
) -> bool {
    let s = &mut *raw.cast::<WorkerSession>();
    s.queue_input(
        *target,
        *identity,
        Event::Submit { target: *target },
        queued,
    )
}

/// # Safety
/// The caller owns this live worker session on the main thread.
#[cfg(exact_native)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_resize_with_insets(
    raw: *mut c_void,
    width: f32,
    height: f32,
    font: f32,
    insets: SafeAreaInsets,
) -> i32 {
    let session = &mut *raw.cast::<WorkerSession>();
    let Some(worker) = &session.worker else {
        return -1;
    };
    match worker.resize_with_insets(
        Viewport {
            width,
            height,
            font,
        },
        insets,
    ) {
        Ok(_) => {
            session.viewport_height = f64::from(height).max(200.);
            1
        }
        Err(Verdict::QueueFull) => -2,
        Err(error) => {
            session.error = format!("viewport update refused ({error:?})");
            -1
        }
    }
}

/// # Safety
/// The caller owns this live worker session on the main thread.
#[cfg(exact_native)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_viewport_cover(raw: *mut c_void) -> bool {
    let session = &*raw.cast::<WorkerSession>();
    let meta = session.meta.0.lock().unwrap();
    meta.appkit
        .visible
        .as_ref()
        .is_some_and(|frame| frame.cover)
}

/// # Safety
/// The session is live and out is writable for one clearance result.
#[cfg(exact_native)]
#[no_mangle]
pub unsafe extern "C" fn exact_worker_scroll_clearance(
    raw: *mut c_void,
    revision: u64,
    node: u32,
    out: *mut ScrollClearance,
) -> bool {
    let session = &*raw.cast::<WorkerSession>();
    let meta = session.meta.0.lock().unwrap();
    let Some(frame) = meta
        .appkit
        .visible
        .as_ref()
        .filter(|f| f.revision == revision)
    else {
        return false;
    };
    let Some((_, value)) = frame.clearance.iter().find(|(id, _)| *id == node) else {
        return false;
    };
    *out = *value;
    true
}
