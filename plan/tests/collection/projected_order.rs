use super::*;

#[test]
fn a_projected_origin_has_its_own_digest_and_admits_only_required_orderable_fields() {
    let (plan, mut decl) = notes(false);
    let title = decl.key.0 + 1;
    let projection = |field: u32, direction: u8| {
        let mut bytes = field.to_le_bytes().to_vec();
        bytes.push(direction);
        bytes
    };
    decl.order = projection(title, 1);
    let bytes = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
    assert_eq!(
        bytes[4..12],
        exact_plan::collection::ORIGIN_ORDER_DIGEST.to_le_bytes()
    );
    assert_ne!(bytes[4..12], DIGEST.to_le_bytes());
    assert_ne!(bytes[4..12], SERVED_DIGEST.to_le_bytes());
    let expected = CollectionPlan::decode(&bytes, Admission::Open).unwrap();
    assert_eq!(expected.declaration(), &decl);
    assert_eq!(
        expected.declaration().projected_order(),
        Some((FieldsId(title), true))
    );

    let mut reader = Reader::new(&bytes[12..]);
    let len = reader.u32().unwrap();
    assert_eq!(
        reader.bytes(len as usize).unwrap(),
        declaration_block(&[decl.clone()])
    );
    let len = reader.u32().unwrap();
    let body = reader.bytes(len as usize).unwrap();
    let wrong = |decl| {
        let mut corrupt = envelope(&declaration_block(&[decl]), body);
        corrupt[4..12].copy_from_slice(&bytes[4..12]);
        corrupt
    };
    for order in [
        projection(title, 2),
        projection(u32::MAX, 1),
        projection(title + 1, 0),  // A real field of another shape.
        projection(decl.key.0, 0), // This projection belongs under the old digest.
        vec![KEY_ASCENDING],
        vec![0; 4],
        vec![0; 6],
    ] {
        let corrupt = wrong(Declaration {
            order,
            ..decl.clone()
        });
        let error = CollectionPlan::decode(&corrupt, Admission::Open).unwrap_err();
        let remedy = error.to_string();
        assert!(remedy.contains("`order (field desc)`"));
        assert!(remedy.contains("ascending key on a served collection"));
        assert_eq!(error, named(Refusal::Order));
    }

    let mut identity = decl.clone();
    identity.entities[1] = "Account".into();
    let default = Declaration {
        order: vec![KEY_ASCENDING],
        ..identity.clone()
    };
    let ordinary = CollectionPlan::encode(&plan, std::slice::from_ref(&default)).unwrap();
    assert_eq!(
        CollectionPlan::decode(&ordinary, Admission::Open)
            .unwrap()
            .declaration(),
        &default
    );
    assert_eq!(
        CollectionPlan::decode(&wrong(identity), Admission::Open),
        Err(named(Refusal::Order)),
        "an identity field's string carrier is insufficient"
    );

    let guard = body
        .iter()
        .zip(plan.encode())
        .position(|(a, b)| *a != b)
        .unwrap();
    let text_enum = plan
        .types
        .iter()
        .position(|ty| ty.kind == TypeKind::String && ty.fields.len > 0)
        .unwrap();
    for ty in [
        type_id(&plan, TypeKind::Bool),
        type_id(&plan, TypeKind::Option),
        type_id(&plan, TypeKind::Record),
        TypesId(text_enum as u32),
    ] {
        let mut plan = plan.clone();
        plan.fields[title as usize].ty = ty;
        let mut body = plan.encode();
        body[guard] = 255;
        let mut corrupt = envelope(&declaration_block(&[decl.clone()]), &body);
        corrupt[4..12].copy_from_slice(&bytes[4..12]);
        assert_eq!(
            CollectionPlan::decode(&corrupt, Admission::Open),
            Err(named(Refusal::Order))
        );
    }

    let wrong_digest = envelope(&declaration_block(&[decl]), body);
    assert_eq!(
        CollectionPlan::decode(&wrong_digest, Admission::Open),
        Err(named(Refusal::Order))
    );
}
