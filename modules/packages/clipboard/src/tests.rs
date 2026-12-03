use crate::*;

fn make_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32_ieee(&crc_input).to_be_bytes());
    out
}

#[test]
fn html_sanitizer_strips_xss_scripts_events_and_unsafe_urls_while_keeping_safe_markup() {
    schema().validate().unwrap();
    let dirty = r#"<div onclick="alert(1)"><script>steal()</script><p>Hello <a href="https://exact.example/ok" onmouseover="x()">world</a> and <a href="javascript:alert(2)">bad</a></p><iframe src="https://evil.example"></iframe></div>"#;
    let clean = sanitize_html(dirty).unwrap();
    assert!(!clean.contains("script"));
    assert!(!clean.contains("steal"));
    assert!(!clean.contains("onclick"));
    assert!(!clean.contains("onmouseover"));
    assert!(!clean.contains("javascript:"));
    assert!(!clean.contains("iframe"));
    assert!(clean.contains("<a href=\"https://exact.example/ok\">world</a>"));
    assert!(clean.contains("<p>Hello"));
}

#[test]
fn png_sanitizer_preserves_apng_chunks_strips_exif_and_refuses_bad_crc() {
    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    png.extend_from_slice(&make_chunk(b"IHDR", &[0u8; 13]));
    png.extend_from_slice(&make_chunk(b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]));
    png.extend_from_slice(&make_chunk(b"eXIf", b"GPS-SECRET-LOCATION"));
    png.extend_from_slice(&make_chunk(b"IDAT", b"imgdata"));
    png.extend_from_slice(&make_chunk(b"IEND", b""));

    let clean = sanitize_png(&png).unwrap();
    assert!(clean.windows(4).any(|w| w == b"acTL"));
    assert!(!clean.windows(4).any(|w| w == b"eXIf"));
    assert!(!clean.windows(10).any(|w| w == b"GPS-SECRET"));

    // Seeded tamper: corrupt one byte of CRC -> refused!
    let mut bad = png.clone();
    let last = bad.len() - 1;
    bad[last] ^= 0xff;
    assert!(matches!(
        sanitize_png(&bad),
        Err(SanitizeError::BadChunkCrc { .. })
    ));
}

#[test]
fn seeded_temp_file_tracker_removes_files_on_ttl_and_destroy() {
    let f1 = std::env::temp_dir().join(format!("exact-clip-ttl-1-{}", std::process::id()));
    let f2 = std::env::temp_dir().join(format!("exact-clip-ttl-2-{}", std::process::id()));
    std::fs::write(&f1, b"a").unwrap();
    std::fs::write(&f2, b"b").unwrap();

    let mut tracker = ClipboardTempTracker::default();
    tracker.track(f1.clone(), 100);
    tracker.track(f2.clone(), 500);
    assert_eq!(tracker.sweep_expired(200), 1);
    assert!(!f1.exists());
    assert!(f2.exists());
    assert_eq!(tracker.destroy(), 1);
    assert!(!f2.exists());
}

#[test]
fn read_text_returns_clipboard_text_record_shape_and_reducer_matches() {
    let s = schema();
    s.validate().unwrap();
    let shape = s
        .shapes
        .iter()
        .find(|shape| shape.name == "ClipboardText")
        .expect("ClipboardText shape declared");
    assert_eq!(shape.fields.len(), 1);
    assert_eq!(shape.fields[0].name, "text");
    assert!(!shape.fields[0].optional);
    assert_eq!(
        shape.fields[0].ty,
        TypeRef::Option {
            inner: Box::new(TypeRef::String { max_bytes: None }),
        }
    );
    let read = s
        .operations
        .iter()
        .find(|op| op.name == "readText")
        .expect("readText operation declared");
    assert_eq!(
        read.result,
        TypeRef::Named {
            name: "ClipboardText".into(),
        }
    );

    let dts = exact_module_schema::codegen::generate_typescript_dts(&s);
    assert!(
        dts.content
            .contains("export interface ClipboardText {\n    text: string | null;\n  }"),
        "{}",
        dts.content
    );
    assert!(
        dts.content
            .contains("export function readText(): Promise<ClipboardText>;"),
        "{}",
        dts.content
    );
    let swift = exact_module_schema::codegen::generate_swift6(&s, "core", "ExactModules").unwrap();
    assert!(
        swift.content.contains("public struct ClipboardText:")
            && swift.content.contains("public let text: String?")
            && swift.content.contains("async throws -> ClipboardText"),
        "{}",
        swift.content
    );
    let kotlin = exact_module_schema::codegen::generate_kotlin(&s, "core").unwrap();
    assert!(
        kotlin.content.contains("data class ClipboardText(")
            && kotlin.content.contains("val text: String?")
            && kotlin.content.contains(": ClipboardText"),
        "{}",
        kotlin.content
    );
    let rust = exact_module_schema::codegen::generate_rust(&s, "core").unwrap();
    assert!(
        rust.content.contains("pub struct ClipboardText {")
            && rust.content.contains("pub text: Option<String>,")
            && rust.content.contains("-> Result<ClipboardText, String>;"),
        "{}",
        rust.content
    );

    let reducer = ClipboardReducer;
    let env = StepEnv {
        now_ms: 0,
        target: Target::Ios,
        provider: "default".into(),
        grants: ["clipboard.read".into(), "clipboard.write".into()].into(),
        binding: exact_module_door::Binding::Double,
    };
    let state = reducer.initial_state();
    let (state, effects) = reducer.step(
        &state,
        &ReducerInput::Call {
            request_id: 1,
            operation: "readText".into(),
            args: BTreeMap::new(),
        },
        &env,
    );
    assert_eq!(
        effects,
        vec![ReducerEffect::Reply {
            request_id: 1,
            result: Ok(json!({ "text": null })),
        }]
    );
    let (state, _) = reducer.step(
        &state,
        &ReducerInput::Call {
            request_id: 2,
            operation: "writeText".into(),
            args: BTreeMap::from([("text".into(), json!("hello"))]),
        },
        &env,
    );
    let (_, effects) = reducer.step(
        &state,
        &ReducerInput::Call {
            request_id: 3,
            operation: "readText".into(),
            args: BTreeMap::new(),
        },
        &env,
    );
    assert_eq!(
        effects,
        vec![ReducerEffect::Reply {
            request_id: 3,
            result: Ok(json!({ "text": "hello" })),
        }]
    );
}

#[test]
fn seeded_bare_option_read_text_is_detected() {
    fn spelling(ty: &TypeRef) -> String {
        match ty {
            TypeRef::Named { name } => name.clone(),
            TypeRef::Option { inner } => format!("option<{}>", spelling(inner)),
            TypeRef::String { .. } => "string".into(),
            other => panic!("unexpected clipboard text type: {other:?}"),
        }
    }

    let check = |s: &ModuleSchema| {
        let read = s
            .operations
            .iter()
            .find(|op| op.name == "readText")
            .expect("readText operation");
        let mut source = String::new();
        if let TypeRef::Named { name } = &read.result {
            use std::fmt::Write as _;
            let shape = s.shapes.iter().find(|sh| &sh.name == name).unwrap();
            writeln!(source, "shape {name}").unwrap();
            for field in &shape.fields {
                writeln!(source, "  {}: {}", field.name, spelling(&field.ty)).unwrap();
            }
        }
        let result = spelling(&read.result);
        let operation = &read.name;
        source.push_str(&format!(
            r#"component App
  state notice = ""
  mutation pasted as shape {result} then applyPasted
  action paste
    send pasted = {operation}()
  action applyPasted
    match pasted
      case some(value)
        match value.text
          case some(t)
            notice = t
          case none
            notice = "empty"
      case none
        notice = "empty"
  view
    text notice
"#
        ));
        let file = contract_syntax::parse(&source).unwrap();
        contract_types::check(&file, |_| false).map(|_| ())
    };
    let mut s = schema();
    check(&s).unwrap();
    let read = s
        .operations
        .iter_mut()
        .find(|op| op.name == "readText")
        .unwrap();
    read.result = TypeRef::Option {
        inner: Box::new(TypeRef::String { max_bytes: None }),
    };
    assert_eq!(check(&s).unwrap_err().id, "type-option-option");
}
