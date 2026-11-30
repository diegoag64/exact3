use exact_plan::{
    asm::Asm,
    builder::PlanBuilder,
    bytes::{Reader, Writer},
    collection::{
        Admission, CollectionPlan, Declaration, Error, Operation, Refusal, WriteSite, DIGEST,
        KEY_ASCENDING, MAGIC, ORIGIN,
    },
    ActionsId, ArmsId, BindingKind, BindingsRow, Code, FieldsId, Opcode, Plan, PlanError,
    RegionKind, RegionsId, SlotsId, StrId, TypeKind, TypesId, Value,
};
use std::num::NonZeroU32;

fn notes(maxima: bool) -> (Plan, Declaration) {
    let mut b = PlanBuilder::new(1, 1);
    let string = b.primitive(TypeKind::String);
    b.primitive(TypeKind::Number);
    let shape = b.record("Note", &[("id", string), ("title", string)]);
    let key = FieldsId(b.plan().types[shape.0 as usize].fields.start);
    if maxima {
        b.list_with_maximum(shape, NonZeroU32::new(2));
    }
    let unit = b.constant(&Value::Unit);
    let failure = b.record(
        "Failure",
        &[("code", string), ("message", string), ("reason", string)],
    );
    let outcome = b.option(failure);
    let none = b.constant(&Value::Option(None));
    let result = b.slot("saved", outcome, none);
    let disabled = b.constant(&Value::Bool(false));
    let enabled = b.constant(&Value::Bool(true));
    let mut number_bytes = [0; 8];
    number_bytes[7] = Opcode::Unit as u8;
    let number = b.constant(&Value::Number(f64::from_le_bytes(number_bytes)));
    let root = b.node(0, None, None, 0, &[], &[], None);
    let list = b.node(
        4,
        Some(root),
        None,
        1,
        &[BindingsRow {
            kind: BindingKind::Prop,
            id: 37, // Virtualized
            expr: enabled,
            written: true,
        }],
        &[],
        None,
    );
    b.region(RegionKind::When, Some(root), None, 0, disabled, unit, 2);
    let (region, _) = b.region(RegionKind::Each, Some(list), None, 0, unit, unit, 1);
    b.region(RegionKind::Each, Some(root), None, 2, number, unit, 1);

    let draft_shape = b.record("NoteDraft", &[("title", string)]);
    let mut draft_code = Asm::new();
    draft_code.str(b.str("Draft")).record(draft_shape);
    let draft = b.code(draft_code);
    let mut edit_code = Asm::new();
    edit_code.str(b.str("id")).str(b.str("Edit")).record(shape);
    let edited = b.code(edit_code);
    let id = b.constant(&Value::str("id"));
    let mut action = Asm::new();
    action.str(StrId(0));
    let body = b.code(action);
    let sites = [
        ("add", Operation::Add, draft, None),
        ("save", Operation::Put, edited, Some(result)),
        ("remove", Operation::Remove, id, None),
    ]
    .map(|(name, operation, argument, result)| WriteSite {
        action: b.action(name, &[], &[], body),
        statement_offset: 0,
        operation,
        argument,
        result,
    });
    (
        b.finish().unwrap(),
        Declaration {
            name: "notes".into(),
            shape,
            key,
            authority: ORIGIN,
            order: vec![KEY_ASCENDING],
            region,
            pitch: 48.0,
            sites: sites.into(),
        },
    )
}

fn declaration_block(declarations: &[Declaration]) -> Vec<u8> {
    let mut w = Writer::default();
    w.u8(declarations.len().try_into().unwrap());
    for decl in declarations {
        let Declaration {
            name,
            shape,
            key,
            authority,
            order,
            region,
            pitch,
            sites,
        } = decl;
        w.string(name);
        w.u32(shape.0);
        w.u32(key.0);
        w.u8(*authority);
        w.u8(order.len().try_into().unwrap());
        w.bytes(order);
        w.u32(region.0);
        w.f64(*pitch);
        w.u32(sites.len().try_into().unwrap());
        for site in sites {
            let WriteSite {
                action,
                statement_offset,
                operation,
                argument: Code { offset, len },
                result,
            } = site;
            w.u32(action.0);
            w.u32(*statement_offset);
            w.u8(*operation as u8);
            w.u32(*offset);
            w.u32(*len);
            w.u32(result.map_or(u32::MAX, |id| id.0));
        }
    }
    w.into_vec()
}

fn envelope(block: &[u8], body: &[u8]) -> Vec<u8> {
    let mut w = Writer::default();
    w.bytes(MAGIC);
    w.u64(DIGEST);
    w.u32(block.len().try_into().unwrap());
    w.bytes(block);
    w.u32(body.len().try_into().unwrap());
    w.bytes(body);
    w.into_vec()
}

fn split(bytes: &[u8]) -> (&[u8], &[u8]) {
    let mut r = Reader::new(bytes);
    assert_eq!(r.bytes(4).unwrap(), MAGIC);
    assert_eq!(r.u64().unwrap(), DIGEST);
    let len = r.u32().unwrap();
    let block = r.bytes(len as usize).unwrap();
    let len = r.u32().unwrap();
    let body = r.bytes(len as usize).unwrap();
    assert!(r.is_empty());
    (block, body)
}

fn named(reason: Refusal) -> Error {
    Error::Collection {
        name: "notes".into(),
        reason,
    }
}

fn type_id(plan: &Plan, kind: TypeKind) -> TypesId {
    TypesId(plan.types.iter().position(|row| row.kind == kind).unwrap() as u32)
}

fn assert_refused(reason: Refusal, mutate: impl Fn(&mut Plan, &mut Declaration)) {
    let actual = [false, true].map(|maxima| {
        let (mut plan, mut decl) = notes(maxima);
        let control = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
        let (_, guarded) = split(&control);
        let guard_at = plan
            .encode()
            .iter()
            .zip(guarded)
            .position(|(ordinary, guarded)| ordinary != guarded)
            .unwrap();
        mutate(&mut plan, &mut decl);
        let mut body = plan.encode();
        assert_eq!(Plan::decode(&body), Ok(plan.clone()));
        assert_eq!(body[guard_at], RegionKind::Each as u8);
        body[guard_at] = guarded[guard_at];
        let encoded = CollectionPlan::encode(&plan, std::slice::from_ref(&decl));
        let opened = CollectionPlan::decode(
            &envelope(&declaration_block(&[decl]), &body),
            Admission::Open,
        );
        (encoded.err(), opened.err())
    });
    let expected = Some(named(reason));
    assert_eq!(
        actual,
        [
            (expected.clone(), expected.clone()),
            (expected.clone(), expected)
        ],
        "typed encode and Open for both v6 formats"
    );
}

#[test]
fn statement_cannot_point_into_an_operand() {
    assert_refused(Refusal::Statement, |_, decl| {
        decl.sites[0].statement_offset = 1;
    });
}

#[test]
fn statement_cannot_be_shared_by_two_sites() {
    assert_refused(Refusal::Statement, |_, decl| {
        decl.sites[1].action = decl.sites[0].action;
    });
}

#[test]
fn result_slot_cannot_be_shared_by_two_sites() {
    assert_refused(Refusal::ResultSlot, |_, decl| {
        decl.sites[0].result = decl.sites[1].result;
    });
}

#[test]
fn result_slot_cannot_be_owned_by_an_arm() {
    assert_refused(Refusal::ResultSlot, |plan, decl| {
        plan.slots[decl.sites[1].result.unwrap().0 as usize].owner = Some(ArmsId(0));
    });
}

#[test]
fn result_slot_requires_an_optional_failure() {
    assert_refused(Refusal::ResultSlot, |plan, decl| {
        plan.slots[decl.sites[1].result.unwrap().0 as usize].ty = decl.shape;
    });
}

#[test]
fn result_slot_requires_the_failure_fields() {
    assert_refused(Refusal::ResultSlot, |plan, decl| {
        let slot = plan.slot(decl.sites[1].result.unwrap());
        let first = plan.type_(plan.type_(slot.ty).elem.unwrap()).fields.start;
        plan.fields[first as usize].ty = type_id(plan, TypeKind::Number);
    });
}

#[test]
fn region_requires_a_virtualized_list_binding() {
    assert_refused(Refusal::Region, |plan, _| {
        plan.nodes.to_mut()[1].bindings.len = 0;
    });
}

#[test]
fn region_refuses_a_disabled_virtualized_binding() {
    assert_refused(Refusal::Region, |plan, _| {
        plan.bindings.to_mut()[0].expr = plan.region(RegionsId(0)).subject;
    });
}

#[test]
fn key_field_requires_string_type() {
    assert_refused(Refusal::Key, |plan, decl| {
        plan.fields[decl.key.0 as usize].ty = type_id(plan, TypeKind::Number);
    });
}

#[test]
fn argument_cannot_start_at_the_final_return() {
    assert_refused(Refusal::Argument, |_, decl| {
        let code = &mut decl.sites[0].argument;
        code.offset += code.len - 1;
        code.len = 1;
    });
}

#[test]
fn argument_cannot_omit_the_first_instruction() {
    assert_refused(Refusal::Argument, |_, decl| {
        let code = &mut decl.sites[1].argument;
        code.offset += 5;
        code.len -= 5;
    });
}

#[test]
fn argument_cannot_start_inside_an_operand() {
    assert_refused(Refusal::Argument, |plan, decl| {
        let number = plan.region(RegionsId(2)).subject;
        let argument = Code {
            offset: number.offset + number.len - 2,
            len: 2,
        };
        assert_eq!(
            plan.code(argument),
            [Opcode::Unit as u8, Opcode::Return as u8]
        );
        assert!(plan.check_code(argument).is_ok());
        decl.sites[0].argument = argument;
    });
}

#[test]
fn argument_cannot_span_two_code_units() {
    assert_refused(Refusal::Argument, |_, decl| {
        let next = decl.sites[1].argument;
        let code = &mut decl.sites[0].argument;
        assert_eq!(code.offset + code.len, next.offset);
        code.len += next.len;
    });
}

#[test]
fn ordinary_tail_refusal_precedes_argument_instruction_refusal() {
    let (plan, mut decl) = notes(true);
    let bytes = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
    let (_, body) = split(&bytes);
    decl.sites[0].argument.len = 1; // Str without its operand.
    let block = declaration_block(&[decl]);
    assert_eq!(
        CollectionPlan::decode(&envelope(&block, body), Admission::Open),
        Err(named(Refusal::Argument))
    );
    assert_eq!(
        CollectionPlan::decode(&envelope(&block, &body[..body.len() - 1]), Admission::Open),
        Err(Error::Format(PlanError::Truncated {
            needed: 4,
            available: 3,
        }))
    );
}

#[test]
fn collection_envelope_roundtrips_the_notes_declaration() {
    for maxima in [false, true] {
        let (plan, decl) = notes(maxima);
        let bytes = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
        let decoded = CollectionPlan::decode(&bytes, Admission::Open).unwrap();
        assert_eq!(decoded.plan(), &plan);
        assert_eq!(decoded.declaration(), &decl);
        assert_eq!(
            CollectionPlan::encode(decoded.plan(), std::slice::from_ref(decoded.declaration()))
                .unwrap(),
            bytes
        );
        let (block, body) = split(&bytes);
        assert_eq!(block, declaration_block(&[decl]));
        assert_eq!(block.len(), 100);
        assert_eq!(bytes.len() - body.len(), 120);
        let original = plan.encode();
        assert_eq!(body.len(), original.len());
        let differences: Vec<_> = original
            .iter()
            .copied()
            .zip(body.iter().copied())
            .filter(|(ordinary, selected)| ordinary != selected)
            .collect();
        assert_eq!(differences, [(RegionKind::Each as u8, 255)]);
        println!(
            "maxima={maxima} declaration={} B, body={} B, envelope={} B",
            block.len(),
            body.len(),
            bytes.len()
        );
    }
}

#[test]
fn an_old_reader_stops_at_the_magic() {
    let (plan, decl) = notes(false);
    let bytes = CollectionPlan::encode(&plan, &[decl]).unwrap();
    for input in [&bytes[..4], &bytes] {
        assert_eq!(Plan::decode(input), Err(PlanError::BadMagic));
        assert_eq!(Plan::decode_terminal(input), Err(PlanError::BadMagic));
        assert_eq!(
            Plan::decode_snapshot(input, "snapshot"),
            Err(PlanError::BadMagic)
        );
    }
    let bytes = Box::leak(bytes.into_boxed_slice());
    assert_eq!(Plan::decode_static(bytes), Err(PlanError::BadMagic));
}

#[test]
fn a_stripped_envelope_is_not_a_plan() {
    for maxima in [false, true] {
        let (plan, decl) = notes(maxima);
        let bytes = CollectionPlan::encode(&plan, &[decl]).unwrap();
        let (block, body) = split(&bytes);
        assert_eq!(
            Plan::decode(body),
            Err(PlanError::UnknownEnum {
                table: "regions",
                field: "kind",
                value: 255,
            })
        );
        let unguarded = envelope(block, &plan.encode());
        assert_eq!(Plan::decode(&plan.encode()), Ok(plan));
        assert_eq!(
            CollectionPlan::decode(&unguarded, Admission::Open),
            Err(named(Refusal::BodyGuard))
        );
    }
}

#[test]
fn a_reader_without_the_port_names_the_collection() {
    let (_, decl) = notes(false);
    let block = declaration_block(&[decl]);
    let bytes = envelope(&block, b"invalid v6");
    let declaration_end = 16 + block.len();
    for payload in [&bytes[..declaration_end], &bytes] {
        assert_eq!(
            CollectionPlan::decode(payload, Admission::NoPort),
            Err(named(Refusal::NoPort))
        );
    }
    assert!(CollectionPlan::decode(&bytes, Admission::Open).is_err());
}

#[test]
fn in_place_consumers_refuse_the_collection_by_name() {
    let (plan, decl) = notes(false);
    let block = declaration_block(&[decl.clone()]);
    let bytes = envelope(&block, b"invalid v6");
    let declaration_end = 16 + block.len();
    assert_eq!(
        CollectionPlan::decode(&bytes[..declaration_end], Admission::InPlace),
        Err(named(Refusal::ReplaceWhole))
    );
    let bytes = CollectionPlan::encode(&plan, &[decl]).unwrap();
    assert_eq!(
        CollectionPlan::decode(&bytes, Admission::InPlace),
        Err(named(Refusal::ReplaceWhole))
    );
    assert_eq!(
        named(Refusal::ReplaceWhole).to_string(),
        "collection \"notes\": replace the whole collection plan"
    );
    assert!(CollectionPlan::decode(&bytes, Admission::Open).is_ok());
}

#[test]
fn malformed_envelopes_are_refused_before_the_body() {
    let (plan, decl) = notes(false);
    let block = declaration_block(std::slice::from_ref(&decl));
    let bytes = envelope(&block, b"invalid v6");
    for at in 0..block.len() {
        // Short input and dishonest block lengths exercise different read boundaries.
        for input in [&bytes[..16 + at], &envelope(&block[..at], b"invalid v6")] {
            let error = CollectionPlan::decode(input, Admission::Open).unwrap_err();
            assert!(
                matches!(
                    error,
                    Error::Format(PlanError::Truncated { .. } | PlanError::BadCount(_))
                        | Error::Collection {
                            reason: Refusal::Declaration(
                                PlanError::Truncated { .. } | PlanError::BadCount(_)
                            ),
                            ..
                        }
                ),
                "at {at}: {error:?}"
            );
        }
    }

    let mut wrong_digest = bytes.clone();
    wrong_digest[4] ^= 1;
    assert_eq!(
        CollectionPlan::decode(&wrong_digest, Admission::Open),
        Err(Error::Format(PlanError::FormatDigestMismatch {
            expected: DIGEST,
            actual: DIGEST ^ 1
        }))
    );
    let len_at = 16 + block.len();
    let mut wrong_length = bytes.clone();
    wrong_length[len_at..len_at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        CollectionPlan::decode(&wrong_length, Admission::Open),
        Err(Error::Format(PlanError::Truncated {
            needed: u32::MAX as usize,
            available: b"invalid v6".len()
        }))
    );
    let mut trailing = bytes;
    trailing.push(0);
    assert_eq!(
        CollectionPlan::decode(&trailing, Admission::Open),
        Err(Error::Format(PlanError::TrailingBytes(1)))
    );

    let cases: &[(Refusal, fn(&mut Declaration))] = &[
        (Refusal::Authority, |d| d.authority = 1),
        (Refusal::Order, |d| d.order.push(KEY_ASCENDING)),
        (Refusal::Order, |d| d.order = vec![1]),
        (Refusal::Pitch, |d| d.pitch = f64::NAN),
        (Refusal::Pitch, |d| d.pitch = f64::INFINITY),
        (Refusal::Pitch, |d| d.pitch = 0.0),
        (Refusal::Pitch, |d| d.pitch = -1.0),
        (Refusal::Shape, |d| d.shape = TypesId(u32::MAX)),
        (Refusal::Shape, |d| d.shape = TypesId(0)),
        (Refusal::Key, |d| d.key = FieldsId(u32::MAX)),
        (Refusal::Key, |d| d.key.0 += 2),
        (Refusal::Region, |d| d.region = RegionsId(u32::MAX)),
        (Refusal::Region, |d| d.region = RegionsId(0)),
        (Refusal::Region, |d| d.region = RegionsId(2)),
        (Refusal::Action, |d| d.sites[0].action = ActionsId(u32::MAX)),
        (Refusal::Statement, |d| {
            d.sites[0].statement_offset = u32::MAX
        }),
        (Refusal::Argument, |d| d.sites[0].argument.len = u32::MAX),
        (Refusal::ResultSlot, |d| {
            d.sites[0].result = Some(SlotsId(u32::MAX - 1))
        }),
    ];
    let encoded = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
    let (_, guarded) = split(&encoded);
    // An invalid ordinary tail must never hide a declaration-field refusal.
    let mut broken_body = guarded.to_vec();
    broken_body.pop();
    let valid_block = declaration_block(std::slice::from_ref(&decl));
    assert_ne!(
        CollectionPlan::decode(&envelope(&valid_block, &broken_body), Admission::Open),
        CollectionPlan::decode(&encoded, Admission::Open)
    );
    for (reason, mutate) in cases {
        let mut bad = decl.clone();
        mutate(&mut bad);
        let expected = Err(named(reason.clone()));
        assert_eq!(
            CollectionPlan::encode(&plan, std::slice::from_ref(&bad)),
            expected
        );
        let bad_block = declaration_block(&[bad]);
        assert_eq!(
            CollectionPlan::decode(&envelope(&bad_block, &broken_body), Admission::Open),
            Err(named(reason.clone()))
        );
        if matches!(reason, Refusal::Authority | Refusal::Order | Refusal::Pitch) {
            assert_eq!(
                CollectionPlan::decode(&envelope(&bad_block, b"invalid v6"), Admission::NoPort),
                Err(named(reason.clone()))
            );
        }
    }

    let two = [decl.clone(), decl];
    assert_eq!(
        CollectionPlan::encode(&plan, &two),
        Err(named(Refusal::Count))
    );
    assert_eq!(
        CollectionPlan::decode(
            &envelope(&declaration_block(&two), b"invalid v6"),
            Admission::Open
        ),
        Err(named(Refusal::Count))
    );
}

#[test]
fn site_count_is_independent_of_the_turn_limit() {
    let (mut plan, mut decl) = notes(false);
    let mut later_site = decl.sites[0].clone();
    later_site.statement_offset = plan.action(later_site.action).body.len - 1;
    for mut site in decl.sites.clone().into_iter().cycle().take(5) {
        let action = plan.action(site.action).clone();
        site.action = ActionsId(plan.actions.len() as u32);
        site.result = None;
        plan.actions.push(action);
        decl.sites.push(site);
    }
    decl.sites.push(later_site);
    assert_eq!(decl.sites.len(), 9);
    let bytes = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
    assert_eq!(
        CollectionPlan::decode(&bytes, Admission::Open)
            .unwrap()
            .declaration(),
        &decl
    );
}

#[path = "support/collection_symbols.rs"]
mod collection_symbols;

#[test]
#[ignore = "link check requires an unstripped test binary"]
fn selected_collection_symbols_are_detected_by_the_link_check() {
    assert!(collection_symbols::has_collection_code());
}
