use super::*;

struct Background(bool);

impl DataSource for Background {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }

    fn background(&mut self, _: &exact_runner::Store) -> Option<exact_runner::Request> {
        std::mem::take(&mut self.0)
            .then(|| exact_runner::Request::continuation(exact_runner::BACKGROUND))
    }
}

impl TicketHistory for Background {
    fn finished_ticket(&mut self, _: Ticket, _: Verdict) {}
    fn ticket_verdict(&self, _: Ticket) -> Option<Verdict> {
        None
    }
    #[cfg(exact_app_calls)]
    fn keep_finished_tickets(&self) -> bool {
        false
    }
    #[cfg(exact_app_calls)]
    fn visit_ticket(&self) {}
}

impl Answering for Background {
    const CALLS: bool = false;
    type Clock = Clockless;

    fn fresh() -> Self {
        Self(true)
    }
    fn issued(&mut self, _: &RequestOut, _: &Capability) -> bool {
        false
    }
    fn released(&mut self) -> Vec<Call<Capability>> {
        vec![]
    }
    fn land(&mut self, _: &Plan, _: Ticket, reply: Reply) -> Result<Outcome, String> {
        http(reply)
    }
    fn wrote(_: &mut Runner<Self>, _: Verdict, _: &mut Vec<Write>) {}
}

struct Fixed;

impl Platform for Fixed {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: 40.,
            height: size,
            baseline: size,
        }
    }
}

#[test]
fn a_selected_reply_collector_releases_background_work_without_a_request_link() {
    let plan = contract::compile("component App\n  view\n    text \"Ready\"\n")
        .unwrap()
        .encode();
    assert!(Interim::required_links(&plan).unwrap().requests.is_none());
    let links =
        SelectedLinks::from_registry(Links::CORE.into(), Some(ReplyEntry::LINKED), None, None);
    let mut engine = Calling(
        Interim::<Background>::calling_with_input(
            &plan,
            7,
            Box::new(Fixed),
            DEFAULT_VIEWPORT,
            links,
            Interim::select_input::<false>(Interim::host_input::<false>()),
        )
        .unwrap(),
    );
    engine.open("/").unwrap();
    let work = engine.take_work();
    assert_eq!(
        work.len(),
        1,
        "the collector must release the background round"
    );
    assert_eq!(work[0].target, "background");
    assert!(engine.take_work().is_empty(), "the round is released once");
}
