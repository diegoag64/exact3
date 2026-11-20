use exact_canvas::list::{self, Op, Record};

pub const REPLAY: &[Op] = {
    use Op::*;
    &[
        SetTransform,
        FillColor,
        StrokeColor,
        LineWidth,
        BeginPath,
        MoveTo,
        LineTo,
        QuadTo,
        CubicTo,
        ClosePath,
        Fill,
        Stroke,
        FillRect,
        StrokeRect,
        ClearRect,
    ]
};

pub fn validate(record: &Record<'_>) -> Result<(), String> {
    use Op::*;
    let op = record.op;
    let refusal = |why| format!("UIKit Canvas refuses {}: {why}", op.name());
    if !REPLAY.contains(&op) {
        return Err(refusal("record only supported Canvas 2D commands"));
    }
    if !record.operands().all(f64::is_finite) {
        return Err(refusal("record finite operands"));
    }

    match op {
        SetTransform => {
            let [a, b, c, d, x, y] = std::array::from_fn(|i| record.at(i));
            let determinant = a * d - b * c;
            let inverse = [d, -b, -c, a, c * y - d * x, b * x - a * y];
            if !determinant.is_finite() || !inverse.iter().all(|n| (*n / determinant).is_finite()) {
                return Err(refusal("record an invertible matrix"));
            }
        }
        FillColor | StrokeColor => {
            if !(0..3).all(|i| (0.0..=255.0).contains(&record.at(i)))
                || !(0.0..=1.0).contains(&record.at(3))
            {
                return Err(refusal(
                    "record an sRGB color with channels in 0–255 and alpha in 0–1",
                ));
            }
        }
        LineWidth if record.at(0) <= 0.0 => return Err(refusal("record a positive line width")),
        Fill if !matches!(record.at(0), 0.0 | 1.0) => {
            return Err(refusal("record a nonzero or evenodd fill rule"));
        }
        _ => {}
    }
    Ok(())
}

pub fn records(bytes: &[u8]) -> Result<Vec<Record<'_>>, String> {
    if bytes.len() > list::SEAL_BYTES {
        return Err("UIKit Canvas list exceeds one recording; supply a sealed list".into());
    }
    list::records(bytes).map_err(|error| error.to_string())
}

#[repr(C)]
pub struct Command {
    pub op: u32,
    pub operands: [f64; 6],
}

pub fn lower(bytes: &[Vec<u8>]) -> Result<Vec<Command>, String> {
    let mut commands = Vec::new();
    for bytes in bytes {
        for record in records(bytes)? {
            validate(&record)?;
            let mut operands = [0.; 6];
            for (slot, operand) in operands.iter_mut().zip(record.operands()) {
                *slot = operand;
            }
            commands.push(Command {
                op: record.op as u32,
                operands,
            });
        }
    }
    Ok(commands)
}
