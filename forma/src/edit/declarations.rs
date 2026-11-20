//! Declaration lookup for checked writes (LLP 1172.020 §2.3).
use super::{refuse, role_key};
use crate::{At, Diagnostic, DialKind, Op, Vocab};
use std::collections::HashMap;

/// The design declarations addressable by a session's `set-token`.
pub struct EditNames {
    roles: Vec<(String, bool)>,
    by_role: HashMap<String, Vec<Declaration>>,
    tokens: HashMap<String, Vec<Declaration>>,
    dials: HashMap<String, Vec<Declaration>>,
}

/// The authored declaration this spelling selects, before checking a value.
#[derive(Clone)]
pub struct Declaration {
    /// The declaration's name and exact source position.
    pub name: At<String>,
    dial: Option<(DialKind, bool)>,
}

impl Declaration {
    /// Whether editing this declaration moves the dial and its readers.
    pub fn is_dial(&self) -> bool {
        self.dial.is_some()
    }

    /// Set the declaration selected by this lookup.
    pub fn set(&self, value: &str) -> Result<Op, Vec<Diagnostic>> {
        let name = self.name.value.clone();
        if let Some((kind, ranged)) = self.dial {
            if !ranged && kind != DialKind::Color && value != "inherit" {
                return Err(refuse(format!(
                    "`{name}` needs a closed range. Declare `in low..high` in app.forma before authoring this dial."
                )));
            }
            return Ok(Op::SetDial {
                name,
                value: value.into(),
            });
        }
        Ok(Op::SetToken {
            name,
            value: value.into(),
            when: vec![],
            at: None,
            comment: None,
        })
    }
}

impl EditNames {
    /// Index the design's authored token and dial names.
    pub fn parse(text: &str, vocab: &Vocab) -> Result<Self, Vec<Diagnostic>> {
        let design = crate::parse(text)?;
        let mut out = Self {
            roles: vocab
                .roles
                .iter()
                .map(|r| (r.name.clone(), r.system))
                .collect(),
            by_role: HashMap::new(),
            tokens: HashMap::new(),
            dials: HashMap::new(),
        };
        for token in design.tokens {
            let declared = Declaration {
                name: token.name,
                dial: None,
            };
            if let Some(key) = role_key(&out.roles, &declared.name.value) {
                out.by_role.entry(key).or_default().push(declared.clone());
            }
            out.tokens
                .entry(declared.name.value.clone())
                .or_default()
                .push(declared);
        }
        for dial in design.dials {
            out.dials
                .entry(dial.name.value.clone())
                .or_default()
                .push(Declaration {
                    name: dial.name,
                    dial: Some((dial.kind, dial.range.is_some())),
                });
        }
        Ok(out)
    }

    /// Resolve a bare spelling, or an exact authored spelling qualified by its kind.
    pub fn resolve(&self, name: &str) -> Result<&Declaration, Vec<Diagnostic>> {
        fn found(declarations: Option<&Vec<Declaration>>) -> &[Declaration] {
            declarations.map_or(&[], Vec::as_slice)
        }
        let (dials, tokens) = if let Some(authored) = name.strip_prefix("dial:") {
            (found(self.dials.get(authored)), &[][..])
        } else if let Some(authored) = name.strip_prefix("token:") {
            (&[][..], found(self.tokens.get(authored)))
        } else {
            let token = role_key(&self.roles, name)
                .and_then(|key| self.by_role.get(&key))
                .or_else(|| self.tokens.get(name));
            (found(self.dials.get(name)), found(token))
        };
        let mut candidates = dials.iter().chain(tokens);
        let Some(first) = candidates.next() else {
            return Err(refuse(format!(
                "no token or dial `{name}`; use its declared name"
            )));
        };
        if dials.len() + tokens.len() == 1 {
            return Ok(first);
        }
        let locations = std::iter::once(first)
            .chain(candidates)
            .map(|declaration| {
                let kind = if declaration.is_dial() {
                    "dial"
                } else {
                    "token"
                };
                format!(
                    "{kind} `{}:{}` at line {}",
                    kind, declaration.name.value, declaration.name.line
                )
            })
            .collect::<Vec<_>>()
            .join(" and ");
        Err(refuse(format!(
            "`{name}` is ambiguous between {locations}. Use a qualified declaration name."
        )))
    }
}
