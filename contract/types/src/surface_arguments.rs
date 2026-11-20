//! Checked type information carried from a view to publication.

use super::{ComponentTypes, Sink, Ty};
use contract_syntax::Span;
use std::collections::BTreeMap;

pub(super) type SurfaceArguments = BTreeMap<(u32, Span), Option<Vec<Ty>>>;

impl Sink {
    pub(super) fn surface_arguments(&mut self, instance: u32, span: Span, args: Vec<Ty>) {
        if let Some(surfaces) = &mut self.surfaces {
            surfaces
                .entry((instance, span))
                .and_modify(|previous| {
                    if previous.as_ref() != Some(&args) {
                        *previous = None;
                    }
                })
                .or_insert(Some(args));
        }
    }
}

impl ComponentTypes {
    /// A checked surface's argument types at its expanded component instance.
    pub fn surface_arguments(&self, instance: u32, span: Span) -> Option<&[Ty]> {
        self.surfaces.get(&(instance, span))?.as_deref()
    }
}
