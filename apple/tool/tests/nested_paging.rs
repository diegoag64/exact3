//! Windowed pagination through a UIKit scroller in both publications.
use exact_apple_tool::{
    build::{self, Options, Product},
    root, run,
    simulator::Simulator,
    strings, Result,
};
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::Path,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

#[test]
fn the_fixture_selects_uikit_scroll_reports() {
    let plan = contract::compile(include_str!("nested_paging/app.contract")).unwrap();
    assert!(exact_apple_tool::selection::reports(&plan));
    assert!(exact_apple_tool::selection::navigation_chrome(&plan));
}

#[test]
#[ignore = "uses loopback HTTP and XCTest on an owned simulator"]
fn nested_list_pages_to_completion() -> Result<()> {
    let out = root().join(format!("target/nested-paging-{}", std::process::id()));
    fs::create_dir_all(&out).map_err(|error| error.to_string())?;
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
    listener
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let origin = format!(
        "http://{}",
        listener.local_addr().map_err(|error| error.to_string())?
    );
    let template = include_str!("nested_paging/app.contract");
    let anchor = "http://127.0.0.1:1";
    assert_eq!(template.matches(anchor).count(), 1);
    // A symbol on the start screen selects the scroll-report companion in both
    // publications. The paging screen itself contains only text.
    let start = "            button \"Open records\" press=openRecords\n";
    assert_eq!(template.matches(start).count(), 1);
    let nested = template.replace(anchor, &origin).replacen(
        start,
        &format!("{start}            image \"symbol:sf/folder\" width=16 height=16\n"),
        1,
    );
    let direct = direct_list(&nested);
    let mut products = Vec::new();
    for (nested, source) in [(true, &nested), (false, &direct)] {
        let name = if nested {
            "nested-paging"
        } else {
            "nested-paging-direct"
        };
        let dir = out.join(name);
        fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        let path = dir.join("app.contract");
        fs::write(&path, source).map_err(|error| error.to_string())?;
        fs::write(dir.join("app.json"), include_str!("nested_paging/app.json"))
            .map_err(|error| error.to_string())?;
        for development in [true, false] {
            let options = Options {
                simulator: true,
                development,
                reference: false,
            };
            products.push((
                nested,
                development,
                build::build_app_from(options, name, &path)?,
            ));
        }
    }
    let observer = prepare_observer(&out)?;
    let mut device = Simulator::named(&format!("nested-paging-{}", std::process::id()))?;
    let mut failures = Vec::new();
    for (nested, development, product) in products {
        device.install(&product)?;
        let scenario = if nested { "nested" } else { "direct" };
        let walk = Walk {
            scenario,
            cold: "/records",
            url: "/records",
            development,
        };
        check_walk(
            &mut device,
            &product,
            &listener,
            &observer,
            &out,
            walk,
            &mut failures,
        );
    }
    device.delete()?;
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

#[derive(Clone, Copy)]
struct Walk {
    scenario: &'static str,
    cold: &'static str,
    url: &'static str,
    development: bool,
}

fn check_walk(
    device: &mut Simulator,
    product: &Product,
    listener: &TcpListener,
    observer: &[String],
    out: &Path,
    walk: Walk,
    failures: &mut Vec<String>,
) {
    let flavor = if walk.development {
        "development"
    } else {
        "release"
    };
    for mode in ["offset", "drag"] {
        let name = format!("{}-{flavor}-{mode}", walk.scenario);
        if let Err(error) = run_walk(
            device,
            product,
            listener,
            observer,
            out,
            walk,
            (mode, &name),
        ) {
            failures.push(format!("{name}: {error}"));
        }
    }
}

fn run_walk(
    device: &mut Simulator,
    product: &Product,
    listener: &TcpListener,
    observer: &[String],
    out: &Path,
    walk: Walk,
    (mode, name): (&str, &str),
) -> Result<()> {
    let file = device
        .documents(product)?
        .join(format!("paging-{mode}.json"));
    if file.is_file() {
        fs::remove_file(&file).map_err(|error| error.to_string())?;
    }
    let (stop, pending) = mpsc::channel();
    let server = listener.try_clone().map_err(|error| error.to_string())?;
    let server = thread::spawn(move || serve(&server, pending));
    let observed = if mode == "offset" {
        drive_offset(device, product, &file, walk)
    } else {
        let prefix = match walk.scenario {
            "nested" => "",
            "direct" => "Direct",
            "columns" => "Columns",
            "push" => "Push",
            "tab" => "Tab",
            "resize" => "Resize",
            _ => unreachable!("paging scenario has no XCTest"),
        };
        let flavor = if walk.development {
            "Development"
        } else {
            "Release"
        };
        let mut command = observer.to_vec();
        command.extend(strings(&[
            "-destination",
            &format!("platform=iOS Simulator,id={}", device.id),
            &format!("-only-testing:Observe/NestedPaging/test{prefix}{flavor}Drag"),
            "test-without-building",
        ]));
        run("xcodebuild", &command).map(drop)
    };
    let _ = stop.send(());
    let paths = server
        .join()
        .map_err(|_| "the paging server panicked")?
        .map_err(|error| error.to_string())?;
    let rows = samples(&file)?;
    let evidence = out.join(format!("{name}.json"));
    eprintln!(
        "{name}: {} next-page requests, {paths:?}; {}",
        paths.len().saturating_sub(1),
        evidence.display()
    );
    fs::write(
        &evidence,
        serde_json::to_vec_pretty(&json!({"requests": paths, "frames": rows})).unwrap(),
    )
    .map_err(|error| error.to_string())?;
    match (qualify(walk, mode, &paths, &rows), observed) {
        (Err(check), Err(input)) => Err(format!("{check}\n{input}").into()),
        (check, input) => check.and(input),
    }
}

fn direct_list(source: &str) -> String {
    let wrapper = "            column flex=1 min-height=0\n";
    let else_arm = "\n        else\n";
    assert_eq!(source.matches(wrapper).count(), 1);
    assert_eq!(source.matches(else_arm).count(), 1);
    let (before, body) = source.split_once(wrapper).unwrap();
    let (inside, after) = body.split_once(else_arm).unwrap();
    let inside = inside
        .lines()
        .map(|line| line.strip_prefix("  ").unwrap())
        .collect::<Vec<_>>();
    format!("{before}{}{else_arm}{after}", inside.join("\n"))
}

fn samples(file: &Path) -> Result<Vec<Value>> {
    match fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| error.to_string().into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(error) => Err(error.to_string().into()),
    }
}

fn drive_offset(device: &mut Simulator, product: &Product, file: &Path, walk: Walk) -> Result<()> {
    let pid = device.start(
        product,
        &[
            "--url",
            &format!("exact3://{}", walk.cold),
            "--placement",
            walk.scenario,
            "--tree",
            "paging.json",
            "--paging",
            "offset",
        ],
    )?;
    let until = Instant::now() + Duration::from_secs(8);
    let result = (|| {
        while Instant::now() < until {
            if samples(file)?.iter().any(|row| row["step"] == "end-5") {
                thread::sleep(Duration::from_millis(350));
                return Ok(());
            }
            thread::sleep(Duration::from_millis(20));
        }
        Err("the offset walk did not reach the end of the last page".into())
    })();
    device.stop(pid)?;
    result
}

fn at_end(row: &Value) -> bool {
    let offset = row["offset"].as_f64().unwrap_or(-1.0);
    let maximum = row["maximum"].as_f64().unwrap_or(0.0);
    maximum > 0.0 && (offset - maximum).abs() <= 0.5
}

fn qualify(walk: Walk, mode: &str, paths: &[usize], rows: &[Value]) -> Result<()> {
    let final_frame = rows.last().ok_or("the app recorded no frames")?;
    if paths != [1, 2, 3, 4] {
        return Err(format!(
            "expected requests [1, 2, 3, 4], received {paths:?}, final frame {final_frame}"
        )
        .into());
    }
    if final_frame["mounted"] != true
        || final_frame["nodePresent"] != true
        || final_frame["sameView"] != true
        || final_frame["follows"] != true
        || final_frame["chromeScroll"] != final_frame["node"]
        || final_frame["url"] != walk.url
        || final_frame["loading"] != true
        || final_frame["refusal"] != ""
    {
        return Err(
            format!("the original named list must remain addressable: {final_frame}").into(),
        );
    }
    let shows = |row: &Value, text| {
        row["visibleRows"]
            .as_array()
            .is_some_and(|visible| visible.contains(&json!(text)))
    };
    // A drag can still be moving when a reply grows the native rail.
    let mut presented = rows.iter();
    for text in ["Record B", "Record C", "Record D", "Record E"] {
        if !presented.any(|row| shows(row, text)) {
            return Err(format!("the walk never presented {text} in order").into());
        }
    }
    if !rows.iter().any(|row| at_end(row) && shows(row, "Record E")) {
        return Err("the last row is absent from the final native end".into());
    }
    if mode == "offset" {
        for count in 2..=5 {
            if !rows
                .iter()
                .any(|row| row["step"] == format!("end-{count}") && at_end(row))
            {
                return Err(
                    format!("setContentOffset did not reach the end of {count} rows").into(),
                );
            }
        }
    }
    if walk.scenario == "resize" {
        let before = final_frame["before"][1]
            .as_f64()
            .ok_or("missing initial rail")?;
        let after = final_frame["after"][1]
            .as_f64()
            .ok_or("missing grown rail")?;
        if final_frame["before"][0] != 250
            || final_frame["after"][0] != 250
            || (after - before - 60.0).abs() > 0.5
        {
            return Err(format!(
                "expected a 60-point rail change at the held offset: {final_frame}"
            )
            .into());
        }
    }
    Ok(())
}

fn prepare_observer(out: &Path) -> Result<Vec<String>> {
    let project = out.join("Observe.xcodeproj");
    fs::create_dir_all(project.join("xcshareddata/xcschemes"))
        .map_err(|error| error.to_string())?;
    let reference = root().join("apple/tool/tests/dialog_access/Observe.xcodeproj");
    for file in ["project.pbxproj", "xcshareddata/xcschemes/Observe.xcscheme"] {
        fs::copy(reference.join(file), project.join(file)).map_err(|error| error.to_string())?;
    }
    fs::write(
        out.join("Observe.swift"),
        include_str!("nested_paging/Observe.swift"),
    )
    .map_err(|error| error.to_string())?;
    let common = strings(&[
        "-project",
        project.to_str().unwrap(),
        "-scheme",
        "Observe",
        "-derivedDataPath",
        out.join("derived").to_str().unwrap(),
        "-parallel-testing-enabled",
        "NO",
        "-jobs",
        "8",
        "ARCHS=arm64",
        "CODE_SIGNING_ALLOWED=NO",
    ]);
    let mut command = common.clone();
    command.extend(strings(&[
        "-destination",
        "generic/platform=iOS Simulator",
        "-quiet",
        "build-for-testing",
    ]));
    run("xcodebuild", &command)?;
    Ok(common)
}

fn serve(listener: &TcpListener, pending: mpsc::Receiver<()>) -> std::io::Result<Vec<usize>> {
    let mut received = Vec::new();
    while matches!(pending.try_recv(), Err(mpsc::TryRecvError::Empty)) {
        let mut socket = match listener.accept() {
            Ok((socket, _)) => socket,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(5));
                continue;
            }
            Err(error) => return Err(error),
        };
        socket.set_nonblocking(false)?;
        socket.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut line = String::new();
        let mut request = BufReader::new(&socket);
        request.read_line(&mut line)?;
        let page = line
            .split_ascii_whitespace()
            .nth(1)
            .and_then(|path| path.strip_prefix("/batches/"))
            .and_then(|page| page.parse::<usize>().ok())
            .ok_or_else(|| std::io::Error::other(format!("unexpected HTTP request {line:?}")))?;
        while line != "\r\n" {
            line.clear();
            if request.read_line(&mut line)? == 0 {
                return Err(std::io::Error::other(
                    "the paging request ended in its headers",
                ));
            }
        }
        received.push(page);
        let record = |key, title| json!({"key": key, "title": title});
        let rows = match page {
            1 => vec![record(1, "Record A"), record(2, "Record B")],
            2 => vec![record(3, "Record C")],
            3 => vec![record(4, "Record D")],
            4 => vec![record(5, "Record E")],
            _ => vec![],
        };
        if page == 1 {
            thread::sleep(Duration::from_millis(250));
        }
        let body = json!({"records": rows, "done": page >= 4}).to_string();
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )?;
    }
    Ok(received)
}

#[cfg(exact_native)]
#[path = "nested_paging/engine.rs"]
mod engine;

#[path = "nested_paging/placements.rs"]
mod placements;
