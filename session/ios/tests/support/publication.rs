use super::*;

pub fn presented(host: &mut Ios) -> Value {
    send(host, Record::Revisions);
    host.presentation.clone()
}

pub fn pending(
    host: &mut Ios,
) -> Vec<exact_session_host::Work<exact_session_host::CapabilityInfo>> {
    let Answered::Requests(work) = send(host, Record::Requests) else {
        panic!("requests")
    };
    work
}

pub fn finish(host: &mut Ios, capability: exact_session_host::CapabilityInfo) -> bool {
    matches!(
        send(
            host,
            Record::Reply {
                capability,
                reply: Completion::Response {
                    status: 200,
                    headers: vec![],
                    body: fs::read(
                        exact_apple_tool::root().join("apps/notes/data/note-2-saved.json")
                    )
                    .unwrap()
                },
            }
        ),
        Answered::Replied(exact_session_host::Verdict::Accepted)
    )
}
