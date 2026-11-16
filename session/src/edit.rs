//! The typed edit (LLP 1172.020 E3, LLP 1172.025 A2a): the value the app's source writes for
//! a numeric property (a length such as `gap` in pixels, or a number such as `opacity`) on
//! the element whose `testId` it writes as a literal, set to a finite number. It is checked here before any host is asked: the value's type, the target,
//! and the whole app compiled with the edited source in memory. Nothing here writes a file.
use std::path::{Path, PathBuf};

/// Why an edit is refused, each as its own finding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The value is not of the property's type, or the property takes no number.
    Type(String),
    /// No element writes the test id, or it does not author the property as a number.
    Target(String),
    /// The edited app would not compile.
    Compile(String),
}

impl Refusal {
    pub fn message(&self) -> &str {
        let (Refusal::Type(m) | Refusal::Target(m) | Refusal::Compile(m)) = self;
        m
    }
}

/// A checked edit of one source file: its text before and after, and the changed lines.
#[derive(Clone, Debug)]
pub struct Edit {
    pub path: PathBuf,
    pub before: String,
    pub after: String,
    pub diff: Vec<String>,
}

/// The value as Contract writes a number, if the property takes one and it is finite.
fn typed(property: &str, value: &str) -> Result<String, Refusal> {
    use contract_lower::tags::AttrTarget;
    let rows = match contract_lower::style_names::lookup(property) {
        Some(AttrTarget::Styles(rows)) => rows,
        _ => {
            let no = format!("`{property}` is no style property an element authors");
            return Err(Refusal::Type(format!("{no}; set one such as `gap`")));
        }
    };
    let numeric = |r: &_| ["dimension", "f32"].contains(&&*contract_lower::vocab::codec(*r));
    if !rows.iter().all(numeric) {
        let kind = format!("`{property}` takes no number");
        let fix = "set its value in the source, or a token it reads with `set-token`";
        return Err(Refusal::Type(format!("{kind}; {fix}")));
    }
    match value.trim().parse::<f64>() {
        Ok(n) if n.is_finite() && value.trim() == value => Ok(format!("{n}")),
        _ => Err(Refusal::Type(format!(
            "`{property}` takes a number, such as 16 for 16 pixels, not `{value}`"
        ))),
    }
}

/// `text` with the edit applied, and its changed lines as `-old`, `+new`.
pub fn apply(
    text: &str,
    test_id: &str,
    property: &str,
    value: &str,
) -> Result<(String, Vec<String>), Refusal> {
    use contract_syntax::{Expr, Node};
    let number = typed(property, value)?;
    let file = contract_syntax::parse(text)
        .map_err(|e| Refusal::Compile(format!("the source does not parse: {}", e.message)))?;
    let views = file.components.iter().chain(&file.members);
    let mut elements = views.flat_map(|c| Node::walk(&c.view));
    let tested = |attrs: &[contract_syntax::Attr]| {
        let id = attrs.iter().find(|a| a.name == "testId");
        matches!(id.map(|a| &a.value), Some(Expr::Str(s, _)) if s == test_id)
    };
    let attrs = elements
        .find_map(|n| match n {
            Node::Element { attrs, .. } if tested(attrs) => Some(attrs),
            _ => None,
        })
        .ok_or_else(|| {
            let none = format!("no element of the app's source writes testId \"{test_id}\"");
            Refusal::Target(format!("{none}; name a test id written as a literal"))
        })?;
    let authored = attrs.iter().find(|a| a.name == property && a.written);
    let Some(Expr::Number(_, at)) = authored.map(|a| &a.value) else {
        let what = format!("`{test_id}` does not author `{property}` as a number");
        let fix = "set a property it authors; adding or removing one is another edit";
        return Err(Refusal::Target(format!("{what}; {fix}")));
    };
    let mut lines: Vec<&str> = text.split('\n').collect();
    let line = lines[at.line as usize - 1];
    let (from, to) = (at.col as usize - 1, at.end_col as usize - 1);
    let edited = format!("{}{number}{}", &line[..from], &line[to..]);
    let diff = vec![format!("-{line}"), format!("+{edited}")];
    lines[at.line as usize - 1] = &edited;
    Ok((lines.join("\n"), diff))
}

/// The edit of the app at `app` (its directory), checked: typed, targeted, and compiled.
pub fn check(app: &Path, test_id: &str, property: &str, value: &str) -> Result<Edit, Refusal> {
    let path = app.join("app.contract");
    let unread = |e: std::io::Error| Refusal::Compile(format!("{}: {e}", path.display()));
    let before = std::fs::read_to_string(&path).map_err(unread)?;
    let (after, diff) = apply(&before, test_id, property, value)?;
    let texts = vec![(path.clone(), after.clone())];
    contract::with_contract_texts(texts, || contract::compile_path(&path)).map_err(|e| {
        let why = format!("the edited app does not compile: {}", e.message);
        Refusal::Compile(format!("{why}; give a value the property takes"))
    })?;
    Ok(Edit {
        path,
        before,
        after,
        diff,
    })
}
