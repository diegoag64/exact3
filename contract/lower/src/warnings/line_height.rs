//! Warn when a unitless line height is likely a pixel count. CSS interprets a bare
//! number as a multiplier (CSS Inline 3 §5.1, `<number>`), while length rows read a
//! bare number as pixels: `line-height=28` on a 22-point font makes a 616-point line. A
//! pixel height needs a `px` suffix. Multipliers at or above [`IMPLAUSIBLE`] are named.

use crate::LowerError;
use contract_syntax::{Attr, Expr};

/// The smallest multiplier taken to mean points.
pub(crate) const IMPLAUSIBLE: f64 = 4.0;

/// The warning for each literal `line-height` among `attrs` (an arm of a
/// choice included) that is a bare number of [`IMPLAUSIBLE`] or more.
pub(super) fn multiplier(attrs: &[Attr], out: &mut Vec<LowerError>) {
    for a in attrs.iter().filter(|a| a.name == "line-height") {
        let mut stack = vec![&a.value];
        while let Some(value) = stack.pop() {
            let n = match value {
                Expr::Number(n, _) => *n,
                Expr::Ternary(_, yes, no, _) => {
                    stack.extend([&**no, &**yes]);
                    continue;
                }
                Expr::Match { some, none, .. } => {
                    stack.extend([&**none, &**some]);
                    continue;
                }
                _ => continue,
            };
            if n >= IMPLAUSIBLE && n.is_finite() {
                out.push(LowerError {
                    id: "lower-line-height-multiplier",
                    message: format!("`line-height={n}` is {n} times the font size: a unitless line-height is a multiplier, as in CSS; for {n} points write `line-height=\"{n}px\"`"),
                    span: value.span(),
                });
            }
        }
    }
}
