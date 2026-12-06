//! Records a turn from device callbacks and checks each recorded tick on the proof's hosts.
#![forbid(unsafe_code)]

// An Android build links neither the page's crates nor the scenario drive:
// there this example's main says so and fails.
#[cfg(not(target_os = "android"))]
use exact_game_core::{data, Tick};
#[cfg(not(target_os = "android"))]
use exact_game_greybox::{bindings, Args, Greybox, IDENTITY, SEED};
#[cfg(not(target_os = "android"))]
use exact_game_scenario::{Drive, DriveInput, DrivePin, History};
#[cfg(not(target_os = "android"))]
use exact_game_web::{devices, Session};

#[cfg(not(target_os = "android"))]
fn record() -> Drive {
    let mut host = Session::new(1, 0);
    host.bytes = data::encode(&Args::default());
    host.bytes.extend(SEED.to_le_bytes());
    assert_eq!(host.make::<Greybox>(), 0);
    assert_eq!(devices::install(&mut host, bindings()), 0);
    assert_eq!(devices::lock(&mut host, true), 0);
    let _recording = host.shared().read(|s| s.record_inputs()).unwrap();
    let mut drive = Drive {
        arguments: data::encode(&Args::default()),
        seed: SEED,
        identity: IDENTITY,
        inputs: vec![],
        pins: vec![],
    };
    for (at, delta) in [[100.0, 0.0], [-12.5, 4.5], [0.0, 0.0]]
        .into_iter()
        .enumerate()
    {
        for _ in 0..2 {
            assert_eq!(devices::motion(&mut host, delta.map(|v| v / 2.0)), 0);
        }
        assert_eq!(host.advance(1), 0);
        let log = host.shared().read(|s| s.inputs_queued(0)).unwrap().unwrap();
        drive.inputs = log
            .into_iter()
            .map(|(enqueue, event)| DriveInput { enqueue, event })
            .collect();
        drive.pins.push(DrivePin {
            tick: Tick(at as u64 + 1),
            input_cursor: drive.inputs.len() as u64,
        });
    }
    drive
}

#[cfg(not(target_os = "android"))]
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [mode, path] = args.as_slice() else {
        panic!("give the history and the drive path")
    };
    if mode == "write" {
        std::fs::write(path, record().encode()).unwrap();
        return;
    }
    let history = if mode == "run" {
        History::Uninterrupted
    } else {
        History::named(mode).expect("a drive history")
    };
    let hashes =
        exact_game_scenario::drive_history::<Greybox>(&std::fs::read(path).unwrap(), history)
            .unwrap();
    assert_eq!(
        hashes.iter().map(|h| h.world).collect::<Vec<_>>(),
        [
            0x6e04_310e_3156_9fef,
            0x668e_c14e_c60b_f73b,
            0x0568_2cec_1bac_6f45
        ]
    );
    for hash in hashes {
        println!(
            "{} {:#018x} {:#018x}",
            hash.tick.0, hash.world, hash.emitted
        );
    }
}

#[cfg(target_os = "android")]
fn main() {
    eprintln!("unsupported on android");
    std::process::exit(1);
}
