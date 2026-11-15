//! Off-thread work, and the completion queue the engine drains.
//!
//! This is the Rust half of LLP 0058 OQ1 — how a Rust future completing off
//! the JavaScript thread resolves into the engine's job queue without
//! reordering relative to JavaScript-enqueued jobs.
//!
//! The shape, which is the part that matters:
//!
//! 1. A delegating op returns a promise immediately and does no work on the
//!    JavaScript thread.
//! 2. The work happens on some other thread. It never touches the engine —
//!    `jsi` values are not `Send`, and nothing here is allowed to hold one.
//! 3. Completions land in this queue, which is the only thing crossing threads.
//! 4. The embedder pumps on the JavaScript thread: take completions, resolve
//!    their promises, then drain microtasks.
//!
//! Step 4 is where the ordering guarantee lives, and it is stated in
//! `Pump::CONTRACT` rather than left implicit.
//!
//! @ref LLP 0058 — the job queue this interleaves with
//! @ref LLP 0059.000 — delegating ops are async, without exception

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, Weak};

use crate::{
    boundary::{HostError, HostValue},
    host,
};

include!("task/queue.rs");

/// Everything one runtime owns on the Rust side.
///
/// Per-runtime for the reason C5 exists, and it holds the response registry as
/// well as the completion queue: a `Response` cannot cross the boundary as a
/// value, because §1.1 forbids serializing at the boundary and a `Response` is
/// a status, a header list, and a body. It crosses as a **handle** — the other
/// half of "primitives and handles" — and these are the objects the handle
/// refers to.
pub struct RuntimeState {
    pub queue: CompletionQueue,
    #[cfg(all(
        feature = "intl",
        any(target_os = "linux", ibex2_android_intl, windows)
    ))]
    pub(crate) intl: crate::stdlib::intl::Registry,
    #[cfg(all(
        feature = "intl",
        any(target_os = "linux", ibex2_android_intl, windows)
    ))]
    pub(crate) intl_datetime: crate::stdlib::intl_datetime::Registry,
    pub(crate) sqlite: crate::sqlite_abi::Registry,
    /// The advisory locks this runtime's code holds, by handle (exact2 LLP
    /// 1133.007 D6a): only this runtime's `unlock` releases one, and its
    /// shutdown releases them all.
    pub(crate) file_locks: Mutex<(u64, HashMap<u64, std::fs::File>)>,
    app_directories: std::sync::OnceLock<crate::stdlib::app_fs::AppDirectories>,
    responses: Mutex<std::collections::HashMap<u64, Arc<StoredResponse>>>,
    controls: Mutex<std::collections::HashMap<u64, crate::stdlib::abort::AbortController>>,
    subscriptions: Mutex<HashMap<u64, Arc<EventSubscriptionState>>>,
    websockets: Mutex<HashMap<u64, StoredWebSocket>>,
    shutdown: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    shutdown_transition_hook: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// References held by workers keep storage alive but do not keep the
    /// runtime open. Only Contexts and owning engine handles increment this.
    owners: std::sync::atomic::AtomicUsize,
    /// Header lists JavaScript holds by handle, for the same reason responses
    /// are: a header list is not a primitive and §1.1 forbids serializing.
    headers: Mutex<std::collections::HashMap<u64, crate::stdlib::fetch::Headers>>,
    /// Secret keys held by JavaScript `CryptoKey` objects. Material stays in
    /// Rust and leaves only through an allowed `exportKey` operation.
    crypto_keys: Mutex<std::collections::HashMap<u64, crate::stdlib::subtle::CryptoKey>>,
    /// The timer wheel (LLP 0059.000 §3.2). Rust owns *when*; the engine keeps
    /// the closures and owns *what*.
    timers: Mutex<crate::stdlib::timers::Timers>,
    /// The runtime's monotonic origin, so `now()` is milliseconds since boot —
    /// the same base `performance.now` will read (§2).
    started: std::time::Instant,
    /// Where time comes from (LLP 0071 D3): `Instant` since `started`, or the
    /// caller's clock. The first read fixes it, so `set_clock` is refused once
    /// anything has read time and no deadline is computed in two domains.
    clock: std::sync::OnceLock<ClockSource>,
    /// The largest accepted sample, in integer microseconds: time never runs
    /// backward, and a rejected reading repeats it.
    clock_micros: std::sync::atomic::AtomicU64,
    /// True while a drive cycle is running, so a nested request records a
    /// wakeup instead of starting a second host task.
    driving: std::sync::atomic::AtomicBool,
    /// Work started on another thread and not yet delivered.
    ///
    /// Without this, "is the loop idle?" is answered by looking at the
    /// completion queue — which is empty both when there is nothing to do and
    /// when everything is still in flight. A program whose last act is a fetch
    /// would exit before its response arrived.
    in_flight: std::sync::atomic::AtomicUsize,
    next_handle: std::sync::atomic::AtomicU64,
    /// The exact transport and stores selected by the host endowment. Keeping
    /// the complete value here makes later binding families use those same
    /// components instead of reconstructing platform defaults.
    endowment: host::Bindings,
    /// An owning engine keeps its own queue and adopts the host-selected
    /// mechanisms exactly once. OnceLock makes the borrowed reference returned
    /// by transport() stable for the runtime's lifetime.
    documents: std::sync::OnceLock<Arc<crate::stdlib::fs::Documents>>,
    image_service: std::sync::OnceLock<crate::stdlib::fs_image::ImageService>,
    image_work: std::sync::OnceLock<crate::stdlib::fs_image::ImageWork>,
    image_tasks: Mutex<HashMap<u64, crate::stdlib::fs_image::WorkHandle>>,
    storage_limits: std::sync::OnceLock<crate::stdlib::fs::ResultLimits>,
    adopted_endowment: std::sync::OnceLock<host::Bindings>,
}

struct StoredResponse {
    response: Mutex<crate::stdlib::fetch::StreamingResponse>,
    control: crate::stdlib::abort::AbortController,
    control_handle: Option<u64>,
}

struct StoredWebSocket {
    connection: crate::stdlib::websocket::Connection,
    _subscription: crate::stdlib::events::Subscription,
    activity: Arc<WebSocketActivity>,
}

const MAX_SUBSCRIPTION_EVENTS: usize = 256;
const MAX_SUBSCRIPTION_BYTES: usize = 32 << 20;

struct EventSubscriptionState {
    quota: Mutex<EventSubscriptionQuota>,
    space: std::sync::Condvar,
}

struct EventSubscriptionQuota {
    live: bool,
    messages: usize,
    bytes: usize,
}

impl EventSubscriptionState {
    fn new() -> Self {
        Self {
            quota: Mutex::new(EventSubscriptionQuota {
                live: true,
                messages: 0,
                bytes: 0,
            }),
            space: std::sync::Condvar::new(),
        }
    }

    fn reserve(&self, bytes: usize) -> bool {
        if bytes > MAX_SUBSCRIPTION_BYTES {
            return false;
        }
        let mut quota = self.quota.lock().expect("event subscription poisoned");
        while quota.live
            && (quota.messages >= MAX_SUBSCRIPTION_EVENTS
                || quota.bytes.saturating_add(bytes) > MAX_SUBSCRIPTION_BYTES)
        {
            quota = self.space.wait(quota).expect("event subscription poisoned");
        }
        if !quota.live {
            return false;
        }
        quota.messages += 1;
        quota.bytes += bytes;
        true
    }

    fn release(&self, bytes: usize) {
        let mut quota = self.quota.lock().expect("event subscription poisoned");
        quota.messages = quota.messages.saturating_sub(1);
        quota.bytes = quota.bytes.saturating_sub(bytes);
        self.space.notify_one();
    }

    fn close(&self) {
        let mut quota = self.quota.lock().expect("event subscription poisoned");
        quota.live = false;
        quota.messages = 0;
        quota.bytes = 0;
        self.space.notify_all();
    }
}

struct WebSocketActivity {
    state: Weak<RuntimeState>,
    finished: std::sync::atomic::AtomicBool,
}

impl WebSocketActivity {
    fn finish(&self) {
        if !self
            .finished
            .swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            if let Some(state) = self.state.upgrade() {
                state.task_finished();
            }
        }
    }
}

impl Drop for StoredWebSocket {
    fn drop(&mut self) {
        self.activity.finish();
    }
}

impl RuntimeState {
    pub fn new(transport: Box<dyn crate::stdlib::fetch::Transport>) -> Self {
        let bindings = host::Host::with_transport(transport).endow(crate::grant::GrantSet::none());
        Self::from_bindings(&bindings)
    }

    pub(crate) fn from_bindings(bindings: &host::Bindings) -> Self {
        let app_directories = std::sync::OnceLock::new();
        if let Some(directories) = bindings.app_directories() {
            app_directories
                .set((*directories).clone())
                .expect("new app-directories cell is empty");
        }
        let state = Self {
            queue: CompletionQueue::new(),
            #[cfg(all(
                feature = "intl",
                any(target_os = "linux", ibex2_android_intl, windows)
            ))]
            intl: crate::stdlib::intl::Registry::new(),
            #[cfg(all(
                feature = "intl",
                any(target_os = "linux", ibex2_android_intl, windows)
            ))]
            intl_datetime: crate::stdlib::intl_datetime::Registry::new(),
            sqlite: crate::sqlite_abi::Registry::default(),
            file_locks: Mutex::new((0, HashMap::new())),
            app_directories,
            responses: Mutex::new(std::collections::HashMap::new()),
            controls: Mutex::new(std::collections::HashMap::new()),
            subscriptions: Mutex::new(HashMap::new()),
            websockets: Mutex::new(HashMap::new()),
            shutdown: std::sync::atomic::AtomicBool::new(false),
            #[cfg(test)]
            shutdown_transition_hook: Mutex::new(None),
            owners: std::sync::atomic::AtomicUsize::new(0),
            headers: Mutex::new(std::collections::HashMap::new()),
            crypto_keys: Mutex::new(std::collections::HashMap::new()),
            timers: Mutex::new(crate::stdlib::timers::Timers::new()),
            started: std::time::Instant::now(),
            clock: std::sync::OnceLock::new(),
            clock_micros: std::sync::atomic::AtomicU64::new(0),
            driving: std::sync::atomic::AtomicBool::new(false),
            in_flight: std::sync::atomic::AtomicUsize::new(0),
            next_handle: std::sync::atomic::AtomicU64::new(1),
            endowment: bindings.clone(),
            documents: std::sync::OnceLock::new(),
            image_service: std::sync::OnceLock::new(),
            image_work: std::sync::OnceLock::new(),
            image_tasks: Mutex::new(HashMap::new()),
            storage_limits: std::sync::OnceLock::new(),
            adopted_endowment: std::sync::OnceLock::new(),
        };
        if let Some(documents) = bindings.documents() {
            let _ = state.documents.set(documents);
        }
        if let Some(service) = bindings.image_service() {
            let _ = state.image_service.set(service);
        }
        if let Some(provider) = bindings.sqlite_provider() {
            state
                .sqlite
                .set_provider(provider)
                .expect("new SQLite registry has no provider");
        }
        state
    }

    pub fn set_app_directories(
        &self,
        directories: crate::stdlib::app_fs::AppDirectories,
    ) -> Result<(), HostError> {
        self.app_directories.set(directories).map_err(|_| {
            HostError::InvalidArgument("App directories are already configured".into())
        })
    }
    pub fn app_directories(&self) -> Option<&crate::stdlib::app_fs::AppDirectories> {
        self.app_directories.get()
    }
    pub fn set_storage_limits(
        &self,
        limits: crate::stdlib::fs::ResultLimits,
    ) -> Result<(), HostError> {
        if !(16..=crate::stdlib::fs::RESULT_BYTES).contains(&limits.bytes) {
            return Err(HostError::InvalidArgument(
                "invalid storage result limits".into(),
            ));
        }
        self.storage_limits
            .set(limits)
            .map_err(|_| HostError::InvalidArgument("storage limits already configured".into()))
    }
    pub fn storage_limits(&self) -> crate::stdlib::fs::ResultLimits {
        *self.storage_limits.get_or_init(|| {
            self.adopted_endowment
                .get()
                .unwrap_or(&self.endowment)
                .storage_limits()
        })
    }
    pub fn set_documents(
        &self,
        documents: Arc<crate::stdlib::fs::Documents>,
    ) -> Result<(), HostError> {
        self.documents
            .set(documents)
            .map_err(|_| HostError::InvalidArgument("Documents already configured".into()))
    }
    pub fn documents(&self) -> Option<&crate::stdlib::fs::Documents> {
        self.documents.get().map(|d| &**d)
    }
    pub fn set_image_codec(
        &self,
        codec: Arc<dyn crate::stdlib::fs_image::ImageCodec>,
        limits: crate::stdlib::fs_image::WorkLimits,
    ) -> Result<(), HostError> {
        if self.image_work.get().is_some() {
            return Err(HostError::InvalidArgument(
                "Image work already began".into(),
            ));
        }
        let service = crate::stdlib::fs_image::ImageService::new(codec, limits)?;
        self.image_service
            .set(service)
            .map_err(|_| HostError::InvalidArgument("Image codec already configured".into()))
    }
    pub fn image_work(&self) -> &crate::stdlib::fs_image::ImageWork {
        self.image_work.get_or_init(|| {
            crate::stdlib::fs_image::ImageWork::new(
                self.image_service
                    .get()
                    .map_or_else(Default::default, |s| s.limits),
            )
        })
    }
    pub(crate) fn prepare_image(
        &self,
        task_id: u64,
        grants: Arc<crate::grant::GrantSet>,
        from: &str,
        to: &str,
        request: crate::stdlib::fs_image::ImageRequest,
    ) -> Result<crate::stdlib::fs_image::ImageJob, HostError> {
        let job = crate::stdlib::fs_image::ImageJob::prepare(
            self.image_work(),
            self.image_service.get(),
            self.app_directories.get().cloned().map(Arc::new),
            grants,
            from,
            to,
            request,
        )?;
        let mut tasks = self.image_tasks.lock().expect("image tasks poisoned");
        if self.is_shutdown() {
            drop(tasks);
            job.handle().cancel();
            job.handle().discard();
            return Err(HostError::Failed("runtime is shut down".into()));
        }
        let old = tasks.insert(task_id, job.handle());
        drop(tasks);
        if let Some(old) = old {
            old.cancel();
            old.discard();
        }
        Ok(job)
    }
    pub(crate) fn end_image_work(&self, task_id: u64) {
        let handle = self
            .image_tasks
            .lock()
            .expect("image tasks poisoned")
            .remove(&task_id);
        if let Some(handle) = handle {
            handle.discard();
        }
    }
    pub fn image_work_handle(&self, task_id: u64) -> Option<crate::stdlib::fs_image::WorkHandle> {
        self.image_tasks
            .lock()
            .expect("image tasks poisoned")
            .get(&task_id)
            .cloned()
    }
    pub fn in_flight(&self) -> usize {
        self.in_flight.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn set_sqlite_provider(
        &self,
        provider: Arc<dyn crate::stdlib::sqlite::Provider>,
    ) -> Result<(), HostError> {
        self.sqlite.set_provider(provider)
    }

    pub fn transport(&self) -> &dyn crate::stdlib::fetch::Transport {
        self.adopted_endowment
            .get()
            .unwrap_or(&self.endowment)
            .fetch
            .transport()
    }

    fn websocket(&self) -> &host::WebSocket {
        &self
            .adopted_endowment
            .get()
            .unwrap_or(&self.endowment)
            .websocket
    }

    /// Start a WebSocket source whose callback identity already belongs to
    /// this runtime. The platform worker publishes compact byte payloads into
    /// the same FIFO as settlements and timers; JSI is touched only by pump.
    // @ref LLP 0057.000 — WebSocket is the first user of L3's subscription FIFO
    pub(crate) fn open_websocket(
        self: &Arc<Self>,
        subscription: u64,
        grants: Arc<crate::grant::GrantSet>,
        url: String,
        protocols: Vec<String>,
        max_message: usize,
    ) -> Result<u64, HostError> {
        if self.is_shutdown()
            || !self
                .subscriptions
                .lock()
                .expect("event subscriptions poisoned")
                .contains_key(&subscription)
        {
            return Err(HostError::Failed("the runtime is shutting down".into()));
        }
        self.task_started();
        let activity = Arc::new(WebSocketActivity {
            state: Arc::downgrade(self),
            finished: std::sync::atomic::AtomicBool::new(false),
        });
        let publisher = Arc::downgrade(self);
        let worker_activity = Arc::clone(&activity);
        let publish = Arc::new(move |event: crate::stdlib::websocket::Event| {
            let terminal = matches!(event, crate::stdlib::websocket::Event::Close { .. });
            let payload = websocket_event_payload(event);
            let published = publisher
                .upgrade()
                .is_some_and(|state| state.publish_event(subscription, payload));
            if terminal || !published {
                worker_activity.finish();
            }
            published
        });
        let (connection, source_subscription) =
            self.websocket()
                .watch_with_grants(grants, url, protocols, max_message, publish);
        let handle = self
            .next_handle
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut sockets = self.websockets.lock().expect("WebSockets poisoned");
        if self.is_shutdown() {
            drop(sockets);
            source_subscription.unsubscribe();
            activity.finish();
            return Err(HostError::Failed("the runtime is shutting down".into()));
        }
        sockets.insert(
            handle,
            StoredWebSocket {
                connection,
                _subscription: source_subscription,
                activity,
            },
        );
        Ok(handle)
    }

    pub(crate) fn with_websocket<T>(
        &self,
        handle: u64,
        apply: impl FnOnce(&crate::stdlib::websocket::Connection) -> Result<T, HostError>,
    ) -> Result<T, HostError> {
        let sockets = self.websockets.lock().expect("WebSockets poisoned");
        let socket = sockets
            .get(&handle)
            .ok_or_else(|| HostError::Failed("unknown WebSocket handle".into()))?;
        apply(&socket.connection)
    }

    pub(crate) fn drop_websocket(&self, handle: u64) {
        self.websockets
            .lock()
            .expect("WebSockets poisoned")
            .remove(&handle);
    }

    /// Snapshot the source endowment together with configuration applied
    /// directly to this state after the Context was constructed.
    // @ref LLP 0068 — owning Hermes adopts the configured Context without sharing its runtime identity
    #[cfg(feature = "bindings")]
    pub(crate) fn bindings_snapshot(&self, bindings: &host::Bindings) -> host::Bindings {
        bindings.with_runtime_configuration(
            self.app_directories.get().cloned().map(Arc::new),
            self.sqlite.provider(),
            self.documents.get().cloned(),
            self.image_service.get().cloned(),
            self.storage_limits(),
        )
    }

    /// Copy the mechanisms selected by a Host into an owning runtime without
    /// replacing its queue, handle registries, loader, or integrity snapshot.
    /// Explicit configuration already installed directly on the runtime wins
    /// when the endowment omits that optional component.
    // @ref LLP 0057.000 — owning engines copy the endowed mechanisms without sharing runtime identity
    #[cfg(feature = "bindings")]
    pub(crate) fn adopt_bindings(&self, bindings: &host::Bindings) -> Result<(), HostError> {
        if self.adopted_endowment.get().is_some() {
            return Err(HostError::InvalidArgument(
                "Runtime bindings are already endowed".into(),
            ));
        }
        if self.app_directories.get().is_none() {
            if let Some(directories) = bindings.app_directories() {
                let _ = self.app_directories.set((*directories).clone());
            }
        }
        if !self.sqlite.has_provider() {
            if let Some(provider) = bindings.sqlite_provider() {
                self.sqlite.set_provider(provider)?;
            }
        }
        if self.documents.get().is_none() {
            if let Some(documents) = bindings.documents() {
                let _ = self.documents.set(documents);
            }
        }
        if self.image_service.get().is_none() {
            if let Some(service) = bindings.image_service() {
                let _ = self.image_service.set(service);
            }
        }
        self.adopted_endowment
            .set(bindings.clone())
            .map_err(|_| HostError::InvalidArgument("Runtime bindings are already endowed".into()))
    }

    pub fn create_control(&self) -> u64 {
        let handle = self
            .next_handle
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let control = crate::stdlib::abort::AbortController::new();
        let mut controls = self.controls.lock().unwrap();
        if self.shutdown.load(std::sync::atomic::Ordering::Acquire) {
            control.abort();
        }
        controls.insert(handle, control);
        handle
    }

    pub fn control(&self, handle: u64) -> Option<crate::stdlib::abort::AbortController> {
        self.controls.lock().unwrap().get(&handle).cloned()
    }

    pub fn release_control(&self, handle: u64) {
        self.controls.lock().unwrap().remove(&handle);
    }

    pub fn store_response(
        &self,
        response: crate::stdlib::fetch::StreamingResponse,
        control: crate::stdlib::abort::AbortController,
        control_handle: Option<u64>,
    ) -> u64 {
        let handle = self
            .next_handle
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut responses = self.responses.lock().unwrap();
        if self.shutdown.load(std::sync::atomic::Ordering::Acquire) {
            control.abort();
            return handle;
        }
        responses.insert(
            handle,
            Arc::new(StoredResponse {
                response: Mutex::new(response),
                control,
                control_handle,
            }),
        );
        handle
    }

    pub fn with_response<T>(
        &self,
        handle: u64,
        f: impl FnOnce(&crate::stdlib::fetch::StreamingResponse) -> T,
    ) -> Option<T> {
        let record = self.responses.lock().unwrap().get(&handle).cloned()?;
        let response = record.response.lock().unwrap();
        Some(f(&response))
    }

    pub fn read_response(&self, handle: u64) -> Result<HostValue, HostError> {
        let record = self
            .responses
            .lock()
            .unwrap()
            .get(&handle)
            .cloned()
            .ok_or_else(|| HostError::Failed("TypeError: unknown response body".into()))?;
        let mut chunk = vec![0; 16 * 1024];
        let result = record.response.lock().unwrap().body.read(&mut chunk);
        match result {
            Ok(n) if n > 0 => {
                chunk.truncate(n);
                Ok(HostValue::Bytes(chunk))
            }
            terminal => {
                self.responses.lock().unwrap().remove(&handle);
                if let Some(handle) = record.control_handle {
                    self.release_control(handle);
                }
                terminal.map(|_| HostValue::Null)
            }
        }
    }

    pub fn cancel_response(&self, handle: u64) {
        let record = self.responses.lock().unwrap().remove(&handle);
        if let Some(record) = record {
            record.control.abort();
            if let Some(handle) = record.control_handle {
                self.release_control(handle);
            }
        }
    }

    pub fn shutdown(&self) {
        self.image_work().close();
        // Closing each descriptor releases its lock.
        drop(std::mem::take(
            &mut self.file_locks.lock().unwrap_or_else(|e| e.into_inner()).1,
        ));
        let image_tasks =
            std::mem::take(&mut *self.image_tasks.lock().expect("image tasks poisoned"));
        drop(image_tasks);

        let mut subscriptions = self
            .subscriptions
            .lock()
            .expect("event subscriptions poisoned");
        if self
            .shutdown
            .swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            return;
        }
        #[cfg(test)]
        if let Some(hook) = self
            .shutdown_transition_hook
            .lock()
            .expect("shutdown transition hook poisoned")
            .take()
        {
            hook();
        }
        // @ref LLP 0058.000.000 — Closing and event reservation serialize on the subscription registry
        let subscription_states = std::mem::take(&mut *subscriptions);
        for subscription in subscription_states.into_values() {
            subscription.close();
        }
        self.queue.cancel_all_events();
        drop(subscriptions);
        self.queue.close_wake();
        self.sqlite.shutdown();
        let controls = std::mem::take(&mut *self.controls.lock().unwrap());
        for control in controls.into_values() {
            control.abort();
        }
        let responses = std::mem::take(&mut *self.responses.lock().unwrap());
        for response in responses.into_values() {
            response.control.abort();
        }
        // Closing subscription quotas above wakes any WebSocket publisher
        // backpressured on the host FIFO before dropping its source
        // subscription waits for that publication to leave.
        let websockets = std::mem::take(&mut *self.websockets.lock().expect("WebSockets poisoned"));
        drop(websockets);
        self.crypto_keys
            .lock()
            .expect("crypto key registry poisoned")
            .clear();
        self.headers
            .lock()
            .expect("header registry poisoned")
            .clear();
    }

    pub(crate) fn is_shutdown(&self) -> bool {
        self.shutdown.load(std::sync::atomic::Ordering::Acquire)
    }

    #[cfg(test)]
    fn set_shutdown_transition_hook(&self, hook: Arc<dyn Fn() + Send + Sync>) {
        *self
            .shutdown_transition_hook
            .lock()
            .expect("shutdown transition hook poisoned") = Some(hook);
    }

    fn acquire_owner(&self) {
        let previous = self
            .owners
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        assert!(previous != usize::MAX, "runtime owner count overflow");
    }

    fn release_owner(&self) {
        let previous = self
            .owners
            .fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
        assert!(previous != 0, "runtime owner count underflow");
        if previous == 1 {
            self.shutdown();
        }
    }

    pub fn store_headers(&self, headers: crate::stdlib::fetch::Headers) -> u64 {
        let handle = self
            .next_handle
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.headers
            .lock()
            .expect("header registry poisoned")
            .insert(handle, headers);
        handle
    }

    pub fn with_headers<T>(
        &self,
        handle: u64,
        f: impl FnOnce(&crate::stdlib::fetch::Headers) -> T,
    ) -> Option<T> {
        self.headers
            .lock()
            .expect("header registry poisoned")
            .get(&handle)
            .map(f)
    }

    pub fn with_headers_mut<T>(
        &self,
        handle: u64,
        f: impl FnOnce(&mut crate::stdlib::fetch::Headers) -> T,
    ) -> Option<T> {
        self.headers
            .lock()
            .expect("header registry poisoned")
            .get_mut(&handle)
            .map(f)
    }

    pub fn drop_headers(&self, handle: u64) {
        self.headers
            .lock()
            .expect("header registry poisoned")
            .remove(&handle);
    }

    #[cfg(feature = "bindings")]
    #[doc(hidden)]
    pub fn live_headers(&self) -> usize {
        self.headers.lock().expect("header registry poisoned").len()
    }

    pub(crate) fn store_crypto_key(&self, key: crate::stdlib::subtle::CryptoKey) -> u64 {
        let handle = self
            .next_handle
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.crypto_keys
            .lock()
            .expect("crypto key registry poisoned")
            .insert(handle, key);
        handle
    }

    pub(crate) fn with_crypto_key<T>(
        &self,
        handle: u64,
        f: impl FnOnce(&crate::stdlib::subtle::CryptoKey) -> T,
    ) -> Option<T> {
        self.crypto_keys
            .lock()
            .expect("crypto key registry poisoned")
            .get(&handle)
            .map(f)
    }

    pub(crate) fn release_crypto_key(&self, handle: u64) {
        self.crypto_keys
            .lock()
            .expect("crypto key registry poisoned")
            .remove(&handle);
    }

    #[doc(hidden)]
    pub fn crypto_key_count(&self) -> usize {
        self.crypto_keys
            .lock()
            .expect("crypto key registry poisoned")
            .len()
    }

    pub fn task_started(&self) {
        self.in_flight
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn task_finished(&self) {
        self.in_flight
            .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// Is the driver already running a cycle?
    ///
    /// A drive request made while not `Idle` records a wakeup rather than
    /// nesting a second host task inside project JavaScript
    /// (LLP 0058.000.000 §8).
    pub fn begin_drive(&self) -> bool {
        !self.driving.swap(true, std::sync::atomic::Ordering::SeqCst)
    }

    pub fn end_drive(&self) {
        self.driving
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// Nothing queued, nothing in flight, no timer pending.
    pub fn is_idle(&self) -> bool {
        self.queue.is_empty()
            && self.in_flight.load(std::sync::atomic::Ordering::SeqCst) == 0
            && self.millis_until_next_timer().is_none()
    }

    /// Make `clock` this runtime's time source (LLP 0071 D3): milliseconds,
    /// read by the timer wheel and `performance.now`. Refused once anything
    /// has read time.
    pub fn set_clock(&self, clock: Arc<dyn Fn() -> f64 + Send + Sync>) -> Result<(), ClockSealed> {
        self.clock
            .set(ClockSource::Caller(clock))
            .map_err(|_| ClockSealed)
    }

    /// One sample of this runtime's time, in integer microseconds, never less
    /// than an earlier one. The caller's clock is called with no lock held; a
    /// reading that is not finite, is negative or exceeds 2^53 ms, or a panic,
    /// repeats the last sample.
    pub fn now_micros(&self) -> u64 {
        use std::sync::atomic::Ordering::SeqCst;
        let sample = match self.clock.get_or_init(|| ClockSource::Instant) {
            ClockSource::Instant => Some(self.started.elapsed().as_micros() as u64),
            ClockSource::Caller(clock) => {
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| clock())) {
                    Ok(ms) if (0.0..=MAX_CLOCK_MS).contains(&ms) => {
                        Some(crate::stdlib::timers::micros(ms))
                    }
                    _ => None,
                }
            }
        };
        match sample {
            Some(sample) => self.clock_micros.fetch_max(sample, SeqCst).max(sample),
            None => self.clock_micros.load(SeqCst),
        }
    }

    /// Milliseconds on this runtime's clock (LLP 0071 D3): since it started,
    /// unless the caller supplied the clock.
    pub fn now(&self) -> f64 {
        self.now_micros() as f64 / 1000.0
    }

    pub fn set_timer(&self, delay_ms: f64, repeating: bool) -> u64 {
        // A delay too large for a Duration (`setTimeout(f, 1e300)`) is never
        // due, rather than a panic across the host-call ABI.
        let delay = std::time::Duration::try_from_secs_f64(delay_ms.max(0.0) / 1000.0)
            .unwrap_or(std::time::Duration::MAX);
        // Sampled before the wheel is locked: the caller's clock runs with no
        // Ibex lock held.
        let now = self.now_micros();
        self.timers
            .lock()
            .expect("timers poisoned")
            .set_micros(now, delay, repeating)
    }

    pub fn clear_timer(&self, handle: u64) {
        self.timers.lock().expect("timers poisoned").clear(handle);
    }

    /// Move every timer due now into the host-task FIFO, and report how many.
    ///
    /// Admission, not delivery: the driver still takes at most one task per
    /// cycle (LLP 0058.000.000 §8). An interval reschedules when its task is
    /// taken (`take_task`, LLP 0071 D6) — before its callback runs — so clearing
    /// it from within its own callback removes the next occurrence.
    pub fn admit_due_timers(&self) -> usize {
        let now = self.now_micros();
        let mut admitted = 0;
        loop {
            let due = self
                .timers
                .lock()
                .expect("timers poisoned")
                .take_due_micros(now);
            match due {
                Some(handle) => {
                    self.queue.admit(HostTask::Timer { handle });
                    admitted += 1;
                }
                None => return admitted,
            }
        }
    }

    /// Milliseconds until the next timer, for an embedder that wants to sleep
    /// exactly long enough rather than poll.
    /// Measured on this runtime's clock, from the same integer sample
    /// admission compares: `0` exactly when a timer is due (LLP 0071 D3).
    pub fn millis_until_next_timer(&self) -> Option<f64> {
        let now = self.now_micros();
        self.timers
            .lock()
            .expect("timers poisoned")
            .next_deadline_micros()
            .map(|deadline| deadline.saturating_sub(now) as f64 / 1000.0)
    }

    /// A timer task is being taken for delivery: an interval is rescheduled
    /// now (LLP 0071 D6).
    fn timer_taken(&self, handle: u64) {
        let now = self.now_micros();
        self.timers
            .lock()
            .expect("timers poisoned")
            .delivered(handle, now);
    }

    pub fn live_responses(&self) -> usize {
        self.responses
            .lock()
            .expect("response registry poisoned")
            .len()
    }

    /// Register one callback slot for a caller-owned runtime. The JSI adapter
    /// owns the returned handle and its JavaScript callback root together.
    pub(crate) fn subscribe_event(
        self: &Arc<Self>,
    ) -> Option<(u64, crate::stdlib::events::Subscription)> {
        let id = self
            .next_handle
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut subscriptions = self
            .subscriptions
            .lock()
            .expect("event subscriptions poisoned");
        if self.is_shutdown() {
            return None;
        }
        subscriptions.insert(id, Arc::new(EventSubscriptionState::new()));
        drop(subscriptions);
        let state: Weak<Self> = Arc::downgrade(self);
        let subscription = crate::stdlib::events::Subscription::new(move || {
            if let Some(state) = state.upgrade() {
                state.unsubscribe_event(id);
            }
        });
        Some((id, subscription))
    }

    fn unsubscribe_event(&self, id: u64) {
        let subscription = self
            .subscriptions
            .lock()
            .expect("event subscriptions poisoned")
            .remove(&id);
        if let Some(subscription) = subscription {
            subscription.close();
        }
        // @ref LLP 0057.000 — unsubscribe cancels admitted but unreserved delivery
        self.queue.cancel_events(id);
    }

    /// Publish from a host source without touching JSI. Holding the registry
    /// lock through FIFO insertion closes the race with unsubscribe: either
    /// this task is inserted first and cancellation removes it, or publication
    /// sees the missing subscription and refuses it. Notification happens only
    /// after that lock is released because the embedder wake may re-enter any
    /// subscription operation.
    #[cfg_attr(not(test), allow(dead_code))]
    #[doc(hidden)]
    pub fn publish_event(&self, subscription: u64, payload: HostValue) -> bool {
        let bytes = host_value_size(&payload);
        let state = {
            let subscriptions = self
                .subscriptions
                .lock()
                .expect("event subscriptions poisoned");
            if self.is_shutdown() {
                return false;
            }
            let Some(state) = subscriptions.get(&subscription) else {
                return false;
            };
            Arc::clone(state)
        };
        if !state.reserve(bytes) {
            return false;
        }
        // @ref LLP 0058.000.000 — subscription liveness and FIFO insertion are atomic, but wake is outside the registry lock
        let admitted = {
            let subscriptions = self
                .subscriptions
                .lock()
                .expect("event subscriptions poisoned");
            if self.is_shutdown()
                || !subscriptions
                    .get(&subscription)
                    .is_some_and(|current| Arc::ptr_eq(current, &state))
            {
                state.release(bytes);
                return false;
            }
            self.queue.enqueue(HostTask::Event {
                subscription,
                payload,
            })
        };
        if !admitted {
            state.release(bytes);
        }
        if admitted {
            self.queue.notify_admission();
        }
        admitted
    }

    /// Reserve the next live task. Reservation and the transition to shutdown
    /// share the subscription lock: a task either commits while the runtime is
    /// running, or observes Closing and stays out. An unsubscribe may remove
    /// an event identity before its queue cancellation acquires the FIFO lock;
    /// that stale event is discarded here.
    pub(crate) fn take_task(&self) -> Option<HostTask> {
        loop {
            let subscriptions = self
                .subscriptions
                .lock()
                .expect("event subscriptions poisoned");
            if self.is_shutdown() {
                return None;
            }
            let task = self.queue.take()?;
            if let HostTask::Timer { handle } = task {
                drop(subscriptions);
                self.timer_taken(handle);
                return Some(task);
            }
            let HostTask::Event { subscription, .. } = &task else {
                if let HostTask::Settlement(completion) = &task {
                    self.end_image_work(completion.task_id);
                }
                return Some(task);
            };
            // @ref LLP 0058.000.000 — reservation revalidates Running and subscription liveness at one serialized commit point
            let state = subscriptions.get(subscription).cloned();
            if let Some(state) = state {
                if let HostTask::Event { payload, .. } = &task {
                    state.release(host_value_size(payload));
                }
                return Some(task);
            }
        }
    }
}

fn host_value_size(value: &HostValue) -> usize {
    match value {
        HostValue::Str(value) => value.len(),
        HostValue::Bytes(value) => value.len(),
        _ => std::mem::size_of::<HostValue>(),
    }
}

/// One compact, non-JSON payload for the JSI subscription callback.
/// Byte 0 is open/text/binary/error/close; close then carries clean and code.
fn websocket_event_payload(event: crate::stdlib::websocket::Event) -> HostValue {
    use crate::stdlib::websocket::{Event, Message};
    let mut bytes = Vec::new();
    match event {
        Event::Open { protocol } => {
            bytes.push(0);
            bytes.extend_from_slice(protocol.as_bytes());
        }
        Event::Message(Message::Text(text)) => {
            bytes.push(1);
            bytes.extend_from_slice(text.as_bytes());
        }
        Event::Message(Message::Binary(payload)) => {
            bytes.push(2);
            bytes.extend_from_slice(&payload);
        }
        Event::Error(message) => {
            bytes.push(3);
            bytes.extend_from_slice(message.as_bytes());
        }
        Event::Close {
            code,
            reason,
            was_clean,
        } => {
            bytes.push(4);
            bytes.push(u8::from(was_clean));
            bytes.extend_from_slice(&code.to_be_bytes());
            bytes.extend_from_slice(reason.as_bytes());
        }
    }
    HostValue::Bytes(bytes)
}

impl Drop for RuntimeState {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// A runtime owner. Worker Arcs deliberately do not contain one, so the last
/// embedder owner initiates shutdown even while blocked work retains storage.
// @ref LLP 0058.000.000 — worker storage references do not postpone owner-initiated Closing
#[cfg(any(test, feature = "bindings"))]
pub(crate) struct OwnerLease {
    state: Arc<RuntimeState>,
}

#[cfg(any(test, feature = "bindings"))]
impl OwnerLease {
    pub(crate) fn new(state: Arc<RuntimeState>) -> Self {
        state.acquire_owner();
        Self { state }
    }
}

#[cfg(any(test, feature = "bindings"))]
impl Drop for OwnerLease {
    fn drop(&mut self) {
        self.state.release_owner();
    }
}

include!("task/abi.rs");

/// The ordering contract an engine adapter must satisfy.
///
/// **Normative source: LLP 0058.000.000 §8.** This restates the clauses the
/// tests hold this implementation to; where the two differ, the spec governs.
///
/// **C1.** Resolving a promise from a completion enqueues a microtask; it does
/// not run the continuation inline. A host call must never re-enter JavaScript
/// beneath itself.
///
/// **C2.** After a pump delivers completions, every microtask they enqueued —
/// transitively — drains before the pump returns. A pump that leaves
/// microtasks queued has moved work into the next macrotask and changed the
/// order the application sees.
///
/// **C3.** Microtasks already queued by JavaScript before the pump drain
/// **before** any microtask a completion enqueues during it. Completions join
/// the back of the queue; they do not jump it.
///
/// **C4.** Tasks are delivered in the order they were admitted (FIFO), across
/// timer deliveries and settlements alike — one queue, one order.
///
/// **C5.** A task is delivered to the runtime that admitted it, and to no
/// other. Queues are per-runtime.
///
/// **C6.** At most **one** host task runs per drive cycle, and a drive request
/// made while a cycle is running records a wakeup rather than nesting.
pub struct Pump;

impl Pump {
    pub const CONTRACT: &'static str =
        "C1 resolve enqueues, never re-enters; C2 pump drains transitively; \
         C3 pre-queued microtasks run first; C4 one FIFO across timers and \
         settlements; C5 tasks reach only their own runtime; \
         C6 one host task per drive, never nested";
}

include!("task/tests.rs");
