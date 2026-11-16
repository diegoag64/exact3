//! Development-only records; no network transport is installed on this link path.
use exact_apple_session::Session;
use exact_engine_api::{Answered as Asked, Engine, Question};
use exact_loader::Exchange;
use exact_session_host::{Answered, Record, Revisions, Through, Ticket, Verdict, Work};
use serde_json::{json, Value};
use std::{ffi::c_void, slice};
struct Listener {
    record: Option<Record>,
    work: Vec<Work<Exchange>>,
    cancelled: Vec<Ticket>,
    ended: Vec<Ticket>,
    output: String,
}
/// # Safety
/// Return is owned until freed exactly once.
#[no_mangle]
pub unsafe extern "C" fn exact_host_create() -> *mut c_void {
    Box::into_raw(Box::new(Listener {
        record: None,
        work: vec![],
        cancelled: vec![],
        ended: vec![],
        output: String::new(),
    }))
    .cast()
}
/// # Safety
/// Pointer is an unfreed return from create.
#[no_mangle]
pub unsafe extern "C" fn exact_host_free(raw: *mut c_void) {
    drop(Box::from_raw(raw.cast::<Listener>()));
}
fn drive(s: &mut Session, step: Value) -> Result<Value, String> {
    let bytes = step.to_string().into_bytes();
    let mut count = 0;
    // The drive lends output until the next session call.
    let value = unsafe {
        let raw = exact_apple_session::exact_session_drive(
            (s as *mut Session).cast(),
            bytes.as_ptr(),
            bytes.len(),
            &mut count,
        );
        serde_json::from_slice::<Value>(slice::from_raw_parts(raw, count))
            .map_err(|e| e.to_string())?
    };
    match value["error"].as_str() {
        Some(e) => Err(e.into()),
        None => Ok(value),
    }
}
impl Listener {
    fn poll(&mut self, s: &mut Session) -> Result<(), String> {
        let e = s.engine()?;
        self.work.extend(e.take_work());
        let cancelled = e.take_cancelled();
        self.ended.extend(cancelled.iter().copied());
        self.cancelled.extend(cancelled);
        Ok(())
    }
    fn node(s: &mut Session, id: String) -> Result<Option<u32>, String> {
        match s.engine()?.sync(Question::Find { test_id: id }) {
            Ok(Asked::Node(n)) => Ok(n),
            v => Err(format!("target lookup: {v:?}; inspect the test id")),
        }
    }
    fn act(
        &mut self,
        s: &mut Session,
        texts: Vec<String>,
        platform: bool,
    ) -> Result<Answered, String> {
        self.poll(s)?;
        Ok(
            match self.record.take().ok_or("no record; begin one first")? {
                Record::Open(url) => Answered::Opened(s.engine()?.open(&url).map_err(Into::into)),
                Record::Press(_) | Record::Type { .. } | Record::Back => {
                    let inspected = drive(s, json!({"inspect":true}))?;
                    let verdict = inspected["turns"]
                        .as_array()
                        .and_then(|t| t.last())
                        .map(|t| serde_json::from_value(t["verdict"].clone()))
                        .transpose()
                        .map_err(|e| e.to_string())?
                        .unwrap_or(Verdict::Idle);
                    let through = if platform {
                        Through::Platform
                    } else {
                        Through::Engine("UIKit has no previous controller to pop".into())
                    };
                    Answered::Input { verdict, through }
                }
                Record::Texts(_) => Answered::Texts(texts),
                Record::Url => Answered::Url(s.engine()?.url()),
                Record::Requests => {
                    let work = self
                        .work
                        .iter()
                        .filter(|w| !self.ended.contains(&w.capability.info().ticket))
                        .map(|w| Work {
                            capability: w.capability.info(),
                            target: w.target.clone(),
                            method: w.method.clone(),
                            url: w.url.clone(),
                            headers: w.headers.clone(),
                            body: w.body.clone(),
                            forced: w.forced,
                        })
                        .collect();
                    Answered::Requests(work)
                }
                Record::Cancelled => Answered::Cancelled(std::mem::take(&mut self.cancelled)),
                Record::Reply { capability, reply } => {
                    let w = self
                        .work
                        .iter()
                        .find(|w| w.capability.info() == capability)
                        .ok_or("unknown capability; answer a released request")?;
                    self.ended.push(capability.ticket);
                    Answered::Replied(s.engine()?.deliver(&w.capability, reply))
                }
                Record::Inspect(id) => {
                    let node = Self::node(s, id)?.ok_or("no target; inspect a mounted test id")?;
                    let value = drive(s, json!({"site":node}))?;
                    let site = match s.engine()?.sync(Question::Site { node }) {
                        Ok(Asked::Site(site)) => site,
                        v => return Err(format!("site lookup: {v:?}; embed development sites")),
                    };
                    let file = value["file"]
                        .as_str()
                        .ok_or("site has no source file; inspect a mounted node")?
                        .into();
                    Answered::Inspected { file, site }
                }
                Record::Revisions => Answered::Revisions,
                Record::Close => Answered::Closed,
                Record::Relaunch | Record::SetToken { .. } | Record::Style { .. } => {
                    return Err("the carrier relaunches, and refuses set-token here".into())
                }
            },
        )
    }
    fn output(&mut self, value: Value, count: *mut usize) -> *const u8 {
        self.output = value.to_string();
        unsafe { *count = self.output.len() };
        self.output.as_ptr()
    }
}
/// # Safety
/// Both owners are exclusive on main; bytes readable, count writable, output borrowed until next call.
#[no_mangle]
pub unsafe extern "C" fn exact_host_begin(
    raw: *mut c_void,
    session: *mut c_void,
    bytes: *const u8,
    len: usize,
    count: *mut usize,
) -> *const u8 {
    let l = &mut *raw.cast::<Listener>();
    let s = &mut *session.cast::<Session>();
    let result = (|| -> Result<Value, String> {
        let record: Record =
            serde_json::from_slice(slice::from_raw_parts(bytes, len)).map_err(|e| e.to_string())?;
        let action = match &record {
            Record::Press(id) => json!({"press":Listener::node(s,id.clone())?}),
            Record::Type { test_id, text } => {
                json!({"type":Listener::node(s,test_id.clone())?,"text":text})
            }
            Record::Texts(id) => json!({"texts":Listener::node(s,id.clone())?}),
            Record::Back => json!({"back":true}),
            _ => json!({}),
        };
        l.record = Some(record);
        Ok(action)
    })();
    l.output(result.unwrap_or_else(|e| json!({"error":e})), count)
}
/// # Safety
/// Owners exclusive on main; texts is readable JSON, count writable; output borrowed until next call.
#[no_mangle]
pub unsafe extern "C" fn exact_host_end(
    raw: *mut c_void,
    session: *mut c_void,
    bytes: *const u8,
    len: usize,
    platform: bool,
    applied: u64,
    presented: u64,
    count: *mut usize,
) -> *const u8 {
    let l = &mut *raw.cast::<Listener>();
    let s = &mut *session.cast::<Session>();
    let texts = serde_json::from_slice(slice::from_raw_parts(bytes, len));
    let result = texts
        .map_err(|e| e.to_string())
        .and_then(|texts| l.act(s, texts, platform));
    l.output(
        json!({"at":Revisions{applied,presented},"result":result}),
        count,
    )
}
