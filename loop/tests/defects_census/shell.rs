use super::census::join;

// Recognize the direct command prefix of a unit. Shell control flow, substitutions, and wrapper
// bodies cannot establish scheduling. A literal cd only carries a directory across &&.
pub fn invocations(text: &str) -> Vec<(String, Vec<String>)> {
    let mut cwd = String::new();
    let mut invocations = Vec::new();
    let mut quote = None;
    let mut escaped = false;
    let mut start = 0;
    let mut comment = None;
    let mut chars = text.char_indices().chain(std::iter::once((text.len(), '\n'))).peekable();
    while let Some((index, ch)) = chars.next() {
        let next = chars.peek().map(|&(_, ch)| ch);
        if comment.is_some() && ch != '\n' {
            continue;
        }
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            escaped = true;
            continue;
        }
        if quote == Some(ch) {
            quote = None;
            continue;
        }
        if ch == '`' && quote != Some('\'') || ch == '$' && next == Some('(') && quote != Some('\'')
        {
            break;
        }
        if quote.is_some() {
            continue;
        }
        let and = ch == '&' && next == Some('&');
        let or = ch == '|' && next == Some('|');
        match ch {
            '\'' | '"' => {
                quote = Some(ch);
                continue;
            }
            '#' if index == start || text.as_bytes()[index - 1].is_ascii_whitespace() => {
                comment = Some(index);
                continue;
            }
            '(' | ')' | '{' | '}' => break,
            '<' if next == Some('<') => break,
            '&' if !and => break,
            '|' if !or => break,
            ';' | '\n' | '&' | '|' => (),
            _ => continue,
        }
        let Some(words) = shlex::split(&text[start..comment.take().unwrap_or(index)]) else {
            break;
        };
        let words = words
            .into_iter()
            .skip_while(|word| {
                word.split_once('=').is_some_and(|(key, _)| {
                    !key.is_empty() && key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                })
            })
            .collect::<Vec<_>>();
        let mut stop = or;
        match words.first().map(String::as_str) {
            Some("cd") => {
                let [_, path] = words.as_slice() else { break };
                let Some(path) = join(&cwd, path) else { break };
                if !and {
                    break;
                }
                cwd = path;
            }
            Some(
                "if" | "for" | "while" | "until" | "case" | "select" | "function" | "!" | "then"
                | "do" | "else" | "return" | "exit" | "exec" | "eval" | "source" | ".",
            ) => break,
            Some(command) => {
                stop |= and && !(words.len() == 1 && matches!(command, "true" | ":"));
                invocations.push((cwd.clone(), words));
            }
            None => stop |= and,
        }
        if stop {
            break;
        }
        start = if and { chars.next().unwrap().0 + 1 } else { index + 1 };
    }
    invocations
}
