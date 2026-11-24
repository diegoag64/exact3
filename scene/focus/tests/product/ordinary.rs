use exact_engine_host::Host;
use exact_kernel::Kernel;
use exact_scene::{Acknowledgement, Facts, Revision, Snapshot};

pub struct Publisher(Host, Snapshot);

impl Publisher {
    pub fn new() -> Self {
        Self(Host::new(7).unwrap(), Snapshot::default())
    }

    pub fn next(&mut self, kernel: &Kernel) -> (Revision, Vec<u8>) {
        let revision = self.0.next(kernel, &Facts::default()).unwrap().unwrap();
        self.1.apply(&revision).unwrap();
        (revision, vec![])
    }

    pub fn acknowledge(&mut self, ack: Acknowledgement) {
        assert_eq!(self.0.acknowledge(ack), exact_engine_api::Verdict::Accepted);
    }
}
