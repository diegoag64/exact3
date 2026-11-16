//! The trees: the copied kernel's differential and row-memo test trees (their generators,
//! ported over its public operations), apps compiled from source, and the shapes the
//! questions name, written as Contract.
use exact_kernel::{Kernel, NodeType, Op, PropId, PropValue, StyleId, StyleProps, StyleValue};
use std::path::Path;

pub fn xorshift(seed: &mut u64, bound: u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed % bound
}

fn value(s: &str) -> StyleValue<'_> {
    match (s.strip_suffix('%'), s.parse::<f64>()) {
        (Some(p), _) => StyleValue::Percent(p.parse().unwrap()),
        (None, Ok(n)) => StyleValue::Number(n),
        _ => StyleValue::Text(s.into()),
    }
}

/// One style op from `(row, value)` pairs; a value is a number, a percentage or a keyword.
fn style(id: u32, rows: &[(StyleId, &str)]) -> Op {
    let mut patch = StyleProps::default();
    for (row, v) in rows {
        patch.set_dynamic(*row, &value(v)).unwrap();
    }
    Op::SetStyle { id, patch: Box::new(patch) }
}

fn create(id: u32, node_type: NodeType) -> Op {
    Op::CreateView { id, node_type }
}

fn text(id: u32, s: String) -> Op {
    Op::SetProp { id, prop: PropId::Text, value: PropValue::Str(s.into()) }
}

/// The differential test's seeded tree `case` (kernel `differential_tests.rs`): 32 nodes of
/// views, images with host sizes and wrapping text, under block, flex and baseline rows.
pub fn differential(case: u64, seed: &mut u64) -> Kernel {
    use StyleId::*;
    let mut k = Kernel::with_monospace();
    let mut ops = Vec::new();
    for id in 1..=32u32 {
        let kind = match id {
            1..=3 => NodeType::View,
            5 | 7 => NodeType::Image,
            _ if id % 5 == 0 => NodeType::Image,
            _ => NodeType::Text,
        };
        ops.push(create(id, kind));
        if kind == NodeType::Text {
            ops.push(text(id, "alpha beta longerword ".repeat(2 + xorshift(seed, 16) as usize)));
            let r = |seed: &mut u64, b| (xorshift(seed, b) as f64).to_string();
            let (f, pl, pt, br, bb) = (10. + xorshift(seed, 20) as f64, r(seed, 40), r(seed, 20), r(seed, 8), r(seed, 5));
            let sizing = if case % 2 == 0 { "border-box" } else { "content-box" };
            let f = f.to_string();
            ops.push(style(id, &[(FontSize, &f), (PaddingLeft, &pl), (PaddingTop, &pt),
                (BorderWidthRight, &br), (BorderWidthBottom, &bb), (BoxSizing, sizing)]));
        }
    }
    let w1 = (320 + xorshift(seed, 480)).to_string();
    let m5 = (20 + xorshift(seed, 20)).to_string();
    let w7 = (40 + xorshift(seed, 90)).to_string();
    let d1 = if case % 3 == 0 { "block" } else { "flex" };
    let dir = if case % 2 == 0 { "row" } else { "column" };
    let d3 = if case % 2 == 0 { "flex" } else { "block" };
    ops.extend([
        style(1, &[(Width, &w1), (Height, "700"), (Display, d1), (FlexDirection, dir), (AlignItems, "baseline")]),
        style(2, &[(Width, "80%"), (Display, "flex"), (FlexDirection, "column")]),
        style(3, &[(Width, "75%"), (Display, d3), (AlignItems, "baseline")]),
        style(4, &[(Width, "300"), (PaddingLeft, "50"), (PaddingRight, "50"), (FlexShrink, "1")]),
        style(5, &[(Width, "100"), (Height, "0"), (MarginTop, &m5), (MarginBottom, "30")]),
        style(6, &[(Width, "250"), (FlexShrink, "1")]),
        style(7, &[(Width, &w7), (AspectRatio, "2")]),
        style(8, &[(Width, "90%")]),
        Op::SetChildren { id: 1, children: vec![2, 4, 5, 6, 7] },
        Op::SetChildren { id: 2, children: vec![3] },
        Op::SetChildren { id: 3, children: (8..=32).collect() },
        Op::AttachRoot { id: 1 },
    ]);
    k.apply(0, 0, &ops).unwrap();
    for id in [5, 7, 10, 15, 20, 25, 30] {
        let size = (100. + xorshift(seed, 200) as f32, 40. + xorshift(seed, 200) as f32);
        k.set_intrinsic_size(id, Some(size)).unwrap();
    }
    k
}

const TITLES: [&str; 3] = ["Message 104", "Message 9", "A much longer title that wraps"];
const BODIES: [&str; 4] = [
    "Yes! I found a place near the park.",
    "Can you send the file before lunch? I need it for the review at two.",
    "Short.",
    "Thanks for the update. The plan for the weekend looks good to me, and I can bring the \
     tickets if you still need them on Saturday.",
];

/// The row-memo test's list (kernel `memo_tests.rs`) with `rows` rows as an app writes one:
/// an icon, a title line beside a badge, a wrapping body, a chip some rows show, an absolute
/// mark and a rule; every fifth row's column is a block. Seeded as the test seeds its texts.
pub fn memo_list(rows: u32, mut seed: u64) -> Kernel {
    use StyleId::*;
    let mut k = Kernel::with_monospace();
    let mut ops = vec![create(1, NodeType::View), create(2, NodeType::Text), create(3, NodeType::List),
        create(4, NodeType::View), create(5, NodeType::View), text(2, "Messages".into()),
        style(1, &[(Display, "flex"), (FlexDirection, "column"), (Width, "100%"), (Height, "100%")]),
        style(3, &[(FlexGrow, "1"), (FlexBasis, "0%"), (MinHeight, "0"), (Width, "100%"), (OverflowX, "hidden")])];
    let mut wrappers = vec![4];
    for i in 0..rows {
        let [w, line, icon, column, head, title, badge, body, chip, mark, rule]: [u32; 11] =
            std::array::from_fn(|j| 100 + 11 * i + j as u32);
        for id in [w, line, icon, column, head, title, badge, body, chip, mark, rule] {
            let t = if [title, body, chip].contains(&id) { NodeType::Text } else { NodeType::View };
            ops.push(create(id, t));
        }
        let pick = |seed: &mut u64, b| xorshift(seed, b) as usize;
        let t = match pick(&mut seed, 8) {
            0 => format!("Unseen {}", pick(&mut seed, 100_000)),
            n => TITLES[n % 3].into(),
        };
        let chipped = pick(&mut seed, 3) == 0;
        let badge_display = if pick(&mut seed, 6) == 0 { "none" } else { "block" };
        let margin = if pick(&mut seed, 4) == 0 { "94" } else { "56" };
        ops.extend([
            style(w, &[(Display, "flex"), (FlexDirection, "column"), (FlexShrink, "0"), (MinWidth, "0"),
                (Width, "100%"), (BoxSizing, "border-box"), (PositionType, "relative")]),
            style(line, &[(Display, "flex"), (FlexDirection, "row"), (AlignItems, "center"), (ColumnGap, "12"),
                (PaddingLeft, "16"), (PaddingRight, "16")]),
            style(icon, &[(Width, "28"), (Height, "24"), (FlexShrink, "0")]),
            style(column, &[(FlexGrow, "1"), (FlexBasis, "0%"), (MinWidth, "0"), (PaddingTop, "21"),
                (PaddingBottom, "18"), (RowGap, "10")]),
            style(head, &[(Display, "flex"), (FlexDirection, "row"), (AlignItems, "center"), (ColumnGap, "8")]),
            style(title, &[(FlexGrow, "1"), (FlexBasis, "0%"), (MinWidth, "0")]),
            style(badge, &[(MinWidth, "44"), (MinHeight, "44"), (FlexShrink, "0"), (Display, badge_display)]),
            style(chip, &[(AlignSelf, "flex-start"), (PaddingLeft, "10"), (PaddingTop, "8")]),
            style(mark, &[(PositionType, "absolute"), (Width, "6"), (Height, "6"), (Right, "4")]),
            style(rule, &[(Height, "1"), (MarginLeft, margin)]),
            text(chip, "Weekend itinerary.pdf".into()),
            text(title, t),
            text(body, BODIES[pick(&mut seed, 4)].into()),
            Op::SetChildren { id: head, children: vec![title, badge] },
            Op::SetChildren { id: line, children: vec![icon, column] },
            Op::SetChildren { id: w, children: vec![line, mark, rule] },
            Op::SetChildren { id: column, children: if chipped { vec![head, body, chip] } else { vec![head, body] } },
        ]);
        if i % 5 != 4 {
            ops.push(style(column, &[(Display, "flex"), (FlexDirection, "column")]));
        }
        wrappers.push(w);
    }
    wrappers.push(5);
    ops.extend([Op::SetChildren { id: 3, children: wrappers }, Op::SetChildren { id: 1, children: vec![2, 3] },
        Op::AttachRoot { id: 1 }]);
    k.apply(0, 1, &ops).unwrap();
    k
}

struct NoData;
impl exact_runner::DataSource for NoData {
    fn query(&mut self, name: &str, _: &[exact_plan::Value]) -> Result<exact_plan::Value, exact_runner::DataError> {
        Err(exact_runner::DataError::UnknownSource(name.into()))
    }
}

/// An app's settled tree as the runner mounts it at `/`, with no source answered, rehydrated
/// into a kernel of its own over the monospace measurer.
pub fn boot(plan: exact_plan::Plan) -> Result<Kernel, String> {
    let viewport = exact_runner::Viewport { width: 390.0, height: 844.0, ..Default::default() };
    let r = exact_runner::runner::Runner::boot(plan, NoData, Kernel::with_monospace(), viewport, "/")
        .map_err(|e| format!("{e:?}"))?;
    Ok(r.kernel().rehydrate(Box::new(exact_kernel::MonospaceMeasurer::default())))
}

pub fn app(repo: &Path, app: &str) -> Result<Kernel, String> {
    let plan = contract::compile_path(&repo.join("apps").join(app).join("app.contract"))
        .map_err(|e| format!("{app}: {e:?}"))?;
    boot(plan)
}

pub fn source(src: &str) -> Kernel {
    boot(contract::compile(src).unwrap_or_else(|e| panic!("{e:?}\n{src}"))).unwrap()
}

/// The notes app's list markup (`apps/notes/app.contract`) over `n` rows.
pub fn notes_list(n: usize) -> String {
    format!("component Notes\n  state xs = range({n})\n  view\n    main width=\"100%\" height=\"100%\"\n      \
      column position=\"absolute\" inset=0\n        for i in xs key=i\n          \
      button appearance=\"none\"\n            text `Note ${{i}}`\n")
}

/// Eight nested flex containers, alternating direction, around one text; `align` is the
/// cross-axis alignment of every level.
pub fn flex_chain(depth: usize, align: &str) -> String {
    let mut s = String::from("component Chain\n  view\n");
    for d in 0..depth {
        let dir = if d % 2 == 0 { "column" } else { "row" };
        s += &format!("{}box display=\"flex\" flex-direction=\"{dir}\" align-items=\"{align}\"\n", "  ".repeat(d + 2));
    }
    s + &format!("{}text \"A leaf that wraps when its line is narrow\"\n", "  ".repeat(depth + 2))
}

/// A list of `rows` rows of five nodes: a row, an icon, a column, a title and a body.
pub fn rows(rows: usize) -> String {
    format!("component Rows\n  state xs = range({rows})\n  view\n    column\n      for i in xs key=i\n        \
      row gap=12 padding=16\n          box width=28 height=24\n          column flex=1 gap=4\n            \
      text `Title ${{i}}`\n            text \"A body that wraps onto a second line at a phone's width\"\n")
}

/// A grid of `rows` by `cols` cells of five nodes: a cell, a column, a text, a row, a text.
pub fn grid(rows: usize, cols: usize) -> String {
    format!("component Grid\n  state xs = range({})\n  view\n    box display=\"grid\" \
      grid-template-columns=\"repeat({cols}, 1fr)\" gap=4\n      for i in xs key=i\n        box\n          \
      column\n            text `Cell ${{i}}`\n            row\n              text \"note\"\n", rows * cols)
}

/// One paragraph of `words` words.
pub fn paragraph(words: usize) -> String {
    let body: Vec<&str> = ["layout", "is", "a", "constraint", "space", "in", "and", "fragment", "out"]
        .iter().cycle().take(words).copied().collect();
    format!("component Paragraph\n  view\n    column\n      text \"{}\"\n", body.join(" "))
}
