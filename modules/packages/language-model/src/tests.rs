use super::*;

#[test]
fn valid_ref_schema_tools_and_lossless_streaming_work() {
    schema().validate().unwrap();
    let mut llm = LanguageModelSession::default();
    llm.register_tool(ToolDecl {
        name: "lookup_station".into(),
        description: "Find train station".into(),
        parameters_schema: json!({
            "$defs": { "code": { "type": "string" } },
            "type": "object",
            "properties": { "station": { "$ref": "#/$defs/code" } }
        }),
    })
    .unwrap();
    assert_eq!(llm.tools().len(), 1);

    llm.begin_generation().unwrap();
    llm.push_delta("Next ", false).unwrap();
    llm.push_delta("train.", true).unwrap();
    let chunks = llm.drain_deltas();
    assert_eq!(chunks.len(), 2);
    assert!(chunks[1].done);
    llm.destroy();
}

#[test]
fn seeded_refuses_cyclic_json_schema_ref_and_concurrent_generation() {
    let cyclic = json!({
        "$defs": {
            "node": {
                "type": "object",
                "properties": { "next": { "$ref": "#/$defs/node" } }
            }
        },
        "$ref": "#/$defs/node"
    });
    assert_eq!(
        validate_tool_json_schema(&cyclic),
        Err(LanguageModelError::CyclicSchemaRef("#/$defs/node".into()))
    );

    let mut llm = LanguageModelSession::default();
    llm.begin_generation().unwrap();
    assert_eq!(llm.begin_generation(), Err(LanguageModelError::Busy));
}
