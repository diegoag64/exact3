use super::*;

fn class(args: &[&str]) -> exact_diag::Class {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    operation(&args).unwrap_err().class()
}

/// A core product is not the engine-free reference app, and its pair is two builds: each
/// combination is refused by the options it names, before anything is built.
#[test]
fn a_core_build_refuses_the_options_it_cannot_combine() {
    let refused = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        match operation(&args).unwrap_err() {
            Failure::Usage(_, message) => message,
            other => panic!("{other:?}"),
        }
    };
    for (args, named) in [
        (
            ["build", "device", "reference", "core"],
            ["reference", "core"],
        ),
        (
            ["build", "device", "core-seed", "reference"],
            ["reference", "core-seed"],
        ),
        (
            ["build", "simulator", "reference", "core"],
            ["reference", "core"],
        ),
        (
            ["build", "device", "core", "core-seed"],
            ["core", "core-seed"],
        ),
    ] {
        let message = refused(&args);
        assert!(named.iter().all(|name| message.contains(name)), "{message}");
    }
}

#[test]
fn a_wrong_command_is_usage() {
    use exact_diag::Class::Usage;
    assert_eq!(class(&[]), Usage);
    assert_eq!(class(&["build", "watch"]), Usage);
    assert_eq!(class(&["build", "device", "fast"]), Usage);
    assert_eq!(class(&["deploy", "device"]), Usage);
}
