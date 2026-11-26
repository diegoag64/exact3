use std::borrow::Cow;

const AUDIT: bool = option_env!("EXACT_CONTROL_AUDIT").is_some();
pub(crate) const ROW_PLACEMENT: &str =
    "if(node!==cursor)parent.insertBefore(node,cursor);else cursor=cursor.nextElementSibling;";
pub(crate) const VALUE: &str = if AUDIT { "/*control*/value" } else { "value" };
pub(crate) const PAYLOAD: &str = if AUDIT {
    "e.target./*control*/value"
} else {
    "e.target.value"
};
pub(crate) const CHECKED: &str = if AUDIT {
    "e.target./*control*/checked"
} else {
    "e.target.checked"
};
pub(crate) const NUMBER: &str = if AUDIT {
    "controlNumber(e.target./*control*/value,e.target.step,e.target.min,e.target.max)"
} else {
    "controlNumber(e.target.value,e.target.step,e.target.min,e.target.max)"
};
pub(crate) const CONTROL: &str = if AUDIT {
    "e.target.type==='checkbox'?e.target./*control*/checked:e.target.type==='range'?Number(e.target./*control*/value):e.target./*control*/value"
} else {
    "e.target.type==='checkbox'?e.target.checked:e.target.type==='range'?Number(e.target.value):e.target.value"
};

pub(crate) fn owned(template: &str) -> Cow<'_, str> {
    if !AUDIT {
        return template.into();
    }
    let mut chunks = template.split('.');
    let mut out = chunks.next().unwrap_or_default().to_owned();
    for chunk in chunks {
        let property = chunk
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .next();
        out.push('.');
        if matches!(property, Some("value" | "checked" | "selectedIndex")) {
            out.push_str("/*control*/");
        }
        out.push_str(chunk);
    }
    out.into()
}

pub(crate) fn routed_payload(index: u32, body: &str) -> String {
    format!("{{const p{index}={PAYLOAD};{body}}}")
}

pub(crate) fn binding_changed(node: u32, value: &str) -> String {
    format!("if(!n{node}.composing&&n{node}.{VALUE}!=={value})n{node}.{VALUE}={value};")
}

pub(crate) fn computed_change_binding(node: u32, value: &str, own: bool) -> String {
    let changed = if own {
        String::new()
    } else {
        format!("if(n{node}.model!==next)")
    };
    let write = binding_changed(node, "next");
    format!("{{const next=String({value});{changed}{{n{node}.model=next;{write}}}}}")
}

pub(crate) fn restore_direct_edit(turn: &str) -> String {
    format!(
        "if({turn}==='CommitRefused'){{const n=e.target;if(n.model!==undefined&&!n.composing&&!n._eventComposing&&n.{VALUE}!==n.model)n.{VALUE}=n.model;}}"
    )
}

pub(crate) fn event_ended() -> Cow<'static, str> {
    owned(
        "function repair(node){if(node.model!==undefined&&!node.composing&&!node._eventComposing&&node.value!==node.model)node.value=node.model;}",
    )
}

pub(crate) fn platform_ended(allow_unbound: bool, selection_edit: bool) -> Result<String, String> {
    let restore = if allow_unbound {
        "if(node.model!==undefined)node.value=node.model;"
    } else {
        "node.value=node.model;"
    };
    let (state, before, end) = if selection_edit {
        (
            "let before,model;",
            "before=node.value;model=node.model;",
            format!("const edited=node.model===model&&node.value!==before;before=model=null;if(e.data!==''||node._press&&edited)node._door(e);else{{{restore}}}"),
        )
    } else {
        (
            "",
            "",
            format!("if(e.data===''){{{restore}}}else node._door(e);"),
        )
    };
    let editor = parts(
        include_str!("row-input.js"),
        &[("state", state), ("before", before), ("end", &end)],
    )?;
    Ok(owned(&editor).into_owned())
}

pub(crate) fn row_binding() -> String {
    format!(
        "if(name==='value'){{node.model=String(value);if(!node.composing&&node.{VALUE}!==node.model)node.{VALUE}=node.model;}}else "
    )
}

pub(crate) fn window_draft_binding() -> String {
    format!("if(name==='value'){{const model=String(value),changed=!row.windowDraft||model!==(node.model??node.defaultValue);node.model=model;if(changed&&!node.composing&&node.{VALUE}!==model)node.{VALUE}=model;}}else ")
}

pub(crate) struct RowHooks {
    pub attrs: String,
    pub record: String,
    pub listeners: String,
    pub retire: String,
    pub retired_events: bool,
    pub retain_events: bool,
    pub control_dispatch: Option<bool>,
    pub window_rows: bool,
    pub window_items: bool,
    pub window_reach: bool,
    pub window_measured_reach: (bool, bool),
    pub window_scroll: bool,
    pub window_margin: (bool, Option<crate::events::reach::EdgeMargin>),
    pub contained_reach: bool,
    pub(crate) row_input: bool,
    pub(crate) unbound_input: bool,
    pub(crate) unbound_multi_input: bool,
    pub(crate) settle_cancelled_input: bool,
    pub(crate) input_editor: bool,
    pub after_patch: &'static str,
    pub mount: &'static str,
    pub(crate) stable_focus: bool,
    pub press: &'static str,
    pub click: &'static str,
}

impl Default for RowHooks {
    fn default() -> Self {
        Self {
            attrs: row_binding(),
            record: String::new(),
            listeners: String::new(),
            retire: String::new(),
            retired_events: false,
            retain_events: false,
            control_dispatch: None,
            window_rows: false,
            window_items: false,
            window_reach: false,
            window_measured_reach: (false, false),
            window_scroll: false,
            window_margin: (false, None),
            contained_reach: true,
            row_input: true,
            unbound_input: false,
            unbound_multi_input: false,
            settle_cancelled_input: false,
            input_editor: false,
            after_patch: "",
            mount: "",
            stable_focus: false,
            press: "node._press(e)",
            click: "if(row.tag!=='input')",
        }
    }
}

impl RowHooks {
    pub(crate) fn placement(&self) -> &'static str {
        if self.stable_focus {
            "if(node===cursor||!fresh&&node.contains(focus===undefined?focus=document.activeElement:focus))cursor=node.nextElementSibling;else parent.insertBefore(node,cursor);"
        } else {
            ROW_PLACEMENT
        }
    }

    pub(crate) fn remove(&self) -> String {
        if self.retire.is_empty() {
            "for(const node of old.values())node.remove();".into()
        } else {
            format!(
                "for(const node of old.values()){{{}node.remove();}}",
                self.retire
            )
        }
    }

    pub(crate) fn runtime(&self, input: &str, click: &str, inert: &str) -> Result<String, String> {
        parts(
            include_str!("../mutation-dom.js"),
            &[
                ("press", self.press),
                ("input", input),
                ("mount", self.mount),
                ("attrs", &self.attrs),
                ("record", &self.record),
                (
                    "window-children",
                    if self.window_items {
                        // A band can place existing slots without replaying their accepted contents.
                        "else if(row.windowPitch!==undefined)windowRows(node,row);else if(row.windowItem)windowPatchItem(node,row.windowItem);"
                    } else if self.window_rows {
                        "else if(row.windowPitch!==undefined)windowRows(node,row);"
                    } else {
                        ""
                    },
                ),
                ("inert", inert),
                ("click", click),
                ("focus", if self.stable_focus { ",focus" } else { "" }),
                ("placement", self.placement()),
                (
                    "selection",
                    if self.row_input {
                        "if(fresh&&row.tag==='input')node.setSelectionRange(0,0,'none');"
                    } else {
                        ""
                    },
                ),
                ("remove", &self.remove()),
                ("after-patch", self.after_patch),
            ],
        )
    }
}

#[cfg(test)]
pub(crate) fn row_runtime() -> String {
    platform_ended(false, false).unwrap()
        + &RowHooks::default()
            .runtime(
                "if(row.tag==='input'){input(node);}",
                "if(row.tag!=='input')node.onclick=row.press?node._door:null;",
                "",
            )
            .unwrap()
}

pub(crate) fn activate_direct(node: Option<u32>) -> String {
    let field = node.map_or_else(|| "n".to_owned(), |id| format!("n{id}"));
    let listeners = format!(
        "{field}.onbeforeinput=()=>{{{field}.ending=false}};{field}.addEventListener('compositionstart',()=>{{{field}.beforeComposition={field}.{VALUE};{field}.ending=false;{field}.composing=true}});{field}.addEventListener('compositionend',e=>{{{field}.composing=false;try{{{field}.oninput(e)}}finally{{delete {field}.beforeComposition;{field}.ending=true}}}});{field}.oninput=e=>{{if(e.isComposing||{field}.composing)return;e.stopPropagation();"
    );
    match node {
        Some(_) => listeners,
        None => format!("function input(n,run){{{listeners}run(e)}}}}"),
    }
}

pub(crate) fn parts(template: &str, values: &[(&str, &str)]) -> Result<String, String> {
    let mut text = template.to_owned();
    for (name, body) in values {
        text = crate::events::replace_once(&text, &format!("/*control.{name}*/"), body)?;
    }
    Ok(text)
}
