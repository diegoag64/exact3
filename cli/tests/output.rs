//! Printing the envelope: a reader that has gone away is not a failure of
//! the command, but any other failure to print is an environment error with
//! its record on stderr.

use std::io::{self, Write};

struct Failing(io::ErrorKind);

impl Write for Failing {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::from(self.0))
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn version() -> exact_op::Envelope {
    exact_cli::run(&["version".to_string()], std::path::Path::new("."))
}

#[test]
fn a_full_disk_is_an_environment_error_on_stderr() {
    for json in [false, true] {
        let mut err = Vec::new();
        let code = exact_cli::emit(
            &version(),
            json,
            &mut Failing(io::ErrorKind::StorageFull),
            &mut err,
        );
        let err = String::from_utf8(err).unwrap();
        assert_eq!(code, 3, "{err}");
        assert!(err.contains("cli.output-failed"), "{err}");
    }
}

#[test]
fn a_closed_pipe_keeps_the_verdict() {
    let mut err = Vec::new();
    let code = exact_cli::emit(
        &version(),
        false,
        &mut Failing(io::ErrorKind::BrokenPipe),
        &mut err,
    );
    assert_eq!((code, err.len()), (0, 0));
}

#[test]
fn a_printed_envelope_keeps_its_code() {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(exact_cli::emit(&version(), true, &mut out, &mut err), 0);
    let printed: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(printed["verdict"], "pass");
}
