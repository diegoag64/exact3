//! Typed byte buffers are admitted on their own length; a `$byteLength` object in JSON is
//! not a byte value, as an argument or as a reply.
use crate::lease::HostCoordinatorRegistry;
use crate::*;
use exact_module_schema::*;
use serde_json::json;

/// The door test schema with `takeBytes(png: bytes ≤ 16) -> bytes ≤ 16`.
fn bytes_door() -> (ModuleDoor, HostCoordinatorRegistry) {
    let mut schema = crate::tests::door_test_schema();
    let mut op = schema
        .operations
        .iter()
        .find(|op| op.name == "innerAllowed")
        .unwrap()
        .clone();
    op.name = "takeBytes".into();
    op.resources = vec![];
    op.args = vec![FieldDecl {
        name: "png".into(),
        ty: TypeRef::Bytes {
            max_bytes: Some(16),
        },
        optional: false,
        doc: "".into(),
    }];
    op.result = TypeRef::Bytes {
        max_bytes: Some(16),
    };
    schema.operations.push(op);
    let mut grants = SessionGrants::default();
    grants.allow_capability("demo.use");
    let mut door = ModuleDoor::new(1, 1, Target::Ios, vec![schema], grants, true).unwrap();
    let slices = BTreeSet::from(["core".into()]);
    door.bind_package(
        "@exact/demo",
        "default",
        Binding::Real,
        slices,
        true,
        PermissionState::Granted,
    )
    .unwrap();
    (door, HostCoordinatorRegistry::default())
}

fn admit_json(
    door: &mut ModuleDoor,
    coords: &mut HostCoordinatorRegistry,
    png: Json,
) -> Result<u64, DoorError> {
    let args = BTreeMap::from([("png".into(), png)]);
    door.admit_call(
        coords,
        "@exact/demo",
        "takeBytes",
        &args,
        1,
        CallOrigin::App,
        false,
        true,
        false,
        None,
        None,
    )
    .map(|(ctx, _)| ctx.request_id)
}

fn admit_typed(
    door: &mut ModuleDoor,
    coords: &mut HostCoordinatorRegistry,
    args: &BTreeMap<String, Json>,
    bytes: &ByteArgs,
) -> Result<u64, DoorError> {
    door.admit_call_with_bytes(
        coords,
        "@exact/demo",
        "takeBytes",
        args,
        bytes,
        1,
        CallOrigin::App,
        false,
        true,
    )
    .map(|(ctx, _)| ctx.request_id)
}

fn refusal_reason(result: Result<impl std::fmt::Debug, DoorError>) -> String {
    match result {
        Err(DoorError::InvalidArgument { field, reason }) => format!("{field}: {reason}"),
        other => panic!("expected an invalid-argument refusal, got {other:?}"),
    }
}

#[test]
fn a_typed_buffer_is_admitted_on_the_length_of_the_buffer() {
    let (mut door, mut coords) = bytes_door();
    let none = BTreeMap::new();
    let id = admit_typed(&mut door, &mut coords, &none, &[("png", &[7; 16])]).unwrap();
    door.deliver_reply(&mut coords, id, &Ok(json!([1, 2, 3])))
        .unwrap();
    let over = admit_typed(&mut door, &mut coords, &none, &[("png", &[7; 17])]);
    assert_eq!(
        refusal_reason(over),
        "png: byte length 17 exceeds max_bytes 16"
    );
    let both = BTreeMap::from([("png".into(), json!([1]))]);
    let twice = admit_typed(&mut door, &mut coords, &both, &[("png", &[7])]);
    assert_eq!(refusal_reason(twice), "png: passed more than once");
    let repeated = admit_typed(
        &mut door,
        &mut coords,
        &none,
        &[("png", &[7]), ("png", &[7])],
    );
    assert_eq!(refusal_reason(repeated), "png: passed more than once");
    let unknown = admit_typed(&mut door, &mut coords, &none, &[("jpeg", &[7])]);
    assert!(refusal_reason(unknown).starts_with("jpeg: a byte buffer"));
    let missing = admit_typed(&mut door, &mut coords, &none, &[]);
    assert_eq!(refusal_reason(missing), "png: missing required argument");
}

/// The check: through `validate`, a `{"$byteLength": 8}` object is refused as a `Bytes`
/// value, and a byte array is accepted.
fn descriptor_is_not_a_byte_value(
    validate: impl Fn(&ModuleSchema, &str, &TypeRef, &Json) -> Result<(), DoorError>,
) -> Result<(), String> {
    let schema = crate::tests::door_test_schema();
    let ty = TypeRef::Bytes {
        max_bytes: Some(16),
    };
    if let Err(err) = validate(&schema, "png", &ty, &json!([1, 2])) {
        return Err(format!("a byte array was refused: {err:?}"));
    }
    match validate(&schema, "png", &ty, &json!({ "$byteLength": 8 })) {
        Err(DoorError::InvalidArgument { .. }) => Ok(()),
        other => Err(format!("a $byteLength object was accepted: {other:?}")),
    }
}

#[test]
fn a_byte_length_object_is_refused_as_a_json_argument_or_reply() {
    descriptor_is_not_a_byte_value(validate_json_value).unwrap();
    let (mut door, mut coords) = bytes_door();
    let argument = admit_json(&mut door, &mut coords, json!({ "$byteLength": 8 }));
    assert_eq!(refusal_reason(argument), "png: expected byte array");
    let id = admit_json(&mut door, &mut coords, json!([1, 2])).unwrap();
    let reply = door.deliver_reply(&mut coords, id, &Ok(json!({ "$byteLength": 8 })));
    assert_eq!(refusal_reason(reply), "result: expected byte array");
    door.deliver_reply(&mut coords, id, &Ok(json!([9])))
        .unwrap();
}

/// Seed: the earlier door accepted a one-key `$byteLength` object wherever a `Bytes`
/// value was validated, in JSON arguments and replies alike.
#[test]
fn seeded_descriptor_accepting_validation_is_refused() {
    let earlier = |schema: &ModuleSchema, field: &str, ty: &TypeRef, val: &Json| {
        let descriptor = val.as_object().filter(|obj| obj.len() == 1);
        match descriptor.and_then(|obj| obj.get("$byteLength")?.as_u64()) {
            Some(_) => Ok(()),
            None => validate_json_value(schema, field, ty, val),
        }
    };
    let err = descriptor_is_not_a_byte_value(earlier).unwrap_err();
    println!("refused: {err}");
    assert!(err.contains("a $byteLength object was accepted"), "{err}");
}
