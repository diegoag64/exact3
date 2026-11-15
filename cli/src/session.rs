//! `exact-session <app> <dir>`: the resident session for the app directory `app`, keeping
//! its state under `dir`, as `exact open` starts it. It prints one line, `ready` once it
//! answers on its socket, `attached` when a session already does, or the reason it could
//! not start, and then runs until a client closes it.
use std::io::Write;
use std::path::PathBuf;

fn main() {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [app, dir] = args.as_slice() else {
        println!("usage: exact-session <app> <dir>");
        std::process::exit(2);
    };
    let app = app.clone();
    let started = exact_session::start(dir, move || exact_session::interim(&app));
    let (line, handle) = match started {
        Ok(exact_session::Started::New(handle)) => ("ready".to_string(), Some(handle)),
        Ok(exact_session::Started::Attached) => ("attached".to_string(), None),
        Err(e) => (format!("refused: {e}"), None),
    };
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
    match handle {
        Some(handle) => handle.join(),
        None if line == "attached" => {}
        None => std::process::exit(1),
    }
}
