#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

mod search;
pub use search::*;

#[cfg(test)]
mod tests {
    use super::*;
    use exact_model::fixtures::Fixture;
    use exact_model::*;

    // This adapter reconstructs wire-visible metadata in a dependent crate.
    // It cannot call a capability constructor.
    struct WireDoor(Model<Fixture>);
    impl DoorSubject for WireDoor {
        fn step(&mut self, command: Command) -> Response {
            let command = Command::from_text(&command.to_text()).expect("command wire");
            let mut response = self.0.step(command);
            let records = parse_trace(&trace_text(&self.0.records())).expect("trace wire");
            response.records = vec![records.last().expect("input record").clone()];
            response.observation = self.observe();
            response
        }
        fn observe(&self) -> Observation {
            let mut observation = self.0.observe();
            for view in &mut observation.capabilities {
                let c = &view.work.identity;
                view.work.identity = CapabilityInfo {
                    ticket: c.ticket,
                    session: c.session,
                    generation: c.generation,
                    owner: c.owner,
                    kind: c.kind,
                };
            }
            observation.requests =
                parse_requests(&request_text(&observation.requests)).expect("request wire");
            observation
        }
        fn records(&self) -> Vec<Record> {
            parse_trace(&trace_text(&self.0.records())).expect("trace wire")
        }
        fn state_key(&self) -> Vec<u8> {
            self.0.state_key()
        }
    }

    #[test]
    fn owned_transport_values_support_an_independent_adapter() {
        let schedule = Schedule::from_text(include_str!("../../model/golden/mutation.schedule"))
            .expect("golden");
        assert_eq!(
            replay(
                &|mode| WireDoor(Model::new(Fixture::MutationRefetch, 100, mode)),
                &schedule
            ),
            None
        );
    }

    #[test]
    fn finite_exhaustion_reports_the_reached_bound() {
        let app = Fixture::Overlap;
        let result = exhaustive(&|mode| Model::new(app, 100, mode), app, 1);
        assert_eq!(result.failure, None);
        assert_eq!(result.bound, 1);
        assert!(result.states > 1);
        assert!(result.transitions >= result.states - 1);
    }
}
