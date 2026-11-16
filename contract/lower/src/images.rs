//! Authored HTML image hints; values and native dispositions come from the schema.
use crate::{err, LowerError};
use contract_syntax::{Attr, Expr, Span};
use exact_kernel::PropId;

pub(crate) fn check_tag(tag: &str, attrs: &[Attr]) -> Result<(), LowerError> {
    if tag != "image" {
        if let Some(a) = attrs
            .iter()
            .find(|a| PropId::from_name(&a.name).is_some_and(|p| p.image_hint().is_some()))
        {
            return err(
                "lower-attr-tag",
                format!("`{}` belongs to `image`; put the hint on an image", a.name),
                a.span,
            );
        }
    }
    Ok(())
}

pub(crate) fn check_value(prop: PropId, value: &Expr, span: Span) -> Result<(), LowerError> {
    let Some((allowed, _)) = prop.image_hint() else {
        return Ok(());
    };
    fn valid(e: &Expr, allowed: &[&str]) -> bool {
        match e {
            Expr::Str(s, _) => allowed.iter().any(|v| s.eq_ignore_ascii_case(v)),
            Expr::Ternary(_, yes, no, _)
            | Expr::Match {
                some: yes,
                none: no,
                ..
            } => valid(yes, allowed) && valid(no, allowed),
            Expr::Typed(e, _, _) | Expr::Let { body: e, .. } => valid(e, allowed),
            _ => false,
        }
    }
    if !valid(value, allowed) {
        return err(
            "lower-attr-value",
            format!(
                "`{}` takes {}; author one of these image hints or a choice of them",
                prop.name(),
                allowed.join(", ")
            ),
            span,
        );
    }
    Ok(())
}
