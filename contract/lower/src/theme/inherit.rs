//! Omit compatible direct reads before control admission and plan bindings.
use super::*;

pub(super) fn unsaid(entries: &[ThemeEntry], attr: &Attr) -> bool {
    let Expr::Str(name, _) = &attr.value else {
        return false;
    };
    let Some(entry) = entries.iter().find(|e| e.inherited && e.name == *name) else {
        return false;
    };
    unsaid_kind(entry.kind, attr)
}

pub(crate) fn unsaid_kind(kind: forma::Kind, attr: &Attr) -> bool {
    let Some(kind) = kernel_kind(kind) else {
        return false;
    };
    let rows = crate::tags::rows(attr);
    !rows.is_empty()
        && rows
            .iter()
            .all(|row| exact_kernel::style::theme::admits(kind, *row))
}

impl Lowerer<'_> {
    pub(crate) fn inherited_attr(&self, attr: &Attr) -> bool {
        unsaid(&self.theme, attr)
    }
    pub(crate) fn without_inherited(&self, attrs: &[Attr]) -> Option<Vec<Attr>> {
        attrs.iter().any(|a| self.inherited_attr(a)).then(|| {
            attrs
                .iter()
                .filter(|a| !self.inherited_attr(a))
                .cloned()
                .collect()
        })
    }
}
