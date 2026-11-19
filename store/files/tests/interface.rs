use exact_store_files::{FileLayer, FileNumber, FileRequests, Refusal};

struct Host {
    hide_refusal: bool,
}

impl FileLayer for Host {
    fn len(&mut self, _: FileNumber) -> Result<u64, Refusal> {
        Err(Refusal::NotFound)
    }

    fn read(&mut self, _: FileNumber, _: u64, _: &mut [u8]) -> Result<(), Refusal> {
        Err(Refusal::ShortRead)
    }

    fn write(&mut self, _: FileNumber, _: u64, _: &[u8]) -> Result<(), Refusal> {
        Err(Refusal::NoSpace)
    }

    fn truncate(&mut self, _: FileNumber, _: u64) -> Result<(), Refusal> {
        Err(Refusal::Host("resize refused".into()))
    }

    fn flush(&mut self, _: FileNumber) -> Result<(), Refusal> {
        if self.hide_refusal {
            return Ok(());
        }
        Err(Refusal::Host("flush refused".into()))
    }
}

impl FileRequests for Host {
    fn needed(&self) -> &[FileNumber] {
        &[2]
    }

    fn finished(&self) -> &[FileNumber] {
        &[3]
    }
}

fn handshake(host: &mut (impl FileLayer + FileRequests)) -> bool {
    host.needed() == [2]
        && host.finished() == [3]
        && host.len(2) == Err(Refusal::NotFound)
        && host.read(2, 1, &mut [0]) == Err(Refusal::ShortRead)
        && host.write(2, 1, &[0]) == Err(Refusal::NoSpace)
        && host.truncate(2, 1) == Err(Refusal::Host("resize refused".into()))
        && host.flush(2) == Err(Refusal::Host("flush refused".into()))
}

#[test]
fn seeded_hidden_refusal_fails_the_handshake() {
    assert!(handshake(&mut Host {
        hide_refusal: false
    }));
    assert!(!handshake(&mut Host { hide_refusal: true }));
}
