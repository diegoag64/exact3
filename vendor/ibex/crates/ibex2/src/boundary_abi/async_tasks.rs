/// Start a delegating op on another thread.
///
/// Returns immediately. The op is **not** run on the JavaScript thread — that
/// is the entire point of the delegating shape (LLP 0059.000 §1.1) — and it
/// touches no engine state, because nothing in `crate::task` may hold a `jsi`
/// value.
///
/// # Safety
/// `argv` must point to `argc` initialized `AbiValue`s valid for this call.
/// Arguments are copied here, deliberately: they must outlive the call that
/// started the work, so the borrowed-span rule that governs synchronous ops
/// cannot apply.
#[no_mangle]
pub unsafe extern "C" fn ibex2_async_begin(
    state: *const crate::task::RuntimeState,
    grants: *const GrantSet,
    op: u32,
    argv: *const AbiValue,
    argc: usize,
    task_id: u64,
) -> c_int {
    let Some(state) = crate::task::clone_queue(state) else {
        return 1;
    };
    if state.is_shutdown() {
        return 1;
    }
    let raw = if argv.is_null() || argc == 0 {
        &[][..]
    } else {
        std::slice::from_raw_parts(argv, argc)
    };

    let Some(op) = AsyncOp::from_u32(op) else {
        return 1;
    };
    if op == AsyncOp::FsCompressImage {
        // Exact patch 9 (exact2 LLP 1069.002 A1.11): a fifth, the media type.
        // Patch 9a (exact2 LLP 1133.019 D17): a sixth, the edit's JSON; or
        // `transformImage`'s three, its options' JSON third.
        let transform = raw.len() == 3;
        if !(3..=6).contains(&raw.len()) {
            return 1;
        }
        for (index, value) in raw.iter().enumerate() {
            match (index, value.borrow()) {
                (0 | 1, Ok(HostArg::Str(text))) if text.len() <= 32_768 => {}
                (2, Ok(HostArg::Str(text))) if transform && text.len() <= 4096 => {}
                (2 | 3, Ok(HostArg::Number(_))) if !transform => {}
                (4, Ok(HostArg::Str(text))) if text.len() <= 32 => {}
                (5, Ok(HostArg::Str(text))) if text.len() <= 4096 => {}
                _ => return 1,
            }
        }
    }

    // Owned snapshot: the worker outlives this call, so it cannot borrow.
    let mut owned = Vec::with_capacity(raw.len());
    for value in raw {
        match value.borrow() {
            Ok(HostArg::Str(text)) => owned.push(HostValue::Str(text.to_string())),
            Ok(HostArg::Bytes(bytes)) => owned.push(HostValue::Bytes(bytes.to_vec())),
            Ok(HostArg::Number(n)) => owned.push(HostValue::Number(n)),
            Ok(HostArg::Bool(b)) => owned.push(HostValue::Bool(b)),
            Ok(HostArg::Null) => owned.push(HostValue::Null),
            Ok(HostArg::Undefined) => owned.push(HostValue::Undefined),
            Err(_) => return 1,
        }
    }

    // A JS wrapper may become unreachable as soon as this host call returns.
    // Snapshot handle-backed inputs while its native owner must still be live;
    // no worker may resolve a Headers registry id later.
    let fetch_headers = if op == AsyncOp::Fetch {
        snapshot_fetch_headers(&owned, &state)
    } else {
        Ok(None)
    };

    // The binding's own grants, captured at install time and handed back on
    // every call. Nothing here consults ambient state.
    let grants = clone_grants(grants).unwrap_or_else(|| std::sync::Arc::new(GrantSet::none()));

    // Register tracked work on the owner thread, before enqueueing any payload/provider work.
    let image_job = if op == AsyncOp::FsCompressImage {
        Some(prepare_image_args(&owned, &state, grants.clone(), task_id))
    } else {
        None
    };

    if let Some(Err(error)) = &image_job {
        state.queue.complete(task_id, Err(error.clone()));
        return 0;
    }
    // Counted before the thread starts, so the loop cannot see an idle moment
    // between "started" and "running".
    state.task_started();
    let work = move || {
        let result = match image_job {
            Some(Ok(job)) => job.execute().map(|image| {
                let (w, h, size) = (image.width, image.height, image.size);
                HostValue::Str(match (image.path, image.report) {
                    // Exact patch 9a: a transform's path and report follow.
                    (Some(path), report) => {
                        format!("{w}\t{h}\t{size}\t{path}\t{}", report.unwrap_or_default())
                    }
                    (None, _) => format!("{w}\t{h}\t{size}"),
                })
            }),
            Some(Err(error)) => Err(error),
            None => match fetch_headers {
                Ok(headers) => run_async(op, &owned, headers, &state, &grants),
                Err(error) => Err(error),
            },
        };
        if !state.is_shutdown() {
            state.queue.complete(task_id, result);
        }
        state.task_finished();
    };
    if op == AsyncOp::ReadBody {
        crate::pool::run_body(work);
    } else {
        crate::pool::run(work);
    }
    0
}

fn prepare_image_args(
    args: &[HostValue],
    state: &crate::task::RuntimeState,
    grants: std::sync::Arc<GrantSet>,
    task_id: u64,
) -> Result<crate::stdlib::fs_image::ImageJob, HostError> {
    // Exact patch 9a (exact2 LLP 1133.019 D17): one JSON value of options,
    // which the codec reads. `transformImage` is (from, to, options);
    // `compressImage` may add its edit after its type.
    let options = |value: Option<&HostValue>| match value {
        None | Some(HostValue::Undefined | HostValue::Null) => Ok(None),
        Some(HostValue::Str(json)) if json.len() <= 4096 => Ok(Some(json.as_str().into())),
        Some(_) => Err(HostError::InvalidArgument(
            "image options must be one JSON string of at most 4096 bytes".into(),
        )),
    };
    if let (Some(HostValue::Str(from)), Some(HostValue::Str(to)), Some(HostValue::Str(_))) =
        (args.first(), args.get(1), args.get(2))
    {
        return state.prepare_image(
            task_id,
            grants,
            from,
            to,
            crate::stdlib::fs_image::ImageRequest {
                options: options(args.get(2))?,
                transform: true,
                ..Default::default()
            },
        );
    }
    let (
        Some(HostValue::Str(from)),
        Some(HostValue::Str(to)),
        Some(HostValue::Number(dimension)),
        Some(HostValue::Number(bytes)),
    ) = (args.first(), args.get(1), args.get(2), args.get(3))
    else {
        return Err(HostError::InvalidArgument(
            "compressImage expects from, to, maxDimension, maxBytes".into(),
        ));
    };
    // Exact patch 9 (exact2 LLP 1069.002 A1.11): an optional media type last.
    let format = match args.get(4) {
        None => crate::stdlib::fs_image::ImageFormat::Jpeg,
        Some(HostValue::Str(t)) if t == "image/jpeg" => crate::stdlib::fs_image::ImageFormat::Jpeg,
        Some(HostValue::Str(t)) if t == "image/png" => crate::stdlib::fs_image::ImageFormat::Png,
        Some(_) => {
            return Err(HostError::InvalidArgument(
                "compressImage type must be image/jpeg or image/png".into(),
            ))
        }
    };
    if !dimension.is_finite()
        || dimension.fract() != 0.0
        || *dimension <= 0.0
        || *dimension > u32::MAX as f64
        || !bytes.is_finite()
        || bytes.fract() != 0.0
        || *bytes <= 0.0
        || *bytes > 9_007_199_254_740_991.0
    {
        return Err(HostError::InvalidArgument("invalid image bounds".into()));
    }
    state.prepare_image(
        task_id,
        grants,
        from,
        to,
        crate::stdlib::fs_image::ImageRequest {
            max_dimension: *dimension as u32,
            max_bytes: *bytes as u64,
            format,
            options: options(args.get(5))?,
            transform: false,
        },
    )
}

/// The delegating ops. `fetch` joins this list once the adapter is proven.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
enum AsyncOp {
    /// Echo the first argument back after leaving the thread. Exists so the
    /// ordering contract can be tested without a network in the way.
    Echo = host_opcodes::async_ops::ECHO,
    /// `fetch`. Resolves with a response handle, never with a serialized body.
    Fetch = host_opcodes::async_ops::FETCH,
    ReadBody = host_opcodes::async_ops::READ_BODY,
    /// `fs`, one op per method. Delegating and capability-bearing, so it leaves
    /// the JavaScript thread like fetch does — LLP 0059.000 §3.11 has no
    /// synchronous variants on purpose.
    FsReadFile = host_opcodes::async_ops::FS_READ_FILE,
    FsWriteFile = host_opcodes::async_ops::FS_WRITE_FILE,
    FsAppendFile = host_opcodes::async_ops::FS_APPEND_FILE,
    FsReadDir = host_opcodes::async_ops::FS_READ_DIR,
    FsMkdir = host_opcodes::async_ops::FS_MKDIR,
    FsRemove = host_opcodes::async_ops::FS_REMOVE,
    FsStat = host_opcodes::async_ops::FS_STAT,
    FsRename = host_opcodes::async_ops::FS_RENAME,
    FsCopyFile = host_opcodes::async_ops::FS_COPY_FILE,
    FsRealpath = host_opcodes::async_ops::FS_REALPATH,
    FsAtomicWriteFile = host_opcodes::async_ops::FS_ATOMIC_WRITE_FILE,
    FsCompressImage = host_opcodes::async_ops::FS_COMPRESS_IMAGE,
    FsLstat = host_opcodes::async_ops::FS_LSTAT,
    FsReadlink = host_opcodes::async_ops::FS_READLINK,
    FsAccess = host_opcodes::async_ops::FS_ACCESS,
    FsChmod = host_opcodes::async_ops::FS_CHMOD,
    FsSymlink = host_opcodes::async_ops::FS_SYMLINK,
    FsDigest = host_opcodes::async_ops::FS_DIGEST,
    FsFlock = host_opcodes::async_ops::FS_FLOCK,
    FsUnlock = host_opcodes::async_ops::FS_UNLOCK,
    SqliteOpen = host_opcodes::sqlite_async::OPEN,
    SqlitePrepare = host_opcodes::sqlite_async::PREPARE,
    SqliteExecute = host_opcodes::sqlite_async::EXECUTE,
    SqliteQuery = host_opcodes::sqlite_async::QUERY,
    SqliteStatementExecute = host_opcodes::sqlite_async::STATEMENT_EXECUTE,
    SqliteStatementQuery = host_opcodes::sqlite_async::STATEMENT_QUERY,
    SqliteTransaction = host_opcodes::sqlite_async::TRANSACTION,
    SqliteClose = host_opcodes::sqlite_async::CLOSE,
    SqliteStatementClose = host_opcodes::sqlite_async::STATEMENT_CLOSE,
}

impl AsyncOp {
    fn from_u32(value: u32) -> Option<Self> {
        match value {
            host_opcodes::async_ops::ECHO => Some(AsyncOp::Echo),
            host_opcodes::async_ops::FETCH => Some(AsyncOp::Fetch),
            host_opcodes::async_ops::READ_BODY => Some(AsyncOp::ReadBody),
            host_opcodes::async_ops::FS_READ_FILE => Some(AsyncOp::FsReadFile),
            host_opcodes::async_ops::FS_WRITE_FILE => Some(AsyncOp::FsWriteFile),
            host_opcodes::async_ops::FS_APPEND_FILE => Some(AsyncOp::FsAppendFile),
            host_opcodes::async_ops::FS_READ_DIR => Some(AsyncOp::FsReadDir),
            host_opcodes::async_ops::FS_MKDIR => Some(AsyncOp::FsMkdir),
            host_opcodes::async_ops::FS_REMOVE => Some(AsyncOp::FsRemove),
            host_opcodes::async_ops::FS_STAT => Some(AsyncOp::FsStat),
            host_opcodes::async_ops::FS_RENAME => Some(AsyncOp::FsRename),
            host_opcodes::async_ops::FS_COPY_FILE => Some(AsyncOp::FsCopyFile),
            host_opcodes::async_ops::FS_REALPATH => Some(AsyncOp::FsRealpath),
            host_opcodes::async_ops::FS_ATOMIC_WRITE_FILE => Some(AsyncOp::FsAtomicWriteFile),
            host_opcodes::async_ops::FS_COMPRESS_IMAGE => Some(AsyncOp::FsCompressImage),
            host_opcodes::async_ops::FS_LSTAT => Some(AsyncOp::FsLstat),
            host_opcodes::async_ops::FS_READLINK => Some(AsyncOp::FsReadlink),
            host_opcodes::async_ops::FS_ACCESS => Some(AsyncOp::FsAccess),
            host_opcodes::async_ops::FS_CHMOD => Some(AsyncOp::FsChmod),
            host_opcodes::async_ops::FS_SYMLINK => Some(AsyncOp::FsSymlink),
            host_opcodes::async_ops::FS_DIGEST => Some(AsyncOp::FsDigest),
            host_opcodes::async_ops::FS_FLOCK => Some(AsyncOp::FsFlock),
            host_opcodes::async_ops::FS_UNLOCK => Some(AsyncOp::FsUnlock),
            host_opcodes::sqlite_async::OPEN => Some(AsyncOp::SqliteOpen),
            host_opcodes::sqlite_async::PREPARE => Some(AsyncOp::SqlitePrepare),
            host_opcodes::sqlite_async::EXECUTE => Some(AsyncOp::SqliteExecute),
            host_opcodes::sqlite_async::QUERY => Some(AsyncOp::SqliteQuery),
            host_opcodes::sqlite_async::STATEMENT_EXECUTE => Some(AsyncOp::SqliteStatementExecute),
            host_opcodes::sqlite_async::STATEMENT_QUERY => Some(AsyncOp::SqliteStatementQuery),
            host_opcodes::sqlite_async::TRANSACTION => Some(AsyncOp::SqliteTransaction),
            host_opcodes::sqlite_async::CLOSE => Some(AsyncOp::SqliteClose),
            host_opcodes::sqlite_async::STATEMENT_CLOSE => Some(AsyncOp::SqliteStatementClose),

            _ => None,
        }
    }
}

fn valid_handle(n: f64) -> Result<u64, HostError> {
    if n.fract() == 0.0 && (1.0..=9_007_199_254_740_991.0).contains(&n) {
        Ok(n as u64)
    } else {
        Err(HostError::InvalidArgument("invalid handle".into()))
    }
}

fn snapshot_fetch_headers(
    args: &[HostValue],
    state: &crate::task::RuntimeState,
) -> Result<Option<crate::stdlib::fetch::Headers>, HostError> {
    use crate::stdlib::fetch::{is_valid_name, is_valid_value};

    match args.get(4) {
        None | Some(HostValue::Undefined) => Ok(None),
        Some(HostValue::Number(handle)) => {
            let handle = valid_handle(*handle)
                .map_err(|_| HostError::InvalidArgument("fetch expects a headers handle".into()))?;
            state
                .with_headers(handle, |headers| {
                    for (name, value) in headers.entries() {
                        if !is_valid_name(name) || !is_valid_value(value) {
                            return Err(HostError::InvalidArgument(
                                "fetch headers contain an invalid name or value".into(),
                            ));
                        }
                    }
                    Ok(headers.clone())
                })
                .ok_or_else(|| HostError::InvalidArgument("unknown fetch headers handle".into()))?
                .map(Some)
        }
        _ => Err(HostError::InvalidArgument(
            "fetch expects a headers handle".into(),
        )),
    }
}

fn run_async(
    op: AsyncOp,
    args: &[HostValue],
    fetch_headers: Option<crate::stdlib::fetch::Headers>,
    state: &crate::task::RuntimeState,
    grants: &GrantSet,
) -> Result<HostValue, HostError> {
    if (host_opcodes::sqlite_async::OPEN..=host_opcodes::sqlite_async::STATEMENT_CLOSE)
        .contains(&(op as u32))
    {
        return crate::sqlite_abi::run(op as u32, args, state, grants);
    }
    if op == AsyncOp::FsUnlock {
        return unlock(args, state);
    }
    if op == AsyncOp::FsFlock {
        let taken = run_fs(
            crate::stdlib::fs::FsOp::Flock,
            args,
            grants,
            state.app_directories(),
            state.documents(),
            state.storage_limits(),
        )?;
        return held(taken, state);
    }
    if let Some(fs_op) = fs_op_for(op) {
        return run_fs(
            fs_op,
            args,
            grants,
            state.app_directories(),
            state.documents(),
            state.storage_limits(),
        );
    }
    match op {
        AsyncOp::Fetch => {
            use crate::stdlib::fetch::{RedirectMode, Request};
            let url = match args.first() {
                Some(HostValue::Str(url)) => url.clone(),
                _ => return Err(HostError::InvalidArgument("fetch expects a URL".into())),
            };
            let mut request = Request::get(&url);
            if let Some(HostValue::Str(method)) = args.get(1) {
                if !method.is_empty() {
                    request.method = method.to_ascii_uppercase();
                }
            }
            if let Some(HostValue::Bytes(body)) = args.get(2) {
                request.body = Some(body.clone());
            }
            if let Some(HostValue::Str(mode)) = args.get(3) {
                request.redirect = match mode.as_str() {
                    "manual" => RedirectMode::Manual,
                    "error" => RedirectMode::Error,
                    _ => RedirectMode::Follow,
                };
            }
            // @ref LLP 0059.000 — the JS-thread boundary snapshots handle-backed headers before scheduling
            if let Some(headers) = fetch_headers {
                request.headers = headers;
            }
            let control = match args.get(5) {
                None | Some(HostValue::Undefined) => crate::stdlib::abort::AbortController::new(),
                Some(HostValue::Number(n)) => state
                    .control(valid_handle(*n)?)
                    .ok_or_else(|| HostError::InvalidArgument("unknown fetch control".into()))?,
                _ => {
                    return Err(HostError::InvalidArgument(
                        "fetch control handle expected".into(),
                    ))
                }
            };
            let response = crate::stdlib::fetch::fetch_stream(
                state.transport(),
                grants,
                request,
                &control.signal(),
            )?;
            Ok(HostValue::Number(state.store_response(
                response,
                control,
                match args.get(5) {
                    Some(HostValue::Number(n)) => Some(*n as u64),
                    _ => None,
                },
            ) as f64))
        }
        AsyncOp::ReadBody => match args.first() {
            Some(HostValue::Number(n)) => state.read_response(valid_handle(*n)?),
            _ => Err(HostError::InvalidArgument(
                "response handle expected".into(),
            )),
        },
        AsyncOp::Echo => {
            let text = match args.first() {
                Some(HostValue::Str(text)) => text.clone(),
                _ => return Err(HostError::InvalidArgument("echo expects a string".into())),
            };
            // A deliberate marker: an argument of "fail" rejects, so the
            // rejection path is exercised by the same op.
            if text == "fail" {
                return Err(HostError::Failed("echo was asked to fail".into()));
            }
            Ok(HostValue::Str(text))
        }
        _ => unreachable!("fs ops returned above, via fs_op_for"),
    }
}

fn fs_op_for(op: AsyncOp) -> Option<crate::stdlib::fs::FsOp> {
    use crate::stdlib::fs::FsOp;
    Some(match op {
        AsyncOp::FsReadFile => FsOp::ReadFile,
        AsyncOp::FsWriteFile => FsOp::WriteFile,
        AsyncOp::FsAppendFile => FsOp::AppendFile,
        AsyncOp::FsReadDir => FsOp::ReadDir,
        AsyncOp::FsMkdir => FsOp::Mkdir,
        AsyncOp::FsRemove => FsOp::Remove,
        AsyncOp::FsStat => FsOp::Stat,
        AsyncOp::FsRename => FsOp::Rename,
        AsyncOp::FsCopyFile => FsOp::CopyFile,
        AsyncOp::FsRealpath => FsOp::Realpath,
        AsyncOp::FsAtomicWriteFile => FsOp::AtomicWriteFile,
        AsyncOp::FsLstat => FsOp::Lstat,
        AsyncOp::FsReadlink => FsOp::Readlink,
        AsyncOp::FsAccess => FsOp::Access,
        AsyncOp::FsChmod => FsOp::Chmod,
        AsyncOp::FsSymlink => FsOp::Symlink,
        AsyncOp::FsDigest => FsOp::Digest,
        AsyncOp::FsFlock => FsOp::Flock,
        AsyncOp::FsUnlock => FsOp::Unlock,
        _ => return None,
    })
}

/// A lock `flock` took moves to the runtime that asked (exact2 LLP 1133.007
/// D6a): its handle there is the one the code gets.
fn held(taken: HostValue, state: &crate::task::RuntimeState) -> Result<HostValue, HostError> {
    let HostValue::Str(transfer) = taken else {
        return Err(HostError::Failed("flock: no lock".into()));
    };
    let file = crate::stdlib::fs_more::take(&transfer)
        .ok_or_else(|| HostError::Failed("flock: the lock was lost".into()))?;
    let mut locks = state.file_locks.lock().unwrap_or_else(|e| e.into_inner());
    locks.0 += 1;
    let handle = locks.0;
    locks.1.insert(handle, file);
    Ok(HostValue::Str(handle.to_string()))
}

/// Release one of this runtime's locks; another runtime's handle names none.
fn unlock(args: &[HostValue], state: &crate::task::RuntimeState) -> Result<HostValue, HostError> {
    let handle = match args.first() {
        Some(HostValue::Str(h)) => h.parse::<u64>().ok(),
        Some(HostValue::Number(n)) => Some(*n as u64),
        _ => None,
    };
    let mut locks = state.file_locks.lock().unwrap_or_else(|e| e.into_inner());
    match handle.and_then(|h| locks.1.remove(&h)) {
        Some(_) => Ok(HostValue::Undefined),
        None => Err(HostError::Failed("unlock: no lock with that handle".into())),
    }
}

/// Normalize, admit, then act — in that order, always.
///
/// Normalizing after the check would let `/data/../etc/passwd` pass a `/data`
/// grant, which is the whole reason the order is stated rather than implied.
fn run_fs(
    op: crate::stdlib::fs::FsOp,
    args: &[HostValue],
    grants: &GrantSet,
    directories: Option<&crate::stdlib::app_fs::AppDirectories>,
    documents: Option<&crate::stdlib::fs::Documents>,
    limits: crate::stdlib::fs::ResultLimits,
) -> Result<HostValue, HostError> {
    use crate::stdlib::fs::{run_with_limits, FsResult};

    let path_arg = |index: usize| -> Result<&str, HostError> {
        match args.get(index) {
            Some(HostValue::Str(text)) => Ok(text),
            _ => Err(HostError::InvalidArgument("fs expects a path".into())),
        }
    };

    let path = path_arg(0)?;
    let destination = if op.takes_second_path() {
        Some(path_arg(1)?)
    } else {
        None
    };

    // Data is the second argument for single-path writes; D6a's take theirs
    // as text: a mode, a link's target, an algorithm, a lock's timeout. A
    // link names its target first, as Node's `symlink(target, path)`.
    use crate::stdlib::fs::FsOp;
    let takes = matches!(op, FsOp::Access | FsOp::Chmod | FsOp::Digest | FsOp::Flock);
    let argument: Option<Vec<u8>> = match (op, args.get(1)) {
        (FsOp::Symlink, _) => Some(path.as_bytes().to_vec()),
        (_, Some(HostValue::Number(n))) if takes => Some(format!("{n}").into_bytes()),
        (_, Some(HostValue::Str(text))) if takes => Some(text.clone().into_bytes()),
        _ => None,
    };
    let path = match op {
        FsOp::Symlink => path_arg(1)?,
        _ => path,
    };
    let data = match args.get(1) {
        Some(HostValue::Bytes(bytes)) => Some(bytes.as_slice()),
        _ => argument.as_deref(),
    };

    if matches!(
        op,
        crate::stdlib::fs::FsOp::WriteFile
            | crate::stdlib::fs::FsOp::AppendFile
            | crate::stdlib::fs::FsOp::AtomicWriteFile
    ) && data.is_none()
    {
        return Err(HostError::InvalidArgument(
            "fs writes require an ArrayBuffer or typed array".into(),
        ));
    }

    Ok(
        match run_with_limits(
            grants,
            directories,
            documents,
            limits,
            op,
            path,
            destination,
            data,
        )? {
            FsResult::Done => HostValue::Undefined,
            FsResult::Bytes(bytes) => HostValue::Bytes(bytes),
            FsResult::Text(text) => HostValue::Str(text),
            // NUL cannot occur in a filename; newlines can. The JSI adapter
            // turns this flat record into an array without a document codec.
            FsResult::Names(names) => HostValue::Str(names.join("\0")),
            FsResult::Stat(stat) => HostValue::Str(format!(
                "{}\t{}\t{}\t{}\t{}\t{}",
                stat.size,
                u8::from(stat.is_file),
                u8::from(stat.is_directory),
                stat.modified_ms,
                stat.mode,
                u8::from(stat.is_symlink)
            )),
        },
    )
}

/// Take at most ONE admitted host task for the engine to run.
///
/// LLP 0058.000.000 §8: one task per drive cycle, from one FIFO carrying both
/// timer deliveries, settlements, and events. `kind` is 0 for none, 1 for a
/// settlement, 2 for a timer, and 3 for an event. Timer handles and event
/// subscription ids arrive in `task_id`; events carry their payload in `out`.
///
/// # Safety
/// All out pointers must be valid and writable.
#[no_mangle]
pub unsafe extern "C" fn ibex2_take_task(
    state: *const crate::task::RuntimeState,
    kind: *mut c_int,
    task_id: *mut u64,
    out: *mut AbiValue,
    is_error: *mut c_int,
) -> c_int {
    if kind.is_null() || task_id.is_null() || out.is_null() || is_error.is_null() {
        return 0;
    }
    *kind = 0;
    let Some(state) = crate::task::clone_queue(state) else {
        return 0;
    };
    let Some(task) = state.take_task() else {
        return 0;
    };
    match task {
        crate::task::HostTask::Timer { handle } => {
            *kind = 2;
            *task_id = handle;
            1
        }
        crate::task::HostTask::Settlement(completion) => {
            *kind = 1;
            *task_id = completion.task_id;
            match completion.result {
                Ok(value) => {
                    *is_error = 0;
                    *out = leak_value(value);
                }
                Err(err) => {
                    *is_error = 1;
                    *out = leak_value(HostValue::Str(err.to_string()));
                }
            }
            1
        }
        crate::task::HostTask::Event {
            subscription,
            payload,
        } => {
            *kind = 3;
            *task_id = subscription;
            *is_error = 0;
            *out = leak_value(payload);
            1
        }
    }
}

/// Take the runtime's drive flag for one borrowed-adapter delivery or cycle
/// (LLP 0071 D5). Returns a retained reference to the state, which
/// [`ibex2_adapter_end_drive`] releases with the flag, or null when a
/// delivery, a cycle or an owning pump already holds the flag: the state then
/// outlives the guard even if the caller's `Context` is dropped meanwhile.
///
/// # Safety
/// `state` must be null or a live runtime state.
#[no_mangle]
pub unsafe extern "C" fn ibex2_adapter_begin_drive(
    state: *const crate::task::RuntimeState,
) -> *const crate::task::RuntimeState {
    match crate::task::clone_queue(state) {
        Some(state) if state.begin_drive() => std::sync::Arc::into_raw(state),
        _ => std::ptr::null(),
    }
}

/// Admit every timer due on the runtime's clock, for a borrowed adapter's
/// cycle (LLP 0071 D5); returns how many.
///
/// # Safety
/// `state` must be null or a live runtime state.
#[no_mangle]
pub unsafe extern "C" fn ibex2_adapter_admit_due_timers(
    state: *const crate::task::RuntimeState,
) -> c_int {
    crate::task::borrow_state(state).map_or(0, |state| state.admit_due_timers() as c_int)
}

/// Release the drive flag and the reference [`ibex2_adapter_begin_drive`]
/// returned.
///
/// # Safety
/// `held` must be a non-null value `ibex2_adapter_begin_drive` returned, released once.
#[no_mangle]
pub unsafe extern "C" fn ibex2_adapter_end_drive(held: *const crate::task::RuntimeState) {
    if held.is_null() {
        return;
    }
    let state = std::sync::Arc::from_raw(held);
    state.end_drive();
}
