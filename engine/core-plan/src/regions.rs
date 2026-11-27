use super::{
    binding_name, catalog,
    support::{lookup, Field, Lower},
};
use exact_core::scene_delta::StringProperty;
use exact_core_regions::template::{Property, Template};
use exact_plan::Plan;
pub fn shape(p: &Plan) -> Result<Template, &'static str> {
    Template::read(
        p,
        |id| catalog::name(catalog::NODES, u16::from(id)),
        |b| match lookup(&binding_name(b)) {
            Some(Lower::Property(Field::Text)) => Some(Property::Text),
            Some(Lower::Property(Field::String(StringProperty::TestId))) => Some(Property::TestId),
            _ => None,
        },
    )
}
