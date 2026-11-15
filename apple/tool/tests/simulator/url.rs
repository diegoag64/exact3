//! The URL entry. The app opening its own URL qualifies it: the system routes that open to
//! `scene(_:openURLContexts:)` as it routes an outside one. An outside open from `simctl` waits
//! for a person to confirm it, so those cases are recorded as a platform limit.
use super::{check, named, Check as Result};
use exact_apple_tool::{
    build::Product,
    root,
    simulator::{Seen, Simulator},
};
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

const ROOT: &str = "exact3:///";
const UNKNOWN: &str = "exact3:///missing";

fn shows_hello(handled: &Value, _: &[String], _: &str) -> Result<()> {
    let session = &handled["sessions"][0];
    check(
        session["refusal"] == "",
        &format!("a refusal remains: {}", session["refusal"]),
    )?;
    check(
        session["label"] == "Hello world",
        "hello's label is not present",
    )
}

fn refuses_by_name(handled: &Value, refusals: &[String], url: &str) -> Result<()> {
    let refusal = handled["sessions"][0]["refusal"].as_str().unwrap_or("");
    check(
        refusal.contains(url) && refusal.contains("open exact3:///"),
        &format!("the screen's refusal does not name {url}: {refusal:?}"),
    )?;
    check(
        refusals.iter().any(|line| line.contains(url)),
        &format!("no logged refusal names {url}"),
    )
}

type Expect = fn(&Value, &[String], &str) -> Result<()>;

/// The app's events from one launch, in order; a refusal line is the event `refusalLine`.
struct Trace(Vec<Value>);

impl Trace {
    /// The first event at or after `from` that `matches`, or a refusal that names `what`.
    fn find(&self, from: usize, what: &str, matches: impl Fn(&Value) -> bool) -> Result<usize> {
        self.0[from..]
            .iter()
            .position(matches)
            .map(|i| from + i)
            .ok_or_else(|| format!("the app logged no {what}"))
    }

    fn refusals(&self, from: usize, to: usize) -> Vec<String> {
        self.0[from..to]
            .iter()
            .filter(|e| e["event"] == "refusalLine")
            .filter_map(|e| e["line"].as_str().map(String::from))
            .collect()
    }
}

fn is(event: &Value, kind: &str, key: &str, value: &str) -> bool {
    event["event"] == kind && event[key] == value
}

/// Launches hello with `arguments` and collects its events until `done` holds of them.
/// The system's confirmation alert ends the wait as a failure: these opens must not need it.
fn observe(
    device: &mut Simulator,
    hello: &Product,
    arguments: &[&str],
    waiting_for: &str,
    done: impl Fn(&[Value]) -> bool,
) -> Result<(Trace, i32)> {
    let events = device.events()?;
    let launched = device.start(hello, arguments)?;
    let until = Instant::now() + Duration::from_secs(20);
    let mut trace = Vec::new();
    let result = (|| {
        while !done(&trace) {
            match events.next(until, waiting_for)? {
                Seen::SystemAlert(alert) if alert.contains("Open in") => {
                    return Err(format!("the system asked a person to confirm: {alert}"))
                }
                Seen::SystemAlert(_) => {}
                Seen::Refusal(line) => trace.push(json!({"event": "refusalLine", "line": line})),
                Seen::App(event, pid) => {
                    check(
                        pid == launched,
                        &format!("PID {pid} logged {event}; this case launched PID {launched}"),
                    )?;
                    trace.push(event);
                }
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        // Stops the launched app and dismisses any alert, so the next case starts clean.
        device.restart()?;
        return Err(format!("{error}; logged before it: {}", json!(trace)));
    }
    Ok((Trace(trace), launched))
}

/// Keeps the case's events and screen as evidence, then stops the app.
fn finish(device: &mut Simulator, name: &str, trace: &Trace, pid: i32) -> Result<PathBuf> {
    let path = root().join(format!("target/skelios/evidence/{name}.events.json"));
    fs::write(&path, serde_json::to_vec_pretty(&trace.0).unwrap()).map_err(|e| e.to_string())?;
    let screenshot = device.screenshot(&format!("{name}.png"))?;
    device.stop(pid)?;
    Ok(screenshot)
}

/// The running app at `start` opens `url` itself. The URL must arrive through
/// `scene(_:openURLContexts:)` after the app sent it, and its handling must follow that entry.
fn self_open(
    device: &mut Simulator,
    hello: &Product,
    name: &str,
    start: &str,
    first: Expect,
    url: &str,
    then: Expect,
) -> Result<PathBuf> {
    let arguments = ["--url", start, "--open-own-url", url];
    let waiting_for = format!("openURLContexts entry, handling and open result for {url}");
    let (trace, pid) = observe(device, hello, &arguments, &waiting_for, |t| {
        let entered = t.iter().position(|e| is(e, "entry", "url", url));
        entered.is_some_and(|i| t[i..].iter().any(|e| is(e, "handled", "location", url)))
            && t.iter().any(|e| is(e, "ownURLOpened", "url", url))
    })?;
    let result = (|| {
        let launched = trace.find(0, &format!("handling of {start}"), |e| {
            is(e, "handled", "location", start)
        })?;
        first(&trace.0[launched], &trace.refusals(0, launched), start)?;
        let sent = trace.find(launched, &format!("open of its own URL {url}"), |e| {
            is(e, "openOwnURL", "url", url)
        })?;
        let entry = trace.find(sent, &format!("entry for {url}"), |e| {
            is(e, "entry", "url", url)
        })?;
        let event = &trace.0[entry];
        check(
            event["via"] == "openURLContexts" && event["connected"] == true,
            &format!(
                "{url} entered by {}, not scene(_:openURLContexts:) on the connected scene",
                event
            ),
        )?;
        let handled = trace.find(entry, &format!("handling of {url}"), |e| {
            is(e, "handled", "location", url)
        })?;
        then(&trace.0[handled], &trace.refusals(entry, handled + 1), url)?;
        let opened = trace.find(0, "open result", |e| is(e, "ownURLOpened", "url", url))?;
        check(
            trace.0[opened]["opened"] == true,
            &format!("the system reported it did not open {url}"),
        )
    })();
    let screenshot = finish(device, name, &trace, pid)?;
    result.map(|_| screenshot)
}

/// The app is launched with `location` as its launch argument.
fn cold(
    device: &mut Simulator,
    hello: &Product,
    name: &str,
    location: &str,
    expect: Expect,
) -> Result<PathBuf> {
    let waiting_for = format!("willConnectTo entry and handling of {location}");
    let (trace, pid) = observe(device, hello, &["--url", location], &waiting_for, |t| {
        t.iter().any(|e| is(e, "handled", "location", location))
    })?;
    let result = (|| {
        let entry = trace.find(0, "entry", |e| e["event"] == "entry")?;
        check(
            trace.0[entry]["via"] == "willConnectTo",
            &format!("the launch entered by {}", trace.0[entry]),
        )?;
        let handled = trace.find(entry, &format!("handling of {location}"), |e| {
            is(e, "handled", "location", location)
        })?;
        expect(&trace.0[handled], &trace.refusals(0, handled + 1), location)
    })();
    let screenshot = finish(device, name, &trace, pid)?;
    result.map(|_| screenshot)
}

/// The four checks that qualify the URL entry, each waiting on its logged events.
pub fn qualifying(device: &mut Simulator, hello: &Product, cases: &mut Vec<Value>) {
    let mut case = |name: &str, result: Result<PathBuf>| {
        let result = result.map(|_| ());
        named(name, result, cases);
    };
    let name = "running_refusal_then_self_opened_root_shows_hello";
    case(
        name,
        self_open(
            device,
            hello,
            name,
            UNKNOWN,
            refuses_by_name,
            ROOT,
            shows_hello,
        ),
    );
    let name = "running_root_then_self_opened_unknown_is_refused_by_name";
    case(
        name,
        self_open(
            device,
            hello,
            name,
            ROOT,
            shows_hello,
            UNKNOWN,
            refuses_by_name,
        ),
    );
    let name = "cold_launch_with_root_location_shows_hello";
    case(name, cold(device, hello, name, ROOT, shows_hello));
    let name = "cold_launch_with_unknown_location_is_refused_by_name";
    case(name, cold(device, hello, name, UNKNOWN, refuses_by_name));
}

/// What followed an outside open: the app's own entry and handling, or the system's confirmation.
enum Delivery {
    Handled {
        handled: Value,
        pid: i32,
        refusals: Vec<String>,
    },
    Confirmation(String),
}

/// Opens a URL from `simctl` and waits for the app's entry through `via` and its handling.
fn deliver(device: &mut Simulator, url: &str, via: &str) -> Result<Delivery> {
    let events = device.events()?;
    device.open_url(url)?;
    let until = Instant::now() + Duration::from_secs(20);
    let waiting_for = format!("{via} entry and handled event for {url}, or the system's alert");
    let (mut entered, mut refusals) = (false, Vec::new());
    loop {
        match events.next(until, &waiting_for)? {
            Seen::SystemAlert(alert) if alert.contains("Open in") => {
                return Ok(Delivery::Confirmation(alert))
            }
            Seen::SystemAlert(_) => {}
            Seen::Refusal(line) => refusals.push(line),
            Seen::App(event, pid) => {
                device.adopt(pid);
                if event["event"] == "entry" && event["via"] == via && event["url"] == url {
                    entered = true;
                } else if event["event"] == "handled" && event["location"] == url {
                    check(entered, &format!("{url} was handled without a {via} entry"))?;
                    return Ok(Delivery::Handled {
                        handled: event,
                        pid,
                        refusals,
                    });
                }
            }
        }
    }
}

/// One outside open. `before` launches the app first with these arguments; `None` opens it cold.
/// The confirmation is recorded in `limits`; a delivery is recorded there as a platform change,
/// and its handling is then checked like any case.
fn outside_open(
    device: &mut Simulator,
    hello: &Product,
    name: &str,
    before: Option<&[&str]>,
    url: &str,
    expect: Expect,
    limits: &mut Vec<Value>,
) -> Result<()> {
    if let Some(arguments) = before {
        let (tree, pid) = device.launch(hello, &format!("{name}.json"), arguments)?;
        let refusal = tree["sessions"][0]["refusal"] != "";
        if refusal != arguments.contains(&"--url") {
            device.stop(pid)?;
            return Err(format!(
                "the app did not start as the case requires: {tree}"
            ));
        }
    }
    let via = if before.is_some() {
        "openURLContexts"
    } else {
        "willConnectTo"
    };
    let delivery = deliver(device, url, via);
    let limit = format!("{name}_blocked_by_system_open_confirmation");
    match delivery {
        Ok(Delivery::Confirmation(alert)) => {
            let screenshot = device.screenshot(&format!("{limit}.png"))?;
            // A reboot dismisses the alert so that the next case starts without it.
            device.restart()?;
            eprintln!("{limit}: recorded platform limit; SpringBoard logged: {alert}");
            limits.push(json!({"name": limit, "url": url, "observed": "confirmation",
                "alert": alert, "screenshot": screenshot.strip_prefix(root()).unwrap_or(&screenshot)}));
            Ok(())
        }
        Ok(Delivery::Handled {
            handled,
            pid,
            refusals,
        }) => {
            let screenshot = device.screenshot(&format!("{name}.png"))?;
            device.stop(pid)?;
            let result = expect(&handled, &refusals, url);
            eprintln!("{limit}: platform change: simctl delivered {url} without a confirmation");
            limits.push(json!({"name": limit, "url": url, "observed": "delivered",
                "platformChanged": true, "handledAsExpected": result.is_ok(),
                "screenshot": screenshot.strip_prefix(root()).unwrap_or(&screenshot)}));
            result
        }
        Err(error) => {
            device.restart()?;
            Err(error)
        }
    }
}

/// The four `simctl openurl` cases, kept as a recorded platform limit.
pub fn outside_opens(
    device: &mut Simulator,
    hello: &Product,
    cases: &mut Vec<Value>,
) -> Vec<Value> {
    let rows: [(&str, Option<&[&str]>, &str, Expect); 4] = [
        (
            "running_refusal_then_root_url_shows_hello",
            Some(&["--url", UNKNOWN]),
            ROOT,
            shows_hello,
        ),
        (
            "running_root_then_unknown_url_is_refused_by_name",
            Some(&[]),
            UNKNOWN,
            refuses_by_name,
        ),
        (
            "cold_launch_by_root_url_shows_hello",
            None,
            ROOT,
            shows_hello,
        ),
        (
            "cold_launch_by_unknown_url_is_refused_by_name",
            None,
            UNKNOWN,
            refuses_by_name,
        ),
    ];
    let mut limits = Vec::new();
    for (name, before, url, expect) in rows {
        let result = outside_open(device, hello, name, before, url, expect, &mut limits);
        if result.is_err() {
            named(name, result, cases);
        }
    }
    limits
}
