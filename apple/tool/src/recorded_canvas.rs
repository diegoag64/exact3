//! Lower a recorded Canvas 2D list into typed commands for the selected UIKit renderer.
use exact_canvas::list::{self, Op, Record};

/// Refuse a malformed or unsupported list before generating Swift commands.
pub fn commands(bytes: &[u8]) -> Result<Vec<String>, String> {
    if bytes.len() > list::SEAL_BYTES {
        return Err("UIKit Canvas list exceeds one recording; supply a sealed list".into());
    }
    list::records(bytes)
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(command)
        .collect()
}

fn command(record: Record<'_>) -> Result<String, String> {
    use Op::*;
    let op = record.op;
    let refusal = |why| format!("UIKit Canvas refuses {}: {why}", op.name());
    if !record.operands().all(f64::is_finite) {
        return Err(refusal("record finite operands"));
    }
    let at = |i| format!("{:?}", record.at(i));
    let point = |i| format!("CGPoint(x: {}, y: {})", at(i), at(i + 1));
    let rect = || {
        format!(
            "CGRect(x: {}, y: {}, width: {}, height: {})",
            at(0),
            at(1),
            at(2),
            at(3)
        )
    };
    let text = match op {
        SetTransform => {
            let [a, b, c, d, x, y] = std::array::from_fn(|index| record.at(index));
            let determinant = a * d - b * c;
            let inverse = [d, -b, -c, a, c * y - d * x, b * x - a * y];
            if !determinant.is_finite() || !inverse.iter().all(|n| (*n / determinant).is_finite()) {
                return Err(refusal("record an invertible matrix"));
            }
            format!(".setTransform(CGAffineTransform(a: {a:?}, b: {b:?}, c: {c:?}, d: {d:?}, tx: {x:?}, ty: {y:?}))")
        }
        FillColor | StrokeColor => {
            let [r, g, b, a] = std::array::from_fn(|index| record.at(index));
            if ![r, g, b].iter().all(|c| (0.0..=255.0).contains(c)) || !(0.0..=1.0).contains(&a) {
                return Err(refusal(
                    "record an sRGB color with channels in 0–255 and alpha in 0–1",
                ));
            }
            let method = if op == FillColor {
                "fillColor"
            } else {
                "strokeColor"
            };
            let (r, g, b) = (r / 255.0, g / 255.0, b / 255.0);
            format!(".{method}(CGColor(srgbRed: {r:?}, green: {g:?}, blue: {b:?}, alpha: {a:?}))")
        }
        LineWidth if record.at(0) > 0.0 => format!(".lineWidth({})", at(0)),
        LineWidth => return Err(refusal("record a positive line width")),
        BeginPath => ".beginPath".into(),
        MoveTo => format!(".move({})", point(0)),
        LineTo => format!(".line({})", point(0)),
        QuadTo => format!(".quad(control: {}, end: {})", point(0), point(2)),
        CubicTo => format!(
            ".cubic(first: {}, second: {}, end: {})",
            point(0),
            point(2),
            point(4)
        ),
        ClosePath => ".closePath".into(),
        Fill if record.at(0) == 0.0 => ".fill(.winding)".into(),
        Fill if record.at(0) == 1.0 => ".fill(.evenOdd)".into(),
        Fill => return Err(refusal("record a nonzero or evenodd fill rule")),
        Stroke => ".stroke".into(),
        FillRect => format!(".fillRect({})", rect()),
        StrokeRect => format!(".strokeRect({})", rect()),
        ClearRect => format!(".clearRect({})", rect()),
        _ => return Err(refusal("record only supported Canvas 2D commands")),
    };
    Ok(text)
}

/// The ordinary scene publisher cannot yet supply a drawing for these nodes.
pub fn check_plan(plan: &exact_plan::Plan) -> Result<(), String> {
    if exact_scene::Kind::Canvas.presented(exact_scene::Host::Uikit) {
        return Ok(());
    }
    let refusals = plan
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| node.node_type == exact_kernel::NodeType::Canvas as u8)
        .map(|(site, node)| match node.surface {
            Some(surface) => {
                let name = plan.str(plan.surface(surface).name);
                format!("surface `{name}` on plan node {site}")
            }
            None => format!("without a surface on plan node {site}"),
        })
        .collect::<Vec<_>>();
    if refusals.is_empty() {
        return Ok(());
    }
    Err(format!(
        "UIKit cannot present Canvas {}. Remove these nodes or use a host that presents their surfaces.",
        refusals.join(", ")
    ))
}
