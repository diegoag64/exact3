//! Omit compatible direct reads before control admission and plan bindings.
use super::*;

// Candidate binding visits each resolved declaration once. A literal read
// makes at most D dial-name comparisons for D inherited dials.
// without_inherited makes at most 2 × A × D dial-name comparisons across A
// input attributes. With zero dials it skips its own attribute walk. Class
// filtering, binding and omission capture still visit their attributes.
pub(super) fn dials(entries: &[ThemeEntry]) -> Vec<(String, forma::Kind)> {
    entries
        .iter()
        .filter(|entry| {
            #[cfg(test)]
            tests::record(|work| work.binding_visits += 1);
            entry.inherited
        })
        .map(|entry| (entry.name.clone(), entry.kind))
        .collect()
}

fn dial_kind(name: &str, dials: &[(String, forma::Kind)]) -> Option<forma::Kind> {
    for (candidate, kind) in dials {
        #[cfg(test)]
        tests::record(|work| work.comparisons += 1);
        if candidate == name {
            return Some(*kind);
        }
    }
    None
}

pub(super) fn unsaid(
    dials: &[(String, forma::Kind)],
    attr: &Attr,
    #[cfg(test)] entries: &[ThemeEntry],
) -> bool {
    #[cfg(test)]
    if tests::seeded(tests::Seed::Unsaid) {
        return tests::legacy(entries, attr);
    }
    let Expr::Str(name, _) = &attr.value else {
        return false;
    };
    let kind = dial_kind(name, dials);
    #[cfg(test)]
    tests::record(|work| {
        if kind.is_some() {
            work.hits += 1;
        } else {
            work.misses += 1;
        }
    });
    kind.is_some_and(|kind| unsaid_kind(kind, attr))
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
        #[cfg(test)]
        {
            if tests::seeded(tests::Seed::InheritedAttr) {
                return tests::legacy(&self.theme, attr);
            }
            if tests::seeded(tests::Seed::Rebuild) {
                return unsaid(&dials(&self.theme), attr, &self.theme);
            }
        }
        unsaid(
            &self.inherited_dials,
            attr,
            #[cfg(test)]
            &self.theme,
        )
    }
    pub(crate) fn without_inherited(&self, attrs: &[Attr]) -> Option<Vec<Attr>> {
        #[cfg(test)]
        if tests::seeded(tests::Seed::WithoutInherited) {
            let inherited = |a: &Attr| tests::legacy(&self.theme, a);
            return attrs
                .iter()
                .any(inherited)
                .then(|| attrs.iter().filter(|a| !inherited(a)).cloned().collect());
        }
        (!self.inherited_dials.is_empty() && attrs.iter().any(|a| self.inherited_attr(a))).then(
            || {
                attrs
                    .iter()
                    .filter(|a| !self.inherited_attr(a))
                    .cloned()
                    .collect()
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, time::Instant};

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub(super) enum Seed {
        InheritedAttr,
        Unsaid,
        WithoutInherited,
        Rebuild,
    }

    #[derive(Clone, Copy, Debug, Default)]
    pub(super) struct Work {
        pub(super) binding_visits: usize,
        pub(super) comparisons: usize,
        pub(super) hits: usize,
        pub(super) misses: usize,
        legacy_visits: usize,
    }

    thread_local! {
        // Scoped to one compile on the test thread.
        static TRIAL: Cell<Option<(Option<Seed>, Work)>> = const { Cell::new(None) };
    }

    pub(super) fn record(update: impl FnOnce(&mut Work)) {
        if let Some((seed, mut work)) = TRIAL.get() {
            update(&mut work);
            TRIAL.set(Some((seed, work)));
        }
    }

    pub(super) fn seeded(seed: Seed) -> bool {
        TRIAL.get().is_some_and(|(active, _)| active == Some(seed))
    }

    pub(super) fn legacy(entries: &[ThemeEntry], attr: &Attr) -> bool {
        let Expr::Str(name, _) = &attr.value else {
            return false;
        };
        entries
            .iter()
            .find(|entry| {
                record(|work| {
                    work.legacy_visits += 1;
                    work.comparisons += usize::from(entry.inherited);
                });
                entry.inherited && entry.name == *name
            })
            .is_some_and(|entry| unsaid_kind(entry.kind, attr))
    }

    fn accept(work: Work, size: usize, inherited: bool, mapped: bool) -> Result<(), String> {
        let binding_limit = size + usize::from(inherited);
        // Each pair has two style attributes. Filtering reads each at most
        // twice, with later binding only for the retained miss. Mapped
        // lowering reads both once more for the omission map.
        let comparisons_limit = (4 + 2 * usize::from(mapped)) * size * usize::from(inherited);
        let min_hits = size * usize::from(inherited);
        let misses_limit = (2 + usize::from(mapped) * (2 - usize::from(inherited))) * size;
        if work.legacy_visits != 0
            || work.binding_visits != binding_limit
            || work.comparisons > comparisons_limit
            || work.hits < min_hits
            || !(size..=misses_limit).contains(&work.misses)
        {
            return Err(format!(
                "{work:?}; legacy limit 0, binding limit {binding_limit}, comparison limit {comparisons_limit}, at least {min_hits} hits and {size}–{misses_limit} misses"
            ));
        }
        Ok(())
    }

    #[test]
    fn inherited_name_lookup_ignores_authored_declarations() {
        for size in [8, 64] {
            for inherited in [false, true] {
                let mut design = String::from("forma cost\n");
                if inherited {
                    design += "\ndials\n  dial: color = inherit\n";
                }
                design += "\ntheme\n";
                if inherited {
                    design += "  tint = dial\n";
                }
                for n in 0..size {
                    design += &format!("  authored{n} = #123456\n");
                }
                let word = if inherited { "tint" } else { "#123456" };
                let mut source = String::from("component App\n  view\n    column\n");
                for _ in 0..size {
                    source += &format!(
                        "      text \"a\" color=\"{word}\"\n      text \"b\" color=\"#123456\"\n"
                    );
                }
                let mut file = contract_syntax::parse(&source).unwrap();
                file.design = Some(contract_syntax::DesignSource {
                    path: "app.forma".into(),
                    home: "app.forma".into(),
                    text: design,
                    source_id: 1,
                    bindable: false,
                    package: None,
                    root: None,
                });
                let plan = check(&file, size, inherited, false);
                assert_eq!(check(&file, size, inherited, true), plan);
            }
        }
    }

    fn check(file: &File, size: usize, inherited: bool, mapped: bool) -> Vec<u8> {
        let checked = contract_types::check_all(file, mapped, crate::tags::style, None).unwrap();
        let analysis = contract_analyze::check(&checked).unwrap();
        let mut plan_bytes = Vec::new();
        for seed in [
            None,
            Some(Seed::InheritedAttr),
            Some(Seed::Unsaid),
            Some(Seed::WithoutInherited),
            Some(Seed::Rebuild),
        ] {
            TRIAL.set(Some((seed, Work::default())));
            let start = Instant::now();
            let (plan, _) =
                crate::lower_all(&checked, &analysis, None, mapped, crate::Profile::Web, None)
                    .unwrap();
            let elapsed = start.elapsed();
            let (_, work) = TRIAL.take().unwrap();
            assert_eq!(plan.nodes.len(), 1 + 2 * size);
            let result = accept(work, size, inherited, mapped);
            println!(
                "size={size} inherited={inherited} mapped={mapped} seed={seed:?} {work:?} ns={}",
                elapsed.as_nanos()
            );
            match seed {
                None => {
                    result.unwrap();
                    plan_bytes = plan.encode();
                }
                Some(seed) => {
                    assert_eq!(plan.encode(), plan_bytes, "seed changes the lowered plan");
                    if seed == Seed::Rebuild {
                        assert!(work.binding_visits > size + usize::from(inherited));
                    } else {
                        assert!(work.legacy_visits > 0);
                    }
                    println!("seed {seed:?} refused: {}", result.unwrap_err());
                }
            }
        }
        plan_bytes
    }
}
