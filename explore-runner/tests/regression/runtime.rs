use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_injected_flag_without_a_trap_cannot_report_refusal() {
        let mut prepared = Prepared::compile(Fixture::Overlap).unwrap();
        let source =
            include_str!("../../apps/overlap.contract").replace("reply.reject ? 0 : 1", "1");
        prepared.plan = Arc::new(contract::compile(&source).unwrap());
        let mut runner = prepared.boot(vec![]);
        runner.act("a0", vec![Value::Bool(false)]).unwrap();
        let requests = runner.take_requests();
        let (applied, refused) = deliver(
            &mut runner,
            requests[1].ticket,
            Completion {
                sequence: 0,
                answer: WireAnswer::Value(1),
            },
            true,
        );
        assert!(applied);
        assert!(!refused);
        assert_eq!(state(&runner)[&0], 1);
    }
}
