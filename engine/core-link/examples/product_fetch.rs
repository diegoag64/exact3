#[path = "../tests/fixtures/products/run.rs"]
mod run;
fn main() {
    run::product!(
        include!("../tests/fixtures/products/fetch.expr"),
        |session| {
            let [work] = session
                .take_http()
                .try_into()
                .ok()
                .expect("one HTTP request");
            let answer = session
                .decode_http(work.capability, b"42")
                .expect("numeric HTTP reply");
            session
                .settle_work(work.capability, Some(answer.clone()))
                .unwrap();
            assert_eq!(session.resource_value(0), Some(&answer));
        },
    );
}
