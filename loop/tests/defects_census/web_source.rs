use super::rust_source::quoted_end;
use regex::Regex;

pub struct Imports {
    token: Regex,
    module: Regex,
    dynamic: Regex,
    regexp: Regex,
}

impl Imports {
    pub fn new() -> Self {
        Self {
            token: Regex::new(r#"//|/\*|['"`/;(){}\[\]]|\b(?:import|export|await)\b"#).unwrap(),
            module: Regex::new(concat!(
                r#"^(?:import\s+|(?:import|export)\s+(?:[\w*$,\s]+(?:\{[\w*$,\s]+\}\s*)?|\{[\w*$,\s]+\}\s*)from\s*)"#,
                r#"(?:"(\.[^"\\\r\n]+)"|'(\.[^'\\\r\n]+)')"#,
            ))
            .unwrap(),
            dynamic: Regex::new(
                r#"^(?:await\s+)?import\s*\(\s*(?:"(\.[^"\\\r\n]+)"|'(\.[^'\\\r\n]+)')\s*\)[ \t]*(?:;|[\r\n]|$)"#,
            )
            .unwrap(),
            regexp: Regex::new(r"^/(?:\\[^\n]|\[(?:\\[^\n]|[^\]\\\n])*\]|[^/\\\[\n])+/[a-z]*").unwrap(),
        }
    }

    pub fn paths<'a>(&self, source: &'a str) -> Vec<&'a str> {
        let mut paths = Vec::new();
        let mut at = 0;
        let mut ends = Vec::new();
        let mut boundary = 0;
        while let Some(token) = self.token.find_at(source, at) {
            let tail = &source[token.end()..];
            at = token.end();
            match token.as_str() {
                "//" | "/*" => {
                    at += if token.as_str() == "//" {
                        tail.find('\n').unwrap_or(tail.len())
                    } else {
                        tail.find("*/").map_or(tail.len(), |end| end + 2)
                    };
                    if ends.is_empty() && source[boundary..token.start()].trim().is_empty() {
                        boundary = at;
                    }
                }
                "'" | "\"" => {
                    let Some(end) = quoted_end(source, at, source.as_bytes()[token.start()]) else {
                        break;
                    };
                    at = end;
                }
                "`" => {
                    let Some(end) = self.template_end(source, at, 0) else { break };
                    at = end;
                }
                "/" => {
                    let Some(end) = self.regexp_end(source, token.start()) else { break };
                    at = end;
                }
                "{" => ends.push("}"),
                "(" => ends.push(")"),
                "[" => ends.push("]"),
                "}" | ")" | "]" => {
                    if ends.pop() != Some(token.as_str()) {
                        break;
                    }
                    if ends.is_empty() && token.as_str() == "}" {
                        boundary = at;
                    }
                }
                ";" if ends.is_empty() => boundary = at,
                _ if ends.is_empty() => {
                    let rest = &source[token.start()..];
                    let prefix = &source[boundary..token.start()];
                    let line = prefix.rsplit('\n').next().unwrap();
                    // Static declarations can follow a semicolon-less statement on a new line.
                    // Dynamic calls must be direct statements following a recognized boundary.
                    let hit = self
                        .module
                        .captures(rest)
                        .filter(|_| {
                            prefix.trim().is_empty()
                                || prefix.contains('\n') && line.trim().is_empty()
                        })
                        .or_else(|| {
                            prefix.trim().is_empty().then(|| self.dynamic.captures(rest)).flatten()
                        });
                    if let Some(hit) = hit {
                        at = token.start() + hit[0].len();
                        paths.push(hit.get(1).or_else(|| hit.get(2)).unwrap().as_str());
                        boundary = at;
                    }
                }
                _ => (),
            }
        }
        paths
    }

    fn regexp_end(&self, source: &str, at: usize) -> Option<usize> {
        let before = source[..at].trim_end();
        let after_operator = before
            .ends_with(['=', '(', '[', '{', ':', ',', ';', '!', '?', '&', '|'])
            || before.ends_with("=>")
            || before.split(|ch: char| !ch.is_ascii_alphanumeric()).next_back() == Some("return");
        if after_operator {
            self.regexp.find(&source[at..]).map(|hit| at + hit.end())
        } else {
            None
        }
    }

    fn template_end(&self, source: &str, mut at: usize, depth: usize) -> Option<usize> {
        if depth == 32 {
            return None;
        }
        let bytes = source.as_bytes();
        while let Some(&byte) = bytes.get(at) {
            at += 1;
            match byte {
                b'`' => return Some(at),
                b'\\' => at += 1,
                b'$' if bytes.get(at) == Some(&b'{') => {
                    at = self.interpolation_end(source, at + 1, depth + 1)?;
                }
                _ => (),
            }
        }
        None
    }

    fn interpolation_end(&self, source: &str, mut at: usize, depth: usize) -> Option<usize> {
        let mut braces = 1;
        while let Some(token) = self.token.find_at(source, at) {
            at = token.end();
            let tail = &source[at..];
            match token.as_str() {
                "//" => at += tail.find('\n').unwrap_or(tail.len()),
                "/*" => at += tail.find("*/")? + 2,
                "'" | "\"" => at = quoted_end(source, at, source.as_bytes()[token.start()])?,
                "`" => at = self.template_end(source, at, depth)?,
                "/" => at = self.regexp_end(source, token.start())?,
                "{" => braces += 1,
                "}" => {
                    braces -= 1;
                    if braces == 0 {
                        return Some(at);
                    }
                }
                _ => (),
            }
        }
        None
    }
}
