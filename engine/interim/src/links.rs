use super::*;
use exact_kernel::NodeType::{Canvas, List};
use exact_plan::{Opcode, Stdlib};
use Stdlib::*;
// Selection and refusal share this roster; admission never takes optional function addresses.
macro_rules! roster {
    ($($field:ident),* $(,)?) => {
        struct Required { $($field: bool),* }
        impl Required {
            fn links(self) -> Links {
                Links { $($field: if self.$field { Links::ALL.$field } else { None }),* }
            }
            fn check(self, links: Links) -> Result<(), String> {
                let mut missing = vec![];
                $(if self.$field && links.$field.is_none() { missing.push(stringify!($field)); })*
                if missing.is_empty() { return Ok(()); }
                Err(format!("missing links: {}; supply these capability links", missing.join(", ")))
            }
        }
    };
}
roster!(
    router,
    lists,
    canvas,
    format,
    geometry,
    keyframes,
    surface_answer,
    grants,
    text_axes
);
impl Interim {
    /// The optional runner links selected by a delivered plan, before construction.
    /// Host data grants and text-axis admission await a runner-owned declaration.
    pub fn required_links(bytes: &[u8]) -> Result<Links, String> {
        let plan = Plan::decode(bytes).map_err(|e| e.to_string())?;
        Ok(requirements(&plan).links())
    }
}
pub(super) fn check(p: &Plan, links: Links) -> Result<(), String> {
    requirements(p).check(links)
}
fn requirements(p: &Plan) -> Required {
    let node = |kind| p.nodes.iter().any(|n| n.node_type == kind as u8);
    let (mut format, mut geometry) = (p.format.is_some(), false);
    p.each_code(&mut |c| {
        for i in exact_runner::vm::instructions(p.code(c)).flatten() {
            if i.op != Opcode::Call {
                continue;
            }
            match Stdlib::from_wire(i.args[0] as u8) {
                Some(
                    FormatTime | FormatDate | FormatNumber | ToFixed | FormatDecimal | FormatDay,
                ) => format = true,
                Some(
                    Frame | Measure | RangeFrame | ElementFromPoint | ElementsFromPoint
                    | QuerySelectorAll,
                ) => geometry = true,
                _ => {}
            }
        }
    });
    Required {
        router: p.router.is_some(),
        lists: node(List),
        canvas: node(Canvas),
        format,
        geometry,
        keyframes: !p.keyframes.is_empty(),
        surface_answer: p
            .resources
            .iter()
            .any(|r| p.str(r.source) == "exactSurface"),
        grants: false,
        text_axes: false,
    }
}
