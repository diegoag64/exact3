use super::*;

/// Lets recovery retain its instance without retaining the closed logical device.
pub(crate) struct ReopenInstance {
    instance: Rc<Instance>,
    #[cfg(all(test, feature = "surface-tests"))]
    trace: Rc<RefCell<crate::trace::Trace>>,
}

impl Context {
    pub fn reopen_instance(&self) -> ReopenInstance {
        ReopenInstance {
            instance: self.instance.clone(),
            #[cfg(all(test, feature = "surface-tests"))]
            trace: self.trace.clone(),
        }
    }
}

impl ReopenInstance {
    pub fn open<M: crate::Mode>(
        &self,
        timeline: bool,
        requested: Capabilities,
    ) -> std::result::Result<Rc<Context>, String> {
        #[cfg(all(test, feature = "surface-tests"))]
        {
            let mut trace = self.trace.borrow_mut();
            if let Some(b) = &mut trace.boundary {
                b.reopened_after_destroy = Some(b.destroyed_device);
            }
            if let Some(e) = trace.fire(Point::Reopen) {
                crate::trace::injected();
                if let Some(b) = &mut trace.boundary {
                    b.returned(Point::Reopen, e);
                }
                return Err(format!("open Vulkan device: {e:?}"));
            }
        }
        Context::on_instance::<M>(self.instance.clone(), timeline, requested)
    }
}
