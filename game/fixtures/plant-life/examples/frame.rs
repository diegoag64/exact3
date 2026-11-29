//! The garden's pinned frames as a held page draws them, drawn natively: a
//! session made from the facts, the catalogue and the records a page's bake
//! wrote, with the page's arguments and seed; its art shelved; its view
//! attached at the size and ratio the page attached it at; its art arrived an
//! advance and an upload at a time; the frame that shows it arrived; the view
//! resized to where the page's layout settled; and the opening, night and storm
//! frames, an uninterrupted native replay of the grown garden, and twilight, rain
//! and snow, followed by the overview. Each encoded frame is written for the browser check to compare
//! with the page's.
//!
//! `cargo run -p exact-game-plant-life --example frame -- <assets> <width> <height> <ratio> <width> <height> <ratio> <first> <opening> <night> <storm> <grown> <twilight> <rain> <snow> <overview> [<twilight change> <storm change>]`
#![forbid(unsafe_code)]

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use exact_game_core::{data, Inbound, InputEvent, InputKind, Player, ViewId};
    use exact_game_plant_life::Command;
    use exact_game_session::Session;
    use std::path::Path;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let [assets, width, height, ratio, w, h, r, first, opening, night, storm, grown, twilight, rain, snow, overview, changes @ ..] =
        &args[..]
    else {
        panic!("give the assets a page's bake wrote, the view's width, height and ratio as attached and as settled, and where to write each frame");
    };
    let changes = match changes {
        [] => None,
        [twilight, storm] => Some((twilight, storm)),
        _ => panic!("supply both dark transition paths"),
    };
    let number = |s: &String| s.parse::<f32>().expect("a number");
    let assets = Path::new(assets);
    let read = |name: &str| std::fs::read(assets.join(name)).expect("a file the bake wrote");
    let looks = match std::fs::read(assets.parent().expect("the page directory").join("looks")) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => panic!("the page's look part cannot be read: {error}"),
    };
    let start = || {
        setup::start(
            read,
            looks.as_deref(),
            [number(width), number(height), number(ratio)],
        )
    };
    let write = |path: &String, s: &mut Session| {
        let (frame, _) = s.frame(ViewId(0), 1.0).expect("a frame");
        std::fs::write(path, exact_gpu_device::encode(&frame)).expect("the frame is written");
    };
    let resize = |s: &mut Session| {
        if [w, h, r] != [width, height, ratio] {
            s.resize(ViewId(0), [number(w), number(h)], number(r))
                .expect("the view is resized");
        }
    };
    let mut s = start();
    write(first, &mut s);
    resize(&mut s);
    write(opening, &mut s);
    let away = |s: &mut Session, ticks: u64| {
        s.input(InputEvent {
            at: s.next_tick().expect("the garden's next tick"),
            player: Player(0),
            kind: InputKind::Message(Inbound {
                topic: exact_game_plant_life::COMMAND.into(),
                payload: data::encode(&Command::Away(ticks)),
            }),
        })
        .expect("the time away is queued");
        s.advance(1).expect("the time away is applied");
    };
    away(&mut s, 500 * 30);
    s.frame(ViewId(0), 1.0)
        .expect("the post-advance frame is presented");
    write(night, &mut s);
    let mut s = start();
    s.frame(ViewId(0), 1.0)
        .expect("the first frame is presented");
    resize(&mut s);
    s.frame(ViewId(0), 1.0)
        .expect("the opening frame is presented");
    away(&mut s, 5_416 * 30);
    if let Some((_, path)) = changes {
        write(path, &mut s);
    } else {
        s.frame(ViewId(0), 1.0).expect("the post-advance frame");
    }
    write(storm, &mut s);
    let mut s = start();
    s.frame(ViewId(0), 1.0).expect("the first frame");
    resize(&mut s);
    s.frame(ViewId(0), 1.0).expect("the opening frame");
    replay::grown(&mut s);
    write(grown, &mut s);
    for (path, ticks, weather) in [
        (twilight, 7_210, exact_game_plant_life::Sky::Clear),
        (rain, 19_000, exact_game_plant_life::Sky::Rain),
        (snow, 40_050, exact_game_plant_life::Sky::Snow),
    ] {
        let mut s = start();
        s.frame(ViewId(0), 1.0).expect("the first frame");
        resize(&mut s);
        s.frame(ViewId(0), 1.0).expect("the opening frame");
        away(&mut s, ticks);
        s.read(|sim| {
            assert_eq!(
                sim.world().resource::<exact_game_plant_life::Weather>().sky,
                weather
            )
        })
        .unwrap();
        if let Some((change, _)) = changes.filter(|_| path == twilight) {
            write(change, &mut s);
        } else {
            s.frame(ViewId(0), 1.0).expect("the post-advance frame");
        }
        write(path, &mut s);
    }
    let mut s = start();
    s.frame(ViewId(0), 1.0).expect("the first frame");
    resize(&mut s);
    s.frame(ViewId(0), 1.0).expect("the opening frame");
    for kind in [
        InputKind::Pressed("overview".into()),
        InputKind::Released("overview".into()),
    ] {
        s.input(InputEvent {
            at: s.next_tick().unwrap(),
            player: Player(0),
            kind,
        })
        .unwrap();
    }
    s.advance(1).unwrap();
    s.frame(ViewId(0), 1.0).expect("the overview after advance");
    write(overview, &mut s);
}

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
#[path = "frame/replay.rs"]
mod replay;

#[cfg(not(target_arch = "wasm32"))]
#[path = "frame/setup.rs"]
mod setup;
