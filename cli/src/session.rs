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
    let web_app = app.clone();
    let hosts = exact_session::Hosts::default().with(
        "web",
        Box::new(move |dir| {
            let parent = dir
                .parent()
                .ok_or("The web host needs a session directory")?;
            Ok(Box::new(exact_session_web::Web::launch(
                &web_app, parent, "web",
            )?))
        }),
    );
    let ios_app = app.clone();
    let hosts = hosts.with(
        "ios",
        Box::new(move |dir| {
            let session = dir
                .parent()
                .ok_or("the iOS directory needs a session parent")?;
            let id = exact_session::id(session).map_err(|e| e.to_string())?;
            Ok(Box::new(exact_session_ios::Ios::launch(&id, &ios_app, dir)?) as _)
        }),
    );
    let started = exact_session::start_with(dir, move || exact_session::interim(&app), hosts);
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
