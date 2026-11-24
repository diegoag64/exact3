use exact_kernel::Kernel;
use exact_scene::{Acknowledgement, Facts, Revision};
use exact_scene_focus::{find, Applied, Query, Target};

pub struct Publisher(exact_scene_focus::Publisher, Applied);

impl Publisher {
    pub fn new() -> Self {
        Self(exact_scene_focus::Publisher::new(7, 1).unwrap(), Applied::default())
    }

    pub fn next(&mut self, kernel: &Kernel) -> (Revision, Vec<u8>) {
        let publication = self.0.publish(kernel, &Facts::default()).unwrap().unwrap();
        self.1.apply(&publication).unwrap();
        if let Some(key) = kernel.find_first_by_test_id("button") {
            let node = kernel.node_by_key(key).unwrap();
            if node.props.contains(exact_kernel::PropId::TabIndex) {
                let target = u64::from(node.id) | (u64::from(node.key.generation) << 32);
                assert_eq!(
                    find(&self.1, Query::First, |_| true),
                    Ok(Some(Target::Mounted(target)))
                );
            }
        }
        (publication.scene, publication.focus)
    }

    pub fn acknowledge(&mut self, ack: Acknowledgement) {
        self.0.acknowledge(&ack).unwrap();
    }
}
