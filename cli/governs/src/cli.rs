//! `exact governs <path>`: the handler its row of the operation table names.

use exact_diag::{ids, Applicability, Diagnostic, Fix, Range};
use exact_op::{Outcome, Request};

use crate::answer::{self, Answer, Scope};
use crate::record::Record;
use crate::tree;

fn explain(id: &str, title: impl Into<String>) -> Fix {
    Fix::command(title, Applicability::None, ["exact", "explain", id])
}

fn no_record(message: String, actual: &str) -> Outcome {
    let d = Diagnostic::new(ids::GOVERNS_NO_RECORD, message)
        .lost("Nothing ran.")
        .expected("a directory at or above the current one whose `llp/` holds the design record")
        .actual(actual)
        .fix(explain(
            ids::GOVERNS_NO_RECORD.name,
            "Run it inside the repository, on a path in it",
        ));
    Outcome::refused(vec![d])
}

/// The pattern to add for a path nothing governs: its top-level directory,
/// or the file itself at the root.
fn pattern_for(path: &str, kind: &str) -> String {
    match path.split_once('/') {
        Some((top, _)) => format!("{top}/"),
        None if kind == "directory" => format!("{path}/"),
        None => path.to_string(),
    }
}

fn findings(answer: &Answer, record: &Record) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for p in &record.problems {
        out.push(
            Diagnostic::new(ids::GOVERNS_MALFORMED, p.message.clone())
                .range(p.range.clone())
                .lost("What this header declares is not read.")
                .fix(explain(
                    ids::GOVERNS_MALFORMED.name,
                    "Write the header in the form llp/AGENTS.md states",
                )),
        );
    }
    for m in &answer.malformed {
        out.push(
            Diagnostic::new(ids::GOVERNS_MALFORMED, m.message.clone())
                .range(Range::in_text(m.file.as_str(), "", 0, 0))
                .lost("What this file declares is not read.")
                .fix(explain(ids::GOVERNS_MALFORMED.name, "Correct the file")),
        );
    }
    for u in &answer.unknown {
        let n = u.sites.len();
        let times = if n == 1 {
            "once".to_string()
        } else {
            format!("{n} times")
        };
        let mut d = Diagnostic::new(
            ids::GOVERNS_UNKNOWN_LLP,
            format!(
                "LLP {} is cited {times}, but the record has no document {}",
                u.number, u.number
            ),
        )
        .range(u.sites[0].clone())
        .expected(format!(
            "a document `llp/{}-<slug>.<type>.md`, in full or as a stub",
            u.number
        ))
        .actual("no document with that number")
        .fix(explain(
            ids::GOVERNS_UNKNOWN_LLP.name,
            format!(
                "Add a stub for LLP {} with its row in the map, or correct the citation",
                u.number
            ),
        ));
        for site in &u.sites[1..] {
            d = d.related(site.clone(), "also cited here");
        }
        out.push(d);
    }
    if answer.documents.is_empty() {
        let shown = if answer.path.is_empty() {
            "."
        } else {
            &answer.path
        };
        let add = pattern_for(&answer.path, answer.kind);
        out.push(
            Diagnostic::new(ids::GOVERNS_UNGOVERNED, format!("no LLP governs `{shown}`"))
                .lost("A change here meets no stated property and no check.")
                .expected(format!(
                    "a document whose `**Governs:**` line covers `{shown}`"
                ))
                .actual("no `**Governs:**` line covers it or anything in it")
                .fix(explain(
                    ids::GOVERNS_UNGOVERNED.name,
                    format!("Add `{add}` to the `**Governs:**` line of the LLP that decides it"),
                )),
        );
    }
    out
}

fn clip(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    let mut out: String = text.chars().take(width.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The checks for a terminal: three or more that differ only in a final
/// test name, with one gate, are one line.
fn grouped_checks(checks: &[answer::Check]) -> Vec<(Option<bool>, String, String, usize)> {
    let stem = |c: &answer::Check| -> Option<String> {
        let (head, last) = c.command.rsplit_once(' ')?;
        let named = c.command.starts_with("cargo test ")
            && last
                .chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_');
        named.then(|| head.to_string())
    };
    let mut out = Vec::new();
    let mut done = vec![false; checks.len()];
    for (i, c) in checks.iter().enumerate() {
        if done[i] {
            continue;
        }
        let group: Vec<usize> = match stem(c) {
            Some(head) => (i..checks.len())
                .filter(|&j| {
                    !done[j] && checks[j].gate == c.gate && stem(&checks[j]).as_ref() == Some(&head)
                })
                .collect(),
            None => vec![i],
        };
        if group.len() >= 3 {
            let head = stem(c).unwrap_or_default();
            let judged: usize = group.iter().map(|&j| checks[j].judges.len()).sum();
            out.push((
                c.gate,
                format!("{head} <test>, {} tests", group.len()),
                format!("judge {judged} properties; --json names each test"),
                group.len(),
            ));
            group.iter().for_each(|&j| done[j] = true);
        } else {
            out.push((
                c.gate,
                c.command.clone(),
                format!("judges {}", c.judges.join(", ")),
                1,
            ));
            done[i] = true;
        }
    }
    out
}

const SCREEN_LINES: usize = 40;

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A document's properties counted by status, as `24 holds, 1 fails`.
fn counts(d: &answer::Governing) -> String {
    ["holds", "fails", "unmeasured"]
        .iter()
        .filter_map(|status| {
            let n = d.properties.iter().filter(|p| p.status == *status).count();
            (n > 0).then(|| format!("{n} {status}"))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn owner_line(owner: &serde_json::Value) -> String {
    match owner["map"].as_str() {
        Some("absent") => "no ownership map (owners.toml) yet".to_string(),
        Some("malformed") => "owners.toml cannot be read; see the findings".to_string(),
        _ => match owner["entry"].as_object() {
            None => "owners.toml has no entry for it".to_string(),
            Some(entry) => entry
                .iter()
                .map(|(k, v)| match v.as_str() {
                    Some(s) => format!("{k} = {s}"),
                    None => format!("{k} = {v}"),
                })
                .collect::<Vec<_>>()
                .join("; "),
        },
    }
}

fn document_row(d: &answer::Governing) -> String {
    let mut note = format!("via {}", clip(&d.patterns.join(", "), 40));
    if !d.superseded_by.is_empty() {
        note.push_str(&format!(
            "; superseded by LLP {}",
            d.superseded_by.join(", LLP ")
        ));
    }
    if !d.properties.is_empty() {
        note.push_str(&format!(" · {}", counts(d)));
    }
    let mut row = format!("  LLP {}  {}  {}  {note}", d.number, d.status, d.file);
    if d.scope == Scope::Path {
        row.push_str(&format!("\n    {}", clip(&d.title, 92)));
    }
    row
}

struct Row {
    text: String,
    entries: usize,
}

impl Row {
    fn lines(&self) -> usize {
        self.text.split('\n').count()
    }
}

impl From<String> for Row {
    fn from(text: String) -> Self {
        Self { text, entries: 1 }
    }
}

fn write_section(out: &mut String, heading: &str, rows: &[Row], share: usize, json: &str) {
    out.push_str(&format!("\n{heading}\n"));
    let total_lines = rows.iter().map(Row::lines).sum::<usize>();
    let total_entries = rows.iter().map(|row| row.entries).sum::<usize>();
    let mut remaining = share - usize::from(total_lines > share);
    let mut shown = 0;
    for row in rows {
        let lines = row.lines();
        if lines > remaining {
            break;
        }
        out.push_str(&row.text);
        out.push('\n');
        remaining -= lines;
        shown += row.entries;
    }
    if shown < total_entries {
        out.push_str(&format!(
            "  and {} more; `{json}` lists every one\n",
            total_entries - shown
        ));
    }
}

fn json_command(asked: &str) -> String {
    let target = if asked.contains(['\r', '\n']) {
        let escaped = asked
            .replace('\\', "\\\\")
            .replace('\'', "\\'")
            .replace('\r', "\\r")
            .replace('\n', "\\n");
        format!("$'{escaped}'")
    } else {
        exact_diag::render_argv(&[asked.to_string()])
    };
    format!("exact governs {target} --json")
}

/// The answer for a person, in one screen. `asked` is the path as given.
pub fn render(a: &Answer, asked: &str) -> String {
    let shown = if a.path.is_empty() { "." } else { &a.path };
    let json = json_command(asked);
    let mut out = format!(
        "{shown} · {} · {} read, listed by {} · owner: {}",
        a.kind,
        plural(a.files_read, "file", "files"),
        a.files_from.word(),
        owner_line(&a.owner)
    )
    .replace(['\r', '\n'], " ");
    out.push('\n');

    let mut sections: Vec<(&str, Vec<Row>)> = Vec::new();
    let mut properties = Vec::new();
    for (scope, heading) in [
        (Scope::Path, "Governed by"),
        (Scope::Within, "Governing part of it"),
    ] {
        let mut docs: Vec<_> = a.documents.iter().filter(|d| d.scope == scope).collect();
        if scope == Scope::Within {
            docs.sort_by_key(|d| {
                let open = d.properties.iter().any(|p| p.status != "holds");
                (!open, d.status == "stub")
            });
        }
        if !docs.is_empty() {
            sections.push((
                heading,
                docs.iter().map(|d| document_row(d).into()).collect(),
            ));
        }
        properties.extend(docs.into_iter().flat_map(|d| &d.properties));
    }
    if !properties.is_empty() {
        out.push_str(&format!(
            "  `{json}` lists every property, with its statement and check\n"
        ));
    }
    let open: Vec<_> = properties
        .into_iter()
        .filter(|p| p.status != "holds")
        .collect();
    if !open.is_empty() {
        let width = open.iter().map(|p| p.id.len()).max().unwrap_or(0);
        sections.push((
            "Open properties",
            open.into_iter()
                .map(|p| {
                    format!(
                        "  {:<width$}  {:<10}  {}",
                        p.id,
                        p.status,
                        clip(&p.statement, 96usize.saturating_sub(width))
                    )
                    .into()
                })
                .collect(),
        ));
    }
    let sites: usize = a.decisions.iter().map(|d| d.sites).sum();
    let decisions = format!(
        "Decisions cited: {}, {}",
        plural(a.decisions.len(), "document", "documents"),
        plural(sites, "site", "sites")
    );
    let mut by_sites: Vec<_> = a.decisions.iter().collect();
    by_sites.sort_by(|x, y| y.sites.cmp(&x.sites).then(x.number.cmp(&y.number)));
    sections.push((
        &decisions,
        by_sites
            .into_iter()
            .map(|d| {
                let cited = clip(&d.sections.join(", "), 24);
                format!(
                    "  LLP {:<12} {:<4}  {:>10}  {:<24}  {}",
                    d.number,
                    d.status,
                    plural(d.sites, "site", "sites"),
                    cited,
                    clip(&d.title, 54)
                )
                .into()
            })
            .collect(),
    ));
    if !a.checks.is_empty() {
        sections.push((
            "Checks",
            grouped_checks(&a.checks)
                .into_iter()
                .map(|(gate, command, judges, entries)| {
                    let gate = match gate {
                        Some(true) => "gate",
                        Some(false) => "hourly",
                        None => "-",
                    };
                    Row {
                        text: format!(
                            "  {gate:<6}  {}  · {}",
                            clip(&command, 70),
                            clip(&judges, 60)
                        ),
                        entries,
                    }
                })
                .collect(),
        ));
    }

    // A blank line and heading for each section are charged before its rows.
    let count = sections.len();
    let headings = sections
        .iter()
        .map(|(heading, _)| 1 + heading.split('\n').count())
        .sum::<usize>();
    let available = SCREEN_LINES
        .checked_sub(out.lines().count() + headings)
        .filter(|lines| *lines / count >= 3)
        .expect("each governs section needs room for a titled row and an omission count");
    for (i, (heading, rows)) in sections.iter().enumerate() {
        let share = available / count + usize::from(i < available % count);
        write_section(&mut out, heading, rows, share, &json);
    }
    out
}

pub fn run(request: &Request) -> Outcome {
    let arg = request.target.as_deref().unwrap_or(".");
    let Some(root) = tree::find_root(&request.cwd) else {
        return no_record(
            "no directory at or above the current one holds `llp/`".into(),
            "no `llp/` at or above the current directory",
        );
    };
    let record = match Record::read(&root) {
        Ok(r) => r,
        Err(e) => {
            return no_record(
                format!("the record in `llp/` cannot be read: {e}"),
                "an unreadable `llp/`",
            );
        }
    };
    if record.documents.is_empty() && record.problems.is_empty() {
        return no_record(
            "`llp/` holds no design documents".into(),
            "no file `llp/NNNN-slug.type.md`",
        );
    }
    let Some(path) = tree::relative(&root, &request.cwd, arg) else {
        return no_record(
            format!("`{arg}` lies outside the repository whose record answers here"),
            "a path outside the repository",
        );
    };
    let answer = answer::answer(&root, &record, &path);
    let findings = findings(&answer, &record);
    let mut outcome = Outcome::new(
        serde_json::to_value(&answer).expect("an answer is JSON"),
        render(&answer, arg),
    );
    outcome.findings = findings;
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pattern_to_add_is_the_top_directory_or_the_root_file() {
        assert_eq!(pattern_for("tools/x/y.rs", "file"), "tools/");
        assert_eq!(pattern_for("tools", "directory"), "tools/");
        assert_eq!(pattern_for("Makefile", "file"), "Makefile");
    }
}
