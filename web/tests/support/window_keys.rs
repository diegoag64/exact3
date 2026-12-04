use oxc_allocator::Allocator;
use oxc_parser::{config::TokensParserConfig, Kind, Parser};
use oxc_span::SourceType;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::Path,
};

pub const SHORT_KEY_REFUSAL: &str =
    "a document with kept measured windows emits a short repeat key";

fn chunk_path(token: &str) -> Option<&str> {
    let path = token.strip_prefix("\"/")?.strip_suffix('"')?;
    let digest = path.strip_prefix("regions/")?.strip_suffix(".js")?;
    let base64url = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';
    (digest.len() == 43 && digest.bytes().all(base64url)).then_some(path)
}

#[derive(Default)]
struct Script {
    holder: bool,
    short: bool,
    chunks: BTreeSet<String>,
}

impl Script {
    fn scan(source: &str) -> Result<Self, String> {
        let arena = Allocator::default();
        let parsed = Parser::new(&arena, source, SourceType::unambiguous())
            .with_config(TokensParserConfig)
            .parse();
        if let Some(error) = parsed.diagnostics.into_iter().next() {
            return Err(format!("could not tokenize script: {}", error.message));
        }
        let mut template_depth = 0;
        let mut tokens = Vec::new();
        for token in parsed.tokens {
            match token.kind() {
                Kind::TemplateHead => {
                    if template_depth == 0 {
                        tokens.push("");
                    }
                    template_depth += 1;
                }
                Kind::TemplateTail => template_depth -= 1,
                _ if template_depth != 0 => {}
                Kind::NoSubstitutionTemplate | Kind::RegExp => tokens.push(""),
                _ => tokens.push(token.span().source_text(source)),
            }
        }
        let holder = ["const", "windowHeights", "=", "new", "Map", "(", ")", ";"];
        let mut script = Self {
            holder: tokens.windows(holder.len()).any(|words| words == holder),
            short: tokens.windows(7).any(|words| {
                matches!(words, ["const", "k", "=", literal, "+", "key", ";"]
                    if literal.strip_prefix("'r").and_then(|id| id.strip_suffix(":'"))
                        .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())))
            }),
            ..Self::default()
        };
        // The cold door fetches the continuation. Both name view chunks in route manifests.
        let continuation =
            tokens
                .iter()
                .enumerate()
                .filter_map(|(i, token)| match tokens.get(..i)? {
                    [.., "get" | "read", "("] | [.., "get", "(", "[", ","] => chunk_path(token),
                    _ => None,
                });
        script.chunks.extend(continuation.map(str::to_owned));
        let cold_door = !script.chunks.is_empty();
        for (index, words) in tokens.windows(3).enumerate() {
            if matches!(words, ["const" | "let", "regionPaths", "="])
                || cold_door && matches!(words, ["const" | "let", "rows", "="])
            {
                let mut depth = 0;
                for token in &tokens[index + 3..] {
                    match *token {
                        "," | ";" if depth == 0 => break,
                        "(" | "[" | "{" => depth += 1,
                        ")" | "]" | "}" => depth -= 1,
                        _ => {}
                    }
                    if let Some(path) = chunk_path(token) {
                        script.chunks.insert(path.into());
                    }
                }
            }
        }
        Ok(script)
    }
}

fn check(
    source: &str,
    chunks: &mut HashMap<String, Result<Script, String>>,
    dir: &Path,
) -> Result<(), String> {
    if !source.contains("windowHeights") && !source.contains("/regions/") {
        return Ok(());
    }
    let mut pending = BTreeSet::new();
    let mut holder = false;
    let mut short = false;
    let mut html = source;
    while let Some((_, tail)) = html.split_once("<script") {
        html = tail;
        if !tail.starts_with(|ch: char| ch.is_whitespace() || ch == '>') {
            continue;
        }
        let Some((tag, body)) = tail.split_once('>') else {
            break;
        };
        let Some((body, tail)) = body.split_once("</script>") else {
            break;
        };
        html = tail;
        if tag.contains(r#"type="application/json""#) || tag.contains(r#"type="importmap""#) {
            continue;
        }
        let script = Script::scan(body)?;
        holder |= script.holder;
        short |= script.short;
        pending.extend(script.chunks);
    }
    let mut seen = BTreeSet::new();
    while let Some(path) = pending.pop_first() {
        if !seen.insert(path.clone()) {
            continue;
        }
        let script = chunks
            .entry(path.clone())
            .or_insert_with(|| {
                fs::read_to_string(dir.join(&path))
                    .map_err(|error| error.to_string())
                    .and_then(|source| Script::scan(&source))
                    .map_err(|error| format!("script chunk {path}: {error}"))
            })
            .as_ref()
            .map_err(Clone::clone)?;
        holder |= script.holder;
        short |= script.short;
        pending.extend(script.chunks.iter().cloned());
    }
    if holder && short {
        return Err(SHORT_KEY_REFUSAL.into());
    }
    Ok(())
}

pub fn check_tree(dir: &Path, name: &str, failures: &mut Vec<String>) -> usize {
    fn walk(
        dir: &Path,
        root: &Path,
        name: &str,
        chunks: &mut HashMap<String, Result<Script, String>>,
        failures: &mut Vec<String>,
    ) -> usize {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) => {
                failures.push(format!("{name}: cannot read {}: {error}", dir.display()));
                return 0;
            }
        };
        let mut count = 0;
        for entry in entries {
            let path = match entry {
                Ok(entry) => entry.path(),
                Err(error) => {
                    failures.push(format!(
                        "{name}: cannot read an entry in {}: {error}",
                        dir.display()
                    ));
                    continue;
                }
            };
            if path.is_dir() {
                count += walk(&path, root, name, chunks, failures);
            } else if path.extension().is_some_and(|ext| ext == "html") {
                let result = fs::read_to_string(&path)
                    .map_err(|error| error.to_string())
                    .and_then(|source| check(&source, chunks, root));
                count += 1;
                if let Err(reason) = result {
                    let document = path.strip_prefix(root).unwrap();
                    failures.push(format!("{name}/{}: {reason}", document.display()));
                }
            }
        }
        count
    }

    let count = walk(dir, dir, name, &mut HashMap::new(), failures);
    if count == 0 {
        failures.push(format!("{name}: publication has no checked HTML documents"));
    }
    count
}
