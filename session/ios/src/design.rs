//! Fold a checked design over the launched plan, without lowering app logic.
use exact_plan::Plan;
use std::{fs, path::Path};

pub fn prepare(
    bundle: &Path,
    source: &Path,
    name: &str,
    value: &str,
) -> Result<Option<(String, Vec<u8>)>, String> {
    let design = source.with_extension("forma");
    let before = fs::read_to_string(&design).map_err(|e| e.to_string())?;
    let params = contract::forma_params::params_of(source);
    if params.failed {
        return Err("restore the launched source before editing its design".into());
    }
    let edited = exact_forma::apply_all_with(
        &before,
        &[exact_forma::Op::SetToken {
            name: name.into(),
            value: value.into(),
            when: vec![],
            at: None,
            comment: None,
        }],
        &contract_lower::forma_vocab(),
        &params.folds(&design.to_string_lossy()),
    )
    .map_err(|e| format!("{name}: {e:?}; use the token's declared kind"))?;
    let (fold, _) = contract::forma_params::fold_with(
        &edited.text,
        &params,
        &contract_lower::forma_vocab(),
        Some(&design.to_string_lossy()),
    )
    .map_err(|e| format!("{name}: {e:?}; repair the design"))?;
    let (previous, _) = contract::forma_params::fold_with(
        &before,
        &params,
        &contract_lower::forma_vocab(),
        Some(&design.to_string_lossy()),
    )
    .map_err(|e| format!("{name}: {e:?}; repair the launched design"))?;
    if fold.tokens == previous.tokens {
        return Ok(None);
    }
    let original = Plan::decode(&fs::read(bundle.join("hello.plan")).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    // Other kinds, axes, synthetic expressions and scheme adaptation need the build's lowering.
    if fold.tuples != 1
        || original.theme.is_empty()
        || original.theme.iter().any(|row| {
            row.kind != 0
                || row.slices.len != 0
                || !fold.tokens.iter().any(|t| {
                    t.name == original.str(row.name)
                        && t.fixed
                        && t.kind == exact_forma::Kind::Color
                })
        })
    {
        return Ok(None);
    }
    let mut plan = original.clone();
    let mut values = std::collections::BTreeMap::new();
    let mut moved = false;
    for row in &original.theme {
        let token = fold
            .tokens
            .iter()
            .find(|t| t.name == original.str(row.name))
            .ok_or("missing folded token")?;
        moved |= previous
            .tokens
            .iter()
            .find(|t| t.name == token.name)
            .is_none_or(|old| old.values != token.values);
        let value = token.values[0].css();
        if values
            .insert(row.value.0, value.clone())
            .is_some_and(|old| old != value)
        {
            return Ok(None);
        }
    }
    if !moved {
        return Ok(None);
    }
    for (id, value) in values {
        plan.strings.set(id as usize, value);
    }
    if plan.structure() != original.structure() {
        return Ok(None);
    }
    Ok(Some((edited.text, plan.encode())))
}

#[cfg(test)]
#[path = "../tests/support/design.rs"]
mod tests;
