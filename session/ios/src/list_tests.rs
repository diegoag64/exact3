//! The list fixture's walk (`apps/apple-list`), the same records sent to the session's engine
//! and to the iOS host: open; scroll to the end three times, each asking the next page once;
//! the last page asks nothing; type, then the clock short of the debounce (nothing asked) and
//! past it (one search). Engine and iOS agree at every step. Seeded, the development host lends
//! the machine's clock, and the debounce fires on wall time before the clock reaches it.
use super::*;
use exact_session_host::{Completion as Reply, ScrollMotion, Through};
use std::time::Duration;

fn asked(
    host: &mut dyn Host,
) -> Result<Vec<exact_session_host::Work<exact_engine_api::CapabilityInfo>>, String> {
    match host.send(Record::Requests).result {
        Ok(Answered::Requests(work)) => Ok(work),
        other => Err(format!("requests: {other:?}")),
    }
}
fn urls(host: &mut dyn Host) -> Result<Vec<String>, String> {
    Ok(asked(host)?.into_iter().map(|w| w.url).collect())
}
fn answer(host: &mut dyn Host, app: &Path, url: &str, file: &str) -> Result<(), String> {
    let work = asked(host)?
        .into_iter()
        .find(|w| w.url == url)
        .ok_or(format!("{url} was not asked"))?;
    let body = fs::read(app.join("data").join(file)).map_err(|e| e.to_string())?;
    let reply = Reply::Response {
        status: 200,
        headers: vec![],
        body,
    };
    match host
        .send(Record::Reply {
            capability: work.capability,
            reply,
        })
        .result
    {
        Ok(Answered::Replied(exact_session_host::Verdict::Accepted)) => Ok(()),
        other => Err(format!("answer {url}: {other:?}")),
    }
}
fn texts(host: &mut dyn Host, id: &str) -> Result<Vec<String>, String> {
    match host.send(Record::Texts(id.into())).result {
        Ok(Answered::Texts(t)) => Ok(t),
        other => Err(format!("show {id}: {other:?}")),
    }
}

/// Each step's outstanding requests and the list's state line, as the host answers them.
fn walk(host: &mut dyn Host, app: &Path, platform: bool) -> Result<Vec<String>, String> {
    let page = |n: u32| format!("https://list.example/rows/{n}");
    let mut steps = vec![];
    let mut step = |name: &str, host: &mut dyn Host| -> Result<(), String> {
        steps.push(format!(
            "{name}: {:?} {:?}",
            urls(host)?,
            texts(host, "state")?
        ));
        Ok(())
    };
    match host.send(Record::Open("/".into())).result {
        Ok(Answered::Opened(Ok(url))) if url == "/" => {}
        other => return Err(format!("open: {other:?}")),
    }
    step("open", host)?;
    answer(host, app, &page(1), "page-1.json")?;
    for n in 2..=5 {
        let scrolled = host.send(Record::Scroll {
            test_id: "rows".into(),
            motion: ScrollMotion::End,
        });
        let Ok(Answered::Scrolled { position, through }) = scrolled.result else {
            return Err(format!("scroll {n}: {:?}", scrolled.result));
        };
        // The maximum is the engine's f32 layout; UIKit aligns the offset to the pixel grid.
        let end = (position.offset - position.maximum).abs()
            <= position.maximum.abs() * f64::from(f32::EPSILON);
        if platform && (through != Through::Platform || !end) {
            return Err(format!(
                "scroll {n} on the platform: {position:?} {through:?}"
            ));
        }
        step(&format!("scroll to the end {n}"), host)?;
        let asked = urls(host)?;
        if n == 5 {
            if !asked.is_empty() {
                return Err(format!("the last page asked {asked:?}"));
            }
            break;
        }
        if asked != [page(n)] {
            let state = texts(host, "state")?;
            return Err(format!(
                "scroll {n} asked {asked:?} at {position:?}, state {state:?}"
            ));
        }
        answer(host, app, &page(n), &format!("page-{n}.json"))?;
    }
    if texts(host, "state")? != ["160|5|true|4"] {
        return Err(format!("state {:?}", texts(host, "state")?));
    }
    let typed = host.send(Record::Type {
        test_id: "search".into(),
        text: "a".into(),
    });
    if typed.result.is_err() {
        return Err(format!("type: {:?}", typed.result));
    }
    // A development clock does not move with the machine's.
    std::thread::sleep(Duration::from_millis(400));
    for (by, want) in [
        (299.0, vec![]),
        (1.0, vec!["https://list.example/search/a".to_string()]),
    ] {
        match host.send(Record::Clock { by_ms: Some(by) }).result {
            Ok(Answered::Clocked { .. }) => {}
            other => return Err(format!("clock +{by}: {other:?}")),
        }
        step(&format!("clock +{by}"), host)?;
        if urls(host)? != want {
            return Err(format!("clock +{by} asked {:?}", urls(host)?));
        }
    }
    Ok(steps)
}

fn ios(session: &str, app: &Path, root: &Path, seed: &str) -> Ios {
    let mut host = Ios::launch(session, app, root).unwrap();
    if !seed.is_empty() {
        host.device.as_mut().unwrap().stop(host.pid).unwrap();
        host.pid = 0;
        host.stream = None;
        fs::remove_file(&host.socket).unwrap();
        host.start_with(seed).unwrap();
    }
    host
}

#[test]
#[ignore = "leases a simulator and runs the list fixture on the development host"]
fn the_list_walk_agrees_on_the_engine_and_ios_and_a_live_development_clock_is_refused() {
    let root = PathBuf::from(format!("/tmp/ex3-list-{}", std::process::id()));
    let app = resident_tests::stage_app(
        &exact_apple_tool::root().join("apps/apple-list"),
        root.join("app"),
    );
    let mut engine =
        exact_session_host_interim::Interim::launch(&app, &root.join("engine")).unwrap();
    let on_engine = walk(&mut engine, &app, false);
    let _ = engine.send(Record::Close);
    let mut host = ios(&format!("list-{}", std::process::id()), &app, &root, "");
    let on_ios = walk(&mut host, &app, true);
    let _ = host.send(Record::Close);
    eprintln!("engine: {on_engine:#?}\nios: {on_ios:#?}");
    assert_eq!(on_engine, on_ios, "engine and iOS agree at every step");
    assert_eq!(on_ios.as_ref().map(Vec::len), Ok(7));
    let mut lossy = ios(
        &format!("list-lossy-{}", std::process::id()),
        &app,
        &root,
        "uses-core-scroll-target",
    );
    let refused = walk(&mut lossy, &app, true);
    let _ = lossy.send(Record::Close);
    assert!(refused.unwrap_err().starts_with("scroll 2 asked [] at "));
    let mut seeded = ios(
        &format!("list-live-{}", std::process::id()),
        &app,
        &root,
        "live-clock",
    );
    let refused = walk(&mut seeded, &app, true);
    let _ = seeded.send(Record::Close);
    eprintln!("seeded live-clock: {refused:?}");
    assert_eq!(
        refused.unwrap_err(),
        "clock +299 asked [\"https://list.example/search/a\"]"
    );
    let _ = fs::remove_dir_all(&root);
}
