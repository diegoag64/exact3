//! An inherited dial is absence of authored presentation, never a numeric fallback.
use super::*;
pub(super) fn computed(name: &str) -> FoldError {
    FoldError { id: "forma.inherit-computed", message: format!("`{name}` inherits the platform's value, which cannot be computed from: author the dial, or use it directly") }
}
impl Checker<'_> {
    pub(super) fn inherited_value(
        &mut self,
        tuple: usize,
        value: &At<String>,
        kind: Kind,
    ) -> Option<Option<Value>> {
        if !self.inherited {
            return None;
        }
        let items = css::parse(&value.value).ok()?;
        let [css::Item::Ident(name)] = items.as_slice() else {
            return None;
        };
        let resolved = Scope {
            checker: self,
            tuple,
        }
        .declared(name)?;
        match resolved {
            Ok(Value::Inherited(k)) if k == kind => Some(Some(Value::Inherited(k))),
            Ok(Value::Inherited(k)) => {
                self.at(
                    value,
                    "forma-kind",
                    format!(
                        "`{name}` inherits a {}; use it directly in a {} token",
                        k.name(),
                        k.name()
                    ),
                );
                Some(None)
            }
            Err(e) => {
                if !e.id.is_empty() {
                    self.at(value, e.id, e.message);
                }
                Some(None)
            }
            _ => None,
        }
    }
}
