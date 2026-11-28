use exact_layout::{BoxStyle, LengthValue, Position};

/// The effects recorded by the containing-block fixture. Only translations
/// with pixel offsets are projected into layout coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect {
    Filter,
    BackdropFilter,
    Rotate,
    Scale,
    Transform,
    Translate([f32; 2]),
}

impl Effect {
    fn index(name: &str) -> usize {
        match name {
            "filter" => 0,
            "backdrop-filter" => 1,
            "rotate" => 2,
            "scale" => 3,
            "transform" => 4,
            "translate" => 5,
            _ => unreachable!("not an effect property: {name}"),
        }
    }

    pub fn parse(
        slots: &mut [Option<Self>; 6],
        name: &str,
        value: &str,
    ) -> Result<(), &'static str> {
        slots[Self::index(name)] = match (name, value) {
            (_, "none") => None,
            ("filter", "blur(0px)") => Some(Self::Filter),
            ("backdrop-filter", "blur(1px)") => Some(Self::BackdropFilter),
            ("rotate", "0deg") => Some(Self::Rotate),
            ("scale", "1") => Some(Self::Scale),
            ("transform", "translateX(0px)") => Some(Self::Transform),
            ("translate", value) => {
                let px = |v: &str| {
                    v.strip_suffix("px")?
                        .parse::<f32>()
                        .ok()
                        .filter(|n| n.is_finite())
                };
                let mut terms = value.split_whitespace();
                let x = terms.next().and_then(px).ok_or("translate")?;
                let y = terms
                    .next()
                    .map(|v| px(v).ok_or("translate"))
                    .transpose()?
                    .unwrap_or(0.);
                if terms.next().is_some() {
                    return Err("translate");
                }
                Some(Self::Translate([x, y]))
            }
            _ => return Err("effect-geometry"),
        };
        Ok(())
    }

    pub fn lower(self, style: &mut BoxStyle) -> Result<(), &'static str> {
        // A relative box supplies the padding-edge containing block for
        // absolute descendants. The recorded translations have static flow.
        if let Self::Translate([x, y]) = self {
            if (x != 0. || y != 0.) && style.position != Position::Static {
                return Err("positioned-translate");
            }
            if style.position == Position::Static {
                style.inset = [
                    LengthValue::Px(y),
                    LengthValue::Auto,
                    LengthValue::Auto,
                    LengthValue::Px(x),
                ];
            }
        } else if style.position == Position::Static {
            style.inset = [LengthValue::Auto; 4];
        }
        if style.position == Position::Static {
            style.position = Position::Relative;
        }
        Ok(())
    }
}
