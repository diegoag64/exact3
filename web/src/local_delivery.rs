//! The local continuation cannot reference a request helper its template omits.
use std::collections::BTreeSet;

pub(super) fn check(script: &str) -> Result<(), String> {
    let delivery = include_str!("mutation.js")
        .split("/*delivery{*/")
        .skip(1)
        .filter_map(|part| part.split_once("/*}else{*/").map(|(delivery, _)| delivery));
    let mut omitted = BTreeSet::from(["routeGates", "requestFor", "carry", "encode"]);
    for part in delivery {
        omitted.extend(
            tokens(part).windows(3).filter_map(|words| {
                (words[0] == "function" && words[2] == "(").then_some(words[1])
            }),
        );
    }

    let words = tokens(script);
    let mut parents = vec![0];
    let mut scopes = Vec::with_capacity(words.len());
    let mut opening = Vec::new();
    let mut close = vec![None; words.len()];
    let mut scope = 0;
    for (index, &word) in words.iter().enumerate() {
        scopes.push(scope);
        match word {
            "{" => {
                parents.push(scope);
                scope = parents.len() - 1;
            }
            "}" => scope = parents[scope],
            _ => {}
        }
        match word {
            "(" | "[" | "{" => opening.push(index),
            ")" | "]" | "}" => {
                if let Some(start) = opening.pop() {
                    close[start] = Some(index);
                }
            }
            _ => {}
        }
    }

    let mut bound = BTreeSet::new();
    let mut declarations = BTreeSet::new();
    let mut bind = |start: usize, end: usize, scope| {
        for index in start..end {
            if omitted.contains(words[index]) && words.get(index + 1) != Some(&":") {
                bound.insert((scope, words[index]));
                declarations.insert(index);
            }
        }
    };
    for (index, &word) in words.iter().enumerate() {
        let start = index + 1;
        if matches!(word, "const" | "let" | "var") {
            let pattern = matches!(words.get(start), Some(&("[" | "{")));
            let end = if pattern {
                close[start].unwrap_or(start) + 1
            } else {
                start + 1
            };
            let inside_for = index >= 2 && words[index - 2..index] == ["for", "("];
            let body = inside_for
                .then(|| close[index - 1])
                .flatten()
                .map(|last| last + 1);
            let scope = body
                .filter(|&i| words.get(i) == Some(&"{"))
                .map_or(scopes[index], |i| scopes[i + 1]);
            bind(start, end.min(words.len()), scope);
        } else if word == "function" {
            let args = start + usize::from(words.get(start) != Some(&"("));
            if args > start {
                bind(start, start + 1, scopes[index]);
            }
            if let Some(Some(end)) = close.get(args) {
                if words.get(end + 1) == Some(&"{") {
                    bind(args + 1, *end, scopes[end + 2]);
                }
            }
        }
    }
    let references = words
        .iter()
        .copied()
        .enumerate()
        .filter_map(|(index, word)| {
            if !omitted.contains(word) || declarations.contains(&index) {
                return None;
            }
            let previous = index.checked_sub(1).map(|i| words[i]);
            match previous {
                Some("." | "?.") => None,
                Some("{" | ",") if words.get(index + 1) == Some(&":") => None,
                _ => Some((scopes[index], word)),
            }
        });
    for (mut scope, word) in references {
        while !bound.contains(&(scope, word)) {
            if scope == 0 {
                return Err(format!(
                    "Local continuation references omitted {word}; select the request delivery template"
                ));
            }
            scope = parents[scope];
        }
    }
    Ok(())
}

// Generated identifiers are ASCII. Template substitutions enter the same token stream.
fn tokens(mut rest: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let mut templates = Vec::new();
    while !rest.is_empty() {
        rest = rest.trim_start();
        let Some(&first) = rest.as_bytes().first() else {
            break;
        };
        if let Some(comment) = rest.strip_prefix("//") {
            rest = comment.split_once('\n').map_or("", |(_, tail)| tail);
            continue;
        }
        if let Some(comment) = rest.strip_prefix("/*") {
            rest = comment.split_once("*/").map_or("", |(_, tail)| tail);
            continue;
        }
        let substitution = first == b'}' && templates.last() == Some(&0);
        if first == b'`' || substitution {
            if substitution {
                templates.pop();
            }
            let (len, more) = literal(rest.as_bytes(), b'`');
            rest = &rest[len..];
            if more {
                templates.push(0);
            }
            words.push(if more { "," } else { "" });
            continue;
        }
        if let Some(depth) = templates.last_mut() {
            match first {
                b'{' => *depth += 1,
                b'}' => *depth -= 1,
                _ => {}
            }
        }
        if matches!(first, b'\'' | b'"') || first == b'/' && regex_after(words.last().copied()) {
            let (len, _) = literal(rest.as_bytes(), first);
            rest = &rest[len..];
            if first == b'/' {
                rest = rest.trim_start_matches(|c: char| c.is_ascii_alphabetic());
            }
            words.push("");
            continue;
        }
        let ident =
            |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '\u{200c}' | '\u{200d}');
        let len = if rest.starts_with("...") {
            3
        } else if rest.starts_with("?.") || rest.starts_with("++") || rest.starts_with("--") {
            2
        } else if ident(rest.chars().next().unwrap()) {
            rest.find(|c| !ident(c)).unwrap_or(rest.len())
        } else {
            rest.chars().next().unwrap().len_utf8()
        };
        let (word, tail) = rest.split_at(len);
        words.push(word);
        rest = tail;
    }
    words
}

fn regex_after(previous: Option<&str>) -> bool {
    matches!(
        previous,
        None | Some(
            "(" | "["
                | "="
                | ":"
                | ","
                | ";"
                | "!"
                | "?"
                | "{"
                | "|"
                | "&"
                | "^"
                | "~"
                | ">"
                | "return"
                | "throw"
                | "case"
                | "yield"
                | "typeof"
        )
    )
}

fn literal(bytes: &[u8], quote: u8) -> (usize, bool) {
    let mut i = 1;
    let mut class = false;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'[' if quote == b'/' => class = true,
            b']' if quote == b'/' => class = false,
            b'$' if quote == b'`' && bytes.get(i + 1) == Some(&b'{') => return (i + 2, true),
            ch if ch == quote && !class => return (i + 1, false),
            _ => {}
        }
        i += 1;
    }
    (bytes.len(), false)
}
