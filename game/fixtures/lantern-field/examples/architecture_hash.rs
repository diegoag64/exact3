fn main() {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    if arguments.len() != 2 || arguments[0] != "write" && arguments[0] != "run" {
        eprintln!("usage: architecture_hash <write|run> <drive-file>");
        std::process::exit(2);
    }
    if arguments[0] == "write" {
        std::fs::write(
            &arguments[1],
            exact_game_lantern_field::architecture_drive(),
        )
        .expect("write encoded drive");
        return;
    }
    let bytes = std::fs::read(&arguments[1]).expect("read encoded drive");
    let hashes = exact_game_scenario::drive::<exact_game_lantern_field::LanternField>(&bytes)
        .expect("run encoded drive");
    for hash in hashes {
        println!(
            "{} {:#018x} {:#018x}",
            hash.tick.0, hash.world, hash.emitted
        );
    }
}
