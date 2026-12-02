fn schedules(kind: plans::Kind) -> Vec<(&'static str, Vec<Input>)> {
    use Answer::*;
    use Input::*;
    if kind == plans::Kind::Graphql {
        let answer = Bytes(
            br#"{"data":{"answer":{"item":{"name":"graph","note":null},"count":7}},"errors":[]}"#,
        );
        let error = Bytes(br#"{"data":{"answer":{"item":{"name":"ignored"},"count":9}},"errors":[{"message":"failed"}]}"#);
        return vec![
            ("pointer", vec![Reply(0, answer), Reply(1, Value(1))]),
            ("errors", vec![Reply(0, error), Reply(1, Value(1))]),
            (
                "late",
                vec![Press("edit"), Reply(0, answer), Reply(2, answer)],
            ),
            (
                "send",
                vec![Press("send"), Reply(2, answer), Reply(0, error)],
            ),
            ("never", vec![Observe]),
        ];
    }
    if matches!(
        kind,
        plans::Kind::CatalogueNotes | plans::Kind::CatalogueNotesMutation
    ) {
        let list = Bytes(br#"[{"id":1,"title":"one"},{"id":2,"title":"two"}]"#);
        let one = Bytes(br#"{"id":1,"title":"one"}"#);
        let mut out = vec![
            ("list", vec![Reply(0, list)]),
            (
                "deep-link-reversed",
                vec![Open("/notes/1"), Reply(1, one), Reply(0, list)],
            ),
            (
                "late-detail",
                vec![Reply(0, list), Press("row-1"), Open("/"), Reply(1, one)],
            ),
            ("missing", vec![Reply(0, Missing)]),
            ("never", vec![Observe]),
        ];
        if kind == plans::Kind::CatalogueNotesMutation {
            out.push((
                "save-and-refresh",
                vec![
                    Reply(0, list),
                    Press("row-1"),
                    Reply(1, one),
                    Press("save"),
                    Reply(2, one),
                    Drain(false, list),
                ],
            ));
        }
        return out;
    }
    if kind == plans::Kind::CatalogueMutation {
        let value = Bytes(br#"{"title":"fetched"}"#);
        return vec![
            (
                "reused-route",
                vec![
                    Type("query", "one"),
                    Open("/detail/one"),
                    Drain(false, value),
                ],
            ),
            (
                "overlap",
                vec![
                    Type("query", "one"),
                    Press("save"),
                    Reply(1, value),
                    Reply(0, value),
                    Drain(false, value),
                ],
            ),
            (
                "late-route",
                vec![Open("/detail/one"), Open("/"), Reply(0, value)],
            ),
            (
                "reversed",
                vec![Type("query", "one"), Press("save"), Drain(true, value)],
            ),
            ("never", vec![Type("query", "one"), Press("save"), Observe]),
        ];
    }
    if kind == plans::Kind::CatalogueFetch {
        let value = Bytes(br#"{"data":{"answer":{"title":"fetched"}}}"#);
        return vec![
            ("ordered", vec![Drain(false, value)]),
            ("duplicate", vec![Reply(0, value), Reply(0, Missing)]),
            ("missing", vec![Reply(0, Missing)]),
            ("never", vec![Observe]),
        ];
    }
    if kind == plans::Kind::CatalogueRoute {
        let value = Bytes(br#"{"id":"a","title":"fetched"}"#);
        return vec![
            ("ordered", vec![Open("/items/a"), Drain(false, value)]),
            ("reversed", vec![Open("/items/a"), Drain(true, value)]),
            (
                "interleaved",
                vec![Open("/items/a"), Open("/items/b"), Drain(true, value)],
            ),
            (
                "late-reader",
                vec![
                    Open("/items/a"),
                    Press("cancelPrerequisite"),
                    Reply(0, value),
                    Reply(1, value),
                ],
            ),
            (
                "late-route",
                vec![
                    Open("/items/a"),
                    Open("/"),
                    Reply(0, value),
                    Reply(1, value),
                ],
            ),
            ("never", vec![Open("/items/a"), Observe]),
        ];
    }
    let mut list = vec![
        ("ordered", vec![Drain(false, Value(1))]),
        ("reversed", vec![Drain(true, Value(2))]),
        (
            "interleaved",
            vec![Reply(0, Value(1)), Press("edit"), Drain(true, Value(2))],
        ),
        (
            "late-refresh",
            vec![Press("refresh"), Reply(0, Value(1)), Drain(false, Value(2))],
        ),
        (
            "late-reader",
            vec![Press("hide"), Reply(0, Value(1)), Drain(false, Value(2))],
        ),
        (
            "duplicate",
            vec![Reply(0, Value(1)), Reply(0, Value(2)), Replay(0, Value(3))],
        ),
        ("never", vec![Observe]),
        (
            "wrong-class",
            vec![Reply(0, WrongClass), Reply(0, Value(1))],
        ),
    ];
    match kind {
        plans::Kind::Source | plans::Kind::Call => list.extend([
            (
                "unknown-source",
                vec![Reply(0, CallFailure(CallFailureKind::UnknownSource))],
            ),
            (
                "bad-arguments",
                vec![Reply(0, CallFailure(CallFailureKind::BadArguments))],
            ),
            (
                "unavailable",
                vec![Reply(0, CallFailure(CallFailureKind::Unavailable))],
            ),
            ("mistyped-call", vec![Reply(0, Mistyped)]),
        ]),
        _ => list.extend([
            ("network", vec![Reply(0, Failure(FailureKind::Network))]),
            ("timeout", vec![Reply(0, Failure(FailureKind::Timeout))]),
            ("refused", vec![Reply(0, Failure(FailureKind::Refused))]),
            (
                "status-failure",
                vec![Reply(0, Failure(FailureKind::Status))],
            ),
            (
                "decode-failure",
                vec![Reply(0, Failure(FailureKind::Decode))],
            ),
            ("http-status", vec![Reply(0, Status)]),
            ("required-missing", vec![Reply(0, Missing)]),
            ("optional-missing", vec![Reply(0, OptionalMissing)]),
            ("optional-null", vec![Reply(0, Null)]),
            ("optional-mistyped", vec![Reply(0, Mistyped)]),
            ("empty", vec![Reply(0, Empty)]),
        ]),
    }
    if kind == plans::Kind::Source {
        list.retain(|(label, _)| *label != "late-refresh");
    }
    if kind == plans::Kind::Route {
        list.push((
            "late-route",
            vec![
                Open("/item/a%20b"),
                Open("/"),
                Reply(2, Value(3)),
                Drain(false, Value(4)),
            ],
        ));
    }
    if kind == plans::Kind::Mutation {
        list.push((
            "overlap",
            vec![
                Press("send"),
                Press("send"),
                Reply(2, Value(3)),
                Drain(true, Value(4)),
            ],
        ));
        list.push((
            "two-in-one-turn",
            vec![Press("send-twice"), Drain(true, Value(4))],
        ));
        list.push((
            "mutation-failure",
            vec![
                Press("send"),
                Reply(2, Failure(FailureKind::Network)),
                Drain(false, Value(4)),
            ],
        ));
        list.push((
            "overlapping-mutation-failure",
            vec![
                Press("send"),
                Press("send"),
                Reply(2, Failure(FailureKind::Network)),
                Drain(false, Value(4)),
            ],
        ));
        list.push((
            "send-reversed",
            vec![Press("send"), Press("send"), Drain(true, Value(4))],
        ));
    }
    list
}

fn extra_schedules(fixture: &plans::Fixture) -> Vec<(&'static str, Vec<Input>)> {
    if let Some(schedules) = requests::authored_schedules(&fixture.name) {
        return schedules;
    }
    if fixture.name == "web-fixture/turn-shop/app" {
        use Input::{Press, Reply};
        let products = Answer::Bytes(br#"[{"id":0,"price":"4.50"}]"#);
        let item = Answer::Bytes(br#"{"id":0,"price":"4.50"}"#);
        return vec![
            (
                "save-on-search",
                vec![
                    Reply(0, products),
                    Press("search"),
                    Press("save"),
                    Reply(1, item),
                ],
            ),
            (
                "supersede-save",
                vec![
                    Press("save"),
                    Press("save"),
                    Reply(1, item),
                    Reply(2, item),
                    Reply(0, products),
                ],
            ),
            (
                "save-failed",
                vec![Press("save"), Reply(1, Answer::Status), Reply(0, products)],
            ),
            (
                "type-before-answer",
                vec![
                    Reply(0, products),
                    Press("save"),
                    Input::Type("quantity", "3"),
                    Reply(1, item),
                ],
            ),
        ];
    }
    if fixture.name == "web-fixture/tabs/app" {
        use Input::{Open, Press, Reply};
        let item = Answer::Bytes(br#"{"id":"a","title":"first"}"#);
        return vec![
            ("ordered", vec![Press("push-product"), Reply(0, item)]),
            (
                "late-route",
                vec![Open("/products/a"), Open("/"), Reply(0, item)],
            ),
            (
                "reversed",
                vec![
                    Open("/products/a"),
                    Open("/products/b"),
                    Reply(1, item),
                    Reply(0, item),
                ],
            ),
            ("never", vec![Open("/products/a"), Input::Observe]),
        ];
    }
    if fixture.name == "web-fixture/routes/app" {
        use Input::{Drain, Open, Press, Reply};
        let item = Answer::Bytes(br#"{"id":"a","title":"fetched"}"#);
        return vec![
            ("ordered", vec![Open("/items/a"), Reply(0, item)]),
            (
                "late-route",
                vec![Open("/items/a"), Open("/"), Reply(0, item)],
            ),
            (
                "saved",
                vec![
                    Open("/items/a"),
                    Reply(0, item),
                    Press("save"),
                    Drain(false, item),
                ],
            ),
            ("never", vec![Open("/items/a"), Input::Observe]),
        ];
    }
    if fixture.name == "web-fixture/delivery-turn/app" {
        use Input::{Open, Press, Reply};
        let reply = Answer::Bytes(br#"{"value":"fetched"}"#);
        return vec![
            ("ordered", vec![Open("/detail"), Reply(0, reply)]),
            (
                "filled-first",
                vec![Press("fill-8"), Open("/detail"), Reply(0, reply)],
            ),
            (
                "late-route",
                vec![Open("/detail"), Open("/"), Reply(0, reply)],
            ),
            ("never", vec![Open("/detail"), Input::Observe]),
        ];
    }
    let mut schedules = schedules(fixture.kind);
    if fixture.name == "web-fixture/requests/joined-handler-index.contract" {
        // Here the row commits its index. The detail request belongs to the open.
        for (_, steps) in &mut schedules {
            if let Some(at) = steps
                .iter()
                .position(|s| matches!(s, Input::Press("row-1")))
            {
                steps.insert(at + 1, Input::Open("/notes/1"));
            }
        }
    }
    if fixture.kind == plans::Kind::Mutation && fixture.name.split('/').nth(1) == Some("newest") {
        schedules.retain(|(label, _)| *label != "two-in-one-turn");
    }
    if fixture.name == "state-arguments" {
        const BODY_LIMIT: usize = 1 << 20;
        schedules.extend([
            (
                "body-at-carrier-limit",
                vec![Input::Reply(0, Answer::Padded(BODY_LIMIT))],
            ),
            (
                "body-past-carrier-limit",
                vec![Input::Reply(0, Answer::Padded(BODY_LIMIT + 1))],
            ),
        ]);
    }
    if fixture.name == "same-http-request" {
        schedules.push((
            "edit-while-pending",
            vec![Input::Press("edit"), Input::Drain(false, Answer::Value(3))],
        ));
    }
    if fixture.name == "mutations-sharing-a-refresh" {
        schedules.push((
            "overlapping-writers-fail-in-order",
            vec![
                Input::Press("send"),
                Input::Press("send-other"),
                Input::Reply(2, Answer::Failure(FailureKind::Network)),
                Input::Reply(3, Answer::Failure(FailureKind::Timeout)),
                Input::Drain(false, Answer::Value(4)),
            ],
        ));
    }
    if fixture.kind == plans::Kind::Mutation && fixture.name.split('/').nth(1) == Some("parallel") {
        schedules.push((
            "older-answer-last",
            vec![
                Input::Press("send"),
                Input::Press("send"),
                Input::Reply(3, Answer::Value(3)),
                Input::Reply(2, Answer::Value(4)),
                Input::Drain(false, Answer::Value(5)),
            ],
        ));
    }
    schedules.extend(strict::more_schedules(fixture));
    schedules
}
