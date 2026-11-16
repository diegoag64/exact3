use super::*;

fn class(args: &[&str]) -> exact_diag::Class {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    operation(&args).unwrap_err().class()
}

#[test]
fn a_wrong_command_is_usage() {
    use exact_diag::Class::Usage;
    assert_eq!(class(&[]), Usage);
    assert_eq!(class(&["build", "watch"]), Usage);
    assert_eq!(class(&["build", "device", "fast"]), Usage);
    assert_eq!(class(&["deploy", "device"]), Usage);
}
