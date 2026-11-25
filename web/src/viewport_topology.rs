//! Browser posture and viewport segments rendered only for selected viewport reads.

use super::{quote, value, viewport_size, Checked, Plan};
use exact_runner::{
    viewport::Viewport,
    viewport_reads::{Constant, Media, Reads},
};

#[derive(Clone, Copy)]
pub(super) enum Field {
    Posture,
    Horizontal,
    Vertical,
}

impl Field {
    const ALL: [Self; 3] = [Self::Posture, Self::Horizontal, Self::Vertical];

    pub(super) fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|field| field.name() == name)
    }

    fn name(self) -> &'static str {
        match self {
            Self::Posture => "devicePosture",
            Self::Horizontal => "horizontalViewportSegments",
            Self::Vertical => "verticalViewportSegments",
        }
    }

    fn watcher(self) -> &'static str {
        match self {
            Self::Posture => "platformDevicePosture",
            Self::Horizontal => "platformHorizontalViewportSegments",
            Self::Vertical => "platformVerticalViewportSegments",
        }
    }

    pub(super) fn read(self) -> String {
        format!("{}.read()", self.watcher())
    }

    fn axis(self) -> Option<&'static str> {
        match self {
            Self::Posture => None,
            Self::Horizontal => Some("horizontal"),
            Self::Vertical => Some("vertical"),
        }
    }

    pub(super) fn valid(self, input: &str) -> String {
        match self {
            Self::Posture => format!("({input}==='continuous'||{input}==='folded')"),
            Self::Horizontal | Self::Vertical => {
                format!("Number.isInteger({input})&&{input}>=1&&{input}<=4294967295")
            }
        }
    }
}

pub(super) struct Watches(Vec<Field>);

impl Watches {
    pub(super) fn new(reads: &Reads) -> Self {
        Self(
            Field::ALL
                .into_iter()
                .filter(|field| reads.reads(field.name()))
                .collect(),
        )
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn install(&self, script: &mut String, changed: &str) {
        use std::fmt::Write;
        if self.0.iter().any(|f| f.axis().is_none()) {
            script.push_str(include_str!("viewport-posture.js"));
        }
        if self.0.iter().any(|f| f.axis().is_some()) {
            script.push_str(include_str!("viewport-segments.js"));
        }
        for &field in &self.0 {
            let watcher = field.watcher();
            if let Some(axis) = field.axis() {
                write!(
                    script,
                    "const {watcher}=watchViewportSegments('{axis}',{changed});"
                )
                .unwrap();
            } else {
                write!(script, "const {watcher}=watchViewportPosture({changed});").unwrap();
            }
        }
    }

    pub(super) fn close(&self, script: &mut String) {
        use std::fmt::Write;
        for &field in &self.0 {
            write!(script, "{}.close();", field.watcher()).unwrap();
        }
    }

    pub(super) fn refresh(&self, script: &mut String) {
        use std::fmt::Write;
        for &field in &self.0 {
            write!(script, "{}.refresh();", field.watcher()).unwrap();
        }
    }
}

/// Hide the mount only while the measured answers differ from the snapshot.
pub(crate) fn paint_guard(
    plan: &Plan,
    document: bool,
    painted: Option<&exact_runner::viewport_reads::Reads>,
) -> Checked<String> {
    if !document {
        return Err(
            "an embedded mount does not measure itself yet; publish a standalone document".into(),
        );
    }
    let all = Reads::of(plan);
    let reads = painted.unwrap_or(&all);
    let topology = Watches::new(reads);
    if topology.is_empty() {
        let pointer_only =
            crate::viewport_pointer::declared(plan) && !all.reads("width") && !all.reads("height");
        let topology_unpainted =
            !Watches::new(&all).is_empty() && !reads.reads("width") && !reads.reads("height");
        if pointer_only || topology_unpainted {
            return Ok(String::new());
        }
    }
    let baked = Viewport::default();
    let mut differences = Vec::new();
    let mut inputs = Vec::new();
    for (field, size) in [("width", baked.width), ("height", baked.height)] {
        if !reads.reads(field) {
            continue;
        }
        let input = format!("v[{}]", inputs.len());
        inputs.push(viewport_size(field).expect("admitted size"));
        if let Some(media) = reads.media_for(field) {
            for m in media {
                differences.push(format!(
                    "({})!=={}",
                    viewport_comparison(&m, &input)?,
                    m.holds(&baked)
                ));
            }
        } else {
            differences.push(format!("{input}!=={size}"));
        }
    }
    let resize = !inputs.is_empty() || topology.is_empty();
    let mut inputs: Vec<_> = inputs.into_iter().map(str::to_owned).collect();
    let mut valid = if topology.is_empty() {
        "v.every(n=>Number.isInteger(n)&&n>=0)".into()
    } else {
        let sizes = inputs.len();
        format!("v.slice(0,{sizes}).every(n=>Number.isInteger(n)&&n>=0)")
    };
    for &field in &topology.0 {
        use std::fmt::Write;
        let input = format!("v[{}]", inputs.len());
        inputs.push(field.read());
        write!(valid, "&&{}", field.valid(&input)).unwrap();
        let baked = baked.field(field.name()).expect("admitted viewport fact");
        differences.push(format!("{input}!=={}", value(&baked)?));
    }
    if !topology.is_empty() {
        valid = format!("({valid})");
    }
    let mut install = String::new();
    let mut close = String::new();
    topology.install(&mut install, "check");
    topology.close(&mut close);
    if resize {
        install.push_str("addEventListener('resize',check);");
        close.push_str("removeEventListener('resize',check);");
    }
    let inputs = inputs.join(",");
    let condition = if differences.is_empty() {
        "false".into()
    } else {
        differences.join("||")
    };
    let guard = format!(
        "<script>(()=>{{const root=document.currentScript.parentElement,guard=document.createElement('style');guard.dataset.exactViewportPending='';guard.textContent='@media screen{{body,body *{{visibility:hidden!important}}}}';const check=()=>{{const v=[{inputs}];if(!{valid})return;if({condition})document.head.append(guard);else guard.remove();}},reveal=()=>{{guard.remove();clearTimeout(timer);{close}removeEventListener('error',reveal);delete root._viewportReveal;}},timer=setTimeout(reveal,1000);root._viewportReveal=reveal;addEventListener('error',reveal);{install}check();document.currentScript.remove();}})();</script>"
    );
    Ok(guard)
}

pub(super) fn viewport_comparison(media: &Media, input: &str) -> Checked<String> {
    use exact_plan::Opcode::*;
    let op = match media.op {
        Lt => "<",
        Le => "<=",
        Gt => ">",
        Ge => ">=",
        Eq => "===",
        Ne => "!==",
        _ => return Err("viewport comparison has no web operator; use a size comparison".into()),
    };
    let constant = match &media.constant {
        Constant::Number(v) => v.to_string(),
        Constant::Str(v) => quote(v),
        Constant::Bool(v) => v.to_string(),
    };
    Ok(format!("{input}{op}{constant}"))
}
