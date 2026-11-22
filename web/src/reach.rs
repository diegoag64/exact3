//! Reach-end admission and selected browser geometry.
use exact_kernel::{NodeType, PropId};
use exact_plan::{BindingKind, EventKind, Plan};
const RUNTIME: &str = include_str!("reach.js");
const MARGIN: &str = r#"parts=(n.getAttribute('data-exact-margin')||'100%').trim().split(/\s+/),px=s=>parseFloat(s)*(s.endsWith('%')?port/100:1),before=px(parts[0]),after=px(parts[1]||parts[0]),"#;

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct EdgeMargin([(f64, bool); 2]);

impl Default for EdgeMargin {
    fn default() -> Self {
        Self([(100.0, true); 2])
    }
}

impl EdgeMargin {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        let mut parts = value.split_ascii_whitespace().map(|part| {
            let part = part.to_ascii_lowercase();
            let (number, percent) = match part.strip_suffix('%') {
                Some(number) => (number, true),
                None => (part.strip_suffix("px")?, false),
            };
            let number = number.parse::<f64>().ok()?;
            (number.is_finite() && number >= 0.0).then_some((number, percent))
        });
        let before = parts.next()??;
        let after = match parts.next() {
            Some(after) => after?,
            None => before,
        };
        parts.next().is_none().then_some(Self([before, after]))
    }

    pub(crate) fn nonzero(self) -> bool {
        self.0.iter().any(|(number, _)| *number > 0.0)
    }

    pub(crate) fn expressions(self, port: &str) -> [String; 2] {
        self.0.map(|(number, percent)| {
            if percent && number != 0.0 {
                format!("{number}*({port}/100)")
            } else {
                number.to_string()
            }
        })
    }
}

pub(crate) fn enabled(plan: &Plan) -> bool {
    plan.bindings
        .iter()
        .any(|b| b.kind == BindingKind::Prop && b.id == PropId::Virtualized as u16)
}
pub(crate) fn admit(plan: &Plan, site: usize) -> Result<(), String> {
    let node = plan.node(exact_plan::NodesId(site as u32));
    if !node
        .handlers
        .iter()
        .any(|h| plan.handler(h).event == EventKind::Reachend)
    {
        return Ok(());
    }
    let virtualized = node
        .bindings
        .iter()
        .map(|b| plan.binding(b))
        .any(|b| b.kind == BindingKind::Prop && b.id == PropId::Virtualized as u16);
    if node.node_type != NodeType::List as u8 || !virtualized {
        return Err("reachend needs list virtualized=true and its keyed rows".into());
    }
    Ok(())
}

pub(crate) fn runtime(
    window_rows: bool,
    contained: bool,
    retire: bool,
    (measured, measured_end): (bool, bool),
    start: bool,
    margin: bool,
    uniform: Option<EdgeMargin>,
) -> String {
    let uniform = uniform.filter(|_| !contained);
    let end_only = if start { "!start&&" } else { "" };
    let finish = if measured_end {
        // A reached rail can wait for the tail measurement or its queued publication.
        format!("if({end_only}window?.a&&(!armed||!(within||near&&(window.frame||!b)||window.scrolling)))window.a=null;")
    } else {
        String::new()
    };
    // The real tail supplies the box even when the observation supplies the forward bound.
    let live = "b.top<top+port+after";
    let forward = if measured_end {
        format!("({live}||near&&window.total>near)")
    } else {
        live.into()
    };
    let bounds = if start {
        "(window.slots.get(start?0:len-1)?.firstElementChild?.getBoundingClientRect()||{})"
    } else {
        "(window.slots.get(len-1)?.firstElementChild?.getBoundingClientRect()||{})"
    };
    let last = if start {
        "(start?window.next[0]:window.next.at(-1))?.key"
    } else {
        "window.next.at(-1)?.key"
    };
    let origin = "(window.port===n?n.getBoundingClientRect().top+n.clientTop:0)";
    let ordinary = "n.getBoundingClientRect().top+n.clientTop";
    let (init, geometry, owns, bounds, top, listen) = match (window_rows, contained) {
        (false, _) => (
            "", "last=n.lastElementChild,len=n.children.length,port=n.clientHeight".into(),
            "n.contains(end)&&", "last.getBoundingClientRect()".into(), ordinary.into(),
            "n.addEventListener('scroll',n._edgeQueue,{passive:true});",
        ),
        (true, false) => (
            "const window=windowLists.get(n);if(!window||window.rows!==window.next)return;",
            format!("len=window.next.length,last={last},port=window.height"),
            "", bounds.into(), origin.into(), "",
        ),
        (true, true) => (
            "const window=windowLists.get(n);if(window&&window.rows!==window.next)return;",
            format!("last=window?{last}:n.lastElementChild,len=window?.next.length??n.children.length,port=window?window.height:n.clientHeight"),
            "(window||n.contains(end))&&", format!("window?{bounds}:last.getBoundingClientRect()"),
            format!("window?{}{origin}:{ordinary}", if measured_end { "b&&" } else { "" }),
            "if(!windowLists.has(n))n.addEventListener('scroll',n._edgeQueue,{passive:true});",
        ),
    };
    let margin_read = if let Some(uniform) = uniform {
        let [before, after] = uniform.expressions("port");
        format!("before={before},after={after},")
    } else if margin {
        "[before,after]=listEdgeMargins(n,port),".into()
    } else {
        MARGIN.into()
    };
    let (settled, bounds, top, ready) = if measured_end {
        (
            String::new(),
            format!("window?.measured?.(last)===false?0:{bounds}"),
            if window_rows && contained {
                top
            } else {
                format!("b&&{top}")
            },
            "b&&",
        )
    } else {
        (
            if measured {
                "if(window?.measured&&!window.measured(last))return;".into()
            } else {
                String::new()
            },
            bounds,
            top,
            "",
        )
    };
    let source = crate::control_emission::parts(
        RUNTIME,
        &[
            ("retired", if retire { "||n._retired" } else { "" }),
            ("queue-start", if start {
                "let fire=row.press,neighbor;const start=row.event[0]==='reachstart',queue=start?'_startQueue':'_edgeQueue';if(n[queue]){n[queue](fire);return;}"
            } else { "if(n._edgeQueue){n._edgeQueue();return;}" }),
            ("window", init),
            ("geometry", &geometry),
            ("rearm", &if window_rows && !contained && !start {
                "armed||=end!==last||len>size;".to_owned()
            } else {
                let grew = if start { "len>size&&(!start||neighbor!==window.next[1]?.key)" } else { "len>size" };
                format!("if(!len||end&&{owns}(end!==last||{grew}))armed=true;")
            }),
            ("save-neighbor", if start { "if(start)neighbor=window.next[1]?.key;" } else { "" }),
            ("deliver", if start { "fire" } else { "n._eventRun" }),
            ("queue-end", if start {
                "n[queue]=next=>{if(typeof next==='function')fire=next;if(pending)return;pending=true;requestAnimationFrame(check);};"
            } else { "n._edgeQueue=()=>{if(pending)return;pending=true;requestAnimationFrame(check);};" }),
            ("initial", if start { "n[queue]();" } else { "n._edgeQueue();" }),
            ("settled", &settled),
            ("bounds", &bounds),
            ("margin", &margin_read),
            ("approached", &if measured_end {
                format!("near={end_only}window?.near?.(port,after,true),")
            } else { String::new() }),
            ("nonempty", &format!("{ready}{}", if window_rows {
                if contained { "(!window||b.bottom>b.top)&&" } else { "b.bottom>b.top&&" }
            } else { "" })),
            ("forward-bound", &forward),
            ("rearm-on-exit", if !window_rows { "if(!within)armed=true;" }
                else if contained { "if(!window&&!within)armed=true;" } else { "" }),
            ("finish", &finish),
            ("port-top", &top),
            ("listen", listen),
        ],
    )
    .expect("the edge template has one geometry and port origin");
    if margin && uniform.is_none() {
        format!(
            r#"function listEdgeMargins(n,port){{const [a,b=a]=(n.dataset.exactMargin||'100%').trim().split(/\s+/),px=s=>parseFloat(s)*(s.endsWith('%')?port/100:1);return [px(a),px(b)];}}{source}"#
        )
    } else {
        source
    }
}
