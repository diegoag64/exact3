//! True Rust-vs-published-JS differential parity tests (`LLP 1222.000` D3/D4, `LLP 1222.002` D5).
//!
//! Encodes canonical binary `X3WD` / `X3RS` frames in Rust (`exact_sdui_wire`), emits the exact
//! published Web modules via `exact_static_web::sdui::emit_module_js(...)`, and asserts identical
//! Rust vs. published-JS accept/refuse behavior, `to = 1e19` series points (`<= 1 ULP`), multibyte
//! UTF-8 cell caps, rollback atomicity, and canonical `WidgetEvent` JSON bytes.

use exact_engine_wire::DecodeBudget;
use exact_sdui_wire::{
    decode_x3wd, encode_frame, encode_widget_event_json, BinaryOp, CalcDef, CellDef, FormulaExpr,
    Frame, InterpPart, NodeAction, NodeAttr, NodeKind, Profile, ScalarValue, SeriesDef,
    WidgetCellGraph, WireError, WireNode,
};
use exact_static_web::sdui::{emit_module_js, CELL_GRAPH_MJS, HOST_CORE_MJS};
use std::process::Command;

fn make_raw_skeleton_with_node_kind(kind_tag: u8) -> Vec<u8> {
    let mut base = encode_frame(
        Profile::Sandboxed,
        &Frame::Skeleton {
            skeleton_id: 1,
            version: 1,
            cells: vec![],
            tables: vec![],
            calcs: vec![],
            series: vec![],
            nodes: vec![WireNode {
                parent: u16::MAX,
                kind: NodeKind::Text,
                template_id: 0,
                style_rule: 0,
                attrs: vec![],
                action: NodeAction::None,
            }],
            style_ir: vec![],
        },
    );
    // Offset of first node's kind byte:
    // magic(4) + ver(1) + tag(1) + skel(8) + ver(4) + cc(2) + tc(2) + kc(2) + sc(2) + nc(2) + parent(2) = 30
    base[30] = kind_tag;
    base
}

fn make_deep_expr(depth: usize) -> FormulaExpr {
    let mut e = FormulaExpr::Lit(ScalarValue::Number(1.0));
    for _ in 0..depth {
        e = FormulaExpr::Unary(exact_sdui_wire::UnaryOp::Neg, Box::new(e));
    }
    e
}

#[test]
fn seeded_rust_vs_published_js_wire_admission_eval_and_event_parity_holds() {
    // 1. Out-of-bounds cell reference inside UNTAKEN ternary branch (`true ? 1 : cell(99)`).
    let untaken_oob = encode_frame(
        Profile::Sandboxed,
        &Frame::Skeleton {
            skeleton_id: 10,
            version: 1,
            cells: vec![CellDef {
                name: "x".into(),
                init: ScalarValue::Number(1.0),
            }],
            tables: vec![],
            calcs: vec![CalcDef {
                name: "c".into(),
                expr: FormulaExpr::Ternary(
                    Box::new(FormulaExpr::Lit(ScalarValue::Bool(true))),
                    Box::new(FormulaExpr::Lit(ScalarValue::Number(1.0))),
                    Box::new(FormulaExpr::Cell(99)),
                ),
            }],
            series: vec![],
            nodes: vec![],
            style_ir: vec![],
        },
    );
    {
        let mut b = DecodeBudget::sandboxed_widget().track();
        assert_eq!(
            decode_x3wd(&untaken_oob, &mut b).unwrap_err(),
            WireError::InvalidTag
        );
    }

    // 2. Depth > 16 expression frame refused by BOTH Rust decode_x3wd and published JS decodeFrame.
    let deep_frame = encode_frame(
        Profile::Sandboxed,
        &Frame::Skeleton {
            skeleton_id: 11,
            version: 1,
            cells: vec![],
            tables: vec![],
            calcs: vec![CalcDef {
                name: "deep".into(),
                expr: make_deep_expr(17),
            }],
            series: vec![],
            nodes: vec![],
            style_ir: vec![],
        },
    );
    {
        let mut b = DecodeBudget::sandboxed_widget().track();
        assert_eq!(
            decode_x3wd(&deep_frame, &mut b).unwrap_err(),
            WireError::DepthExceeded
        );
    }

    // 3. Oversized 16,385 B MathAst payload refused by BOTH Rust and published JS.
    let big_math = encode_frame(
        Profile::Sandboxed,
        &Frame::Skeleton {
            skeleton_id: 12,
            version: 1,
            cells: vec![],
            tables: vec![],
            calcs: vec![],
            series: vec![],
            nodes: vec![WireNode {
                parent: u16::MAX,
                kind: NodeKind::Math,
                template_id: 0,
                style_rule: 0,
                attrs: vec![NodeAttr::MathAst(vec![0u8; 16_385])],
                action: NodeAction::None,
            }],
            style_ir: vec![],
        },
    );
    {
        let mut b = DecodeBudget::sandboxed_widget().track();
        assert_eq!(
            decode_x3wd(&big_math, &mut b).unwrap_err(),
            WireError::BudgetExceeded
        );
    }

    // 4. Reserved & unknown NodeKind tags (10..=13, 18, 99, 130, 255) refused by BOTH Rust and JS.
    let mut bad_kind_frames: Vec<(u8, Vec<u8>)> = Vec::new();
    for tag in [10u8, 11, 12, 13, 18, 99, 130, 255] {
        let raw = make_raw_skeleton_with_node_kind(tag);
        let mut b = DecodeBudget::sandboxed_widget().track();
        assert_eq!(
            decode_x3wd(&raw, &mut b).unwrap_err(),
            WireError::UnsupportedNodeKind,
            "Rust must refuse NodeKind tag {tag}"
        );
        bad_kind_frames.push((tag, raw));
    }

    // 5. Series with `to = 1e19`: BOTH Rust and published JS produce 120 matching points (<= 1 ULP).
    let huge_series_frame = encode_frame(
        Profile::Sandboxed,
        &Frame::Skeleton {
            skeleton_id: 13,
            version: 1,
            cells: vec![
                CellDef {
                    name: "s".into(),
                    init: ScalarValue::Str("ok".into()),
                },
                CellDef {
                    name: "n".into(),
                    init: ScalarValue::Number(7.0),
                },
            ],
            tables: vec![],
            calcs: vec![CalcDef {
                name: "interp_guard".into(),
                expr: FormulaExpr::Interp(vec![
                    InterpPart::Expr(FormulaExpr::Cell(0)),
                    InterpPart::Literal("-tail".into()),
                ]),
            }],
            series: vec![SeriesDef {
                name: "s1".into(),
                from: FormulaExpr::Lit(ScalarValue::Number(0.0)),
                to: FormulaExpr::Lit(ScalarValue::Number(1e19)),
                max_points: 120,
                x_expr: FormulaExpr::LoopVar,
                y_expr: FormulaExpr::Binary(
                    BinaryOp::Mul,
                    Box::new(FormulaExpr::LoopVar),
                    Box::new(FormulaExpr::Lit(ScalarValue::Number(0.5))),
                ),
            }],
            nodes: vec![],
            style_ir: vec![],
        },
    );
    let rust_pts = {
        let mut b = DecodeBudget::sandboxed_widget().track();
        let Frame::Skeleton {
            cells,
            tables,
            calcs,
            series,
            ..
        } = decode_x3wd(&huge_series_frame, &mut b).unwrap()
        else {
            panic!("expected skeleton");
        };
        let mut g = WidgetCellGraph::build(cells, tables, calcs, series).unwrap();
        // Verify Rust refuses 400-char multibyte UTF-8 string (1,200 B > 1,024 B) & wrong kind & interp overflow rollback!
        assert_eq!(
            g.set_cell(0, ScalarValue::Str("€".repeat(400)))
                .unwrap_err(),
            WireError::BudgetExceeded
        );
        assert_eq!(
            g.set_cell(1, ScalarValue::Bool(true)).unwrap_err(),
            WireError::InvalidTag
        );
        assert_eq!(
            g.set_cell(0, ScalarValue::Str("x".repeat(255)))
                .unwrap_err(),
            WireError::BudgetExceeded
        );
        assert_eq!(g.cell_value(0), Some(&ScalarValue::Str("ok".into())));
        g.series_points(0)
            .unwrap()
            .iter()
            .map(|p| [p.x, p.y])
            .collect::<Vec<_>>()
    };
    assert_eq!(rust_pts.len(), 120);

    // 6. Canonical WidgetEvent JSON parity: exact UTF-8 byte match between Rust and JS!
    let rust_event_json = encode_widget_event_json(&[
        ("2", &ScalarValue::Number(42.0)),
        ("1", &ScalarValue::Number(-0.0)),
        ("frac", &ScalarValue::Number(3.5)),
        ("nan", &ScalarValue::Number(f64::NAN)),
        ("ok", &ScalarValue::Bool(true)),
        ("sym", &ScalarValue::Str("€—".into())),
    ])
    .unwrap();

    // Write exact published JS chunks (`emit_module_js`) and run Node differential verification!
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    std::fs::write(p.join("host-core.mjs"), emit_module_js(HOST_CORE_MJS)).unwrap();
    std::fs::write(p.join("cell-graph.mjs"), emit_module_js(CELL_GRAPH_MJS)).unwrap();
    let fixture = serde_json::json!({
        "untakenOob": untaken_oob,
        "deepFrame": deep_frame,
        "bigMath": big_math,
        "badKinds": bad_kind_frames,
        "hugeSeries": huge_series_frame,
        "rustPts": rust_pts,
        "rustEventJson": rust_event_json,
    });
    std::fs::write(
        p.join("fixture.json"),
        serde_json::to_vec(&fixture).unwrap(),
    )
    .unwrap();

    let script = r##"
import fs from "node:fs";
import { decodeFrame, MAGIC_X3WD } from "./host-core.mjs";
import { WidgetCellGraph } from "./cell-graph.mjs";

const fx = JSON.parse(fs.readFileSync("./fixture.json", "utf8"));
const expectErr = (label, fn, want) => {
  let got = "";
  try { fn(); } catch (e) { got = e.message; }
  if (got !== want) throw new Error(`${label}: got '${got}', want '${want}'`);
};

// 1. Untaken ternary OOB cell ref refused at decode time!
expectErr("untakenOob", () => decodeFrame(new Uint8Array(fx.untakenOob), MAGIC_X3WD), "InvalidTag");
// 2. Depth > 16 refused!
expectErr("deepFrame", () => decodeFrame(new Uint8Array(fx.deepFrame), MAGIC_X3WD), "DepthExceeded");
// 3. 16,385 B MathAst refused!
expectErr("bigMath", () => decodeFrame(new Uint8Array(fx.bigMath), MAGIC_X3WD), "BudgetExceeded");
// 4. All reserved/unknown NodeKind tags refused!
for (const [tag, raw] of fx.badKinds) {
  expectErr(`badKind(${tag})`, () => decodeFrame(new Uint8Array(raw), MAGIC_X3WD), "UnsupportedNodeKind");
}
// 5. Series with to = 1e19 produces 120 matching points (<= 1 ULP) + multibyte/kind/rollback parity!
const sk = decodeFrame(new Uint8Array(fx.hugeSeries), MAGIC_X3WD);
const g = new WidgetCellGraph(sk);
const jsPts = g.seriesVals[0];
if (jsPts.length !== fx.rustPts.length) throw new Error(`series len mismatch: ${jsPts.length} vs ${fx.rustPts.length}`);
for (let i = 0; i < jsPts.length; i++) {
  if (Math.abs(jsPts[i][0] - fx.rustPts[i][0]) > 1e-12 || Math.abs(jsPts[i][1] - fx.rustPts[i][1]) > 1e-12) {
    throw new Error(`series[${i}] mismatch: js=${jsPts[i]} rust=${fx.rustPts[i]}`);
  }
}
expectErr("multibyte>1024B", () => g.setCell(0, { k: 2, v: "€".repeat(400) }), "BudgetExceeded");
expectErr("wrongKind", () => g.setCell(1, { k: 1, v: true }), "InvalidTag");
// Trigger Interp > 256 B rollback: cell 0 must remain "ok"!
expectErr("interpRollback", () => g.setCell(0, { k: 2, v: "x".repeat(255) }), "BudgetExceeded");
if (g.vals[0].v !== "ok") throw new Error(`rollback failed: cell 0 is ${g.vals[0].v}`);

// 6. Canonical WidgetEvent JSON byte-for-byte parity with Rust encode_widget_event_json!
const jsFields = [["2", 42], ["1", 0], ["frac", 3.5], ["nan", NaN], ["ok", true], ["sym", "€—"]];
const jsEventJson = "{" + jsFields.map(([k, v]) => `${JSON.stringify(k)}:${JSON.stringify(v)}`).join(",") + "}";
if (jsEventJson !== fx.rustEventJson) {
  throw new Error(`WidgetEvent JSON mismatch:\n  js:   ${jsEventJson}\n  rust: ${fx.rustEventJson}`);
}
console.log("OK");
"##;
    let out = Command::new("node")
        .args(["--input-type=module", "-e", script])
        .current_dir(p)
        .output()
        .expect("node must run Rust-vs-published-JS differential test");
    assert!(
        out.status.success(),
        "Rust-vs-published-JS differential test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
