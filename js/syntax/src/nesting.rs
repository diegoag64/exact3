//! The parser, the lowering and the compiler recurse once per level of source
//! nesting. Before any of them runs, the source's nesting is bounded: every
//! open bracket is a level, and so is every token that can nest an expression
//! or a statement inside the one before it (an operator, `.`, `=>`, a keyword
//! such as `typeof`, `new` or `if`) until the statement or the list element it
//! belongs to ends. The count is conservative: a flat chain such as
//! `a + b + c` is a chain of nested nodes and counts as such.

/// The deepest nesting a module may have. At this depth parse, lowering and
/// compilation stay within [`STACK_BYTES`] in a development build.
pub const MAX_NESTING: usize = 1024;

/// The stack the recursive phases run on, on a target with threads.
pub const STACK_BYTES: usize = 64 << 20;

/// Runs `f` on a thread whose stack is [`STACK_BYTES`], so how deep the
/// frontend may recurse does not depend on the caller's thread. A target
/// without threads runs `f` in place.
pub fn on_large_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .stack_size(STACK_BYTES)
                .spawn_scoped(scope, f)
                .expect("spawn the frontend thread")
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        })
    }
    #[cfg(target_arch = "wasm32")]
    {
        f()
    }
}

/// A function boundary (`function`, `class`, `=>`) counts as this many levels:
/// compiling a nested function takes several times the stack of an operator.
const FUNCTION_WEIGHT: usize = 3;

#[derive(Clone, Copy, PartialEq)]
enum Last {
    /// Start of input, an operator, an open bracket or a separator.
    Operator,
    /// An identifier, a literal, or a closing bracket.
    Operand,
    /// A keyword after which a `/` starts a pattern (`return`, `typeof`, ...).
    Keyword,
}

/// Words that begin a statement or a declaration.
const STATEMENT_WORDS: &[&str] = &[
    "function", "class", "if", "for", "while", "do", "switch", "try", "return", "throw", "var",
    "let", "const", "break", "continue", "import", "export", "async",
];

const NESTING_WORDS: &[&str] = &[
    "typeof",
    "void",
    "delete",
    "await",
    "new",
    "in",
    "instanceof",
    "yield",
    "if",
    "else",
    "for",
    "while",
    "do",
    "with",
    "case",
    "return",
    "throw",
];

/// Returns the byte offset at which nesting first exceeds `limit`, if it does.
pub fn exceeds(source: &str, limit: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    // One counter per open bracket; the depth is the bracket count plus every
    // counter. Template substitutions are brackets closed by `}`.
    let mut levels: Vec<(u8, usize)> = vec![(0, 0)];
    let mut sum = 0usize;
    let mut last = Last::Operator;
    let mut newline = false;
    let mut after_paren = false;
    let mut i = 0;
    let mut templates: Vec<usize> = Vec::new();
    let deepest = |levels: &Vec<(u8, usize)>, sum: usize, at: usize| -> Option<usize> {
        (levels.len() - 1 + sum > limit).then_some(at)
    };
    macro_rules! count {
        ($at:expr) => {{
            levels.last_mut().unwrap().1 += 1;
            sum += 1;
            if let Some(at) = deepest(&levels, sum, $at) {
                return Some(at);
            }
        }};
    }
    macro_rules! reset {
        () => {{
            let top = levels.last_mut().unwrap();
            sum -= top.1;
            top.1 = 0;
        }};
    }
    while i < bytes.len() {
        let c = bytes[i];
        match c {
            b'\n' | b'\r' => {
                newline = true;
                i += 1;
                continue;
            }
            b' ' | b'\t' => {
                i += 1;
                continue;
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    newline |= bytes[i] == b'\n';
                    i += 1;
                }
                i += 2;
                continue;
            }
            _ => {}
        }
        let starts_operand = c.is_ascii_alphanumeric()
            || matches!(c, b'_' | b'$' | b'\'' | b'"' | b'`')
            || c == b'\\' && bytes.get(i + 1) == Some(&b'u')
            || c >= 0x80;
        // A line break between an operand and a plain word or literal ends a
        // statement (automatic semicolon insertion). After `)` the next line
        // may be the body of `if` or `while`; a template or a keyword such as
        // `in` continues the expression; an operator on either side does too.
        if newline && last == Last::Operand && !after_paren && starts_operand && c != b'`' {
            let end = word_end(bytes, i);
            if !matches!(&source[i..end], "in" | "instanceof") {
                reset!();
            }
        }
        newline = false;
        after_paren = c == b')';
        match c {
            b'\'' | b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != c {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
                last = Last::Operand;
            }
            b'`' => {
                // A template is a call when a tag precedes it.
                count!(i);
                i = template_tail(bytes, i + 1, &mut levels, &mut templates);
                if let Some(at) = deepest(&levels, sum, i) {
                    return Some(at);
                }
                last = Last::Operand;
            }
            b'}' if templates.last() == Some(&levels.len()) => {
                // The end of a substitution continues the template.
                sum -= levels.pop().map_or(0, |(_, n)| n);
                templates.pop();
                i = template_tail(bytes, i + 1, &mut levels, &mut templates);
                if let Some(at) = deepest(&levels, sum, i) {
                    return Some(at);
                }
                last = Last::Operand;
            }
            b'(' | b'[' | b'{' => {
                count!(i);
                levels.push((c, 0));
                if let Some(at) = deepest(&levels, sum, i) {
                    return Some(at);
                }
                i += 1;
                last = Last::Operator;
            }
            b')' | b']' | b'}' => {
                if levels.len() > 1 {
                    sum -= levels.pop().map_or(0, |(_, n)| n);
                }
                i += 1;
                last = Last::Operand;
                // After a block, a declaration or statement keyword begins a
                // sibling statement; it cannot continue an expression.
                if c == b'}' {
                    let next = skip_space(bytes, i);
                    if next < bytes.len() && bytes[next].is_ascii_alphabetic() {
                        let word = &source[next..word_end(bytes, next)];
                        if STATEMENT_WORDS.contains(&word) {
                            reset!();
                        }
                    }
                }
            }
            b';' | b',' => {
                // `if (a) x; else ...` nests the else branch in the `if`: the
                // count before a `;` comes back if `else` follows.
                if c == b';' {
                    let next = skip_space(bytes, i + 1);
                    if source[next..].starts_with("else") && word_end(bytes, next) == next + 4 {
                        i += 1;
                        last = Last::Operator;
                        continue;
                    }
                }
                reset!();
                i += 1;
                last = Last::Operator;
            }
            b'/' if last != Last::Operand => {
                // A regular expression literal.
                i += 1;
                let mut class = false;
                while i < bytes.len() && (class || bytes[i] != b'/') && bytes[i] != b'\n' {
                    match bytes[i] {
                        b'\\' => i += 1,
                        b'[' => class = true,
                        b']' => class = false,
                        _ => {}
                    }
                    i += 1;
                }
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                    i += 1;
                }
                last = Last::Operand;
            }
            _ if starts_operand => {
                let start = i;
                i = word_end(bytes, i);
                let word = &source[start..i];
                if matches!(word, "function" | "class") {
                    for _ in 0..FUNCTION_WEIGHT {
                        count!(start);
                    }
                    last = Last::Keyword;
                } else if NESTING_WORDS.contains(&word) {
                    count!(start);
                    last = Last::Keyword;
                } else {
                    last = Last::Operand;
                }
            }
            b'=' if bytes.get(i + 1) == Some(&b'>') => {
                for _ in 0..FUNCTION_WEIGHT {
                    count!(i);
                }
                i += 2;
                last = Last::Operator;
            }
            _ => {
                // A run of punctuation is one or more operators; each nests.
                count!(i);
                i += 1;
                last = Last::Operator;
            }
        }
    }
    None
}

/// Skips template text from `i` to the closing backquote or into a
/// substitution, which opens a level; returns the next index.
fn template_tail(
    bytes: &[u8],
    mut i: usize,
    levels: &mut Vec<(u8, usize)>,
    templates: &mut Vec<usize>,
) -> usize {
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'`' => return i + 1,
            b'$' if bytes.get(i + 1) == Some(&b'{') => {
                levels.push((b'$', 0));
                templates.push(levels.len());
                return i + 2;
            }
            _ => i += 1,
        }
    }
    i
}

/// The end of the identifier, keyword or number starting at `i`; a number
/// keeps its decimal point.
fn word_end(bytes: &[u8], mut i: usize) -> usize {
    let number = bytes[i].is_ascii_digit();
    while i < bytes.len() {
        match bytes[i] {
            // A Unicode escape is part of an identifier.
            b'\\' if bytes.get(i + 1) == Some(&b'u') => {
                i += 2;
                if bytes.get(i) == Some(&b'{') {
                    while i < bytes.len() && bytes[i] != b'}' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'_' | b'$' => i += 1,
            b'.' if number => i += 1,
            b if b.is_ascii_alphanumeric() || b >= 0x80 => i += 1,
            _ => break,
        }
    }
    i.min(bytes.len())
}

/// The index of the next byte that is not white space or a comment.
fn skip_space(bytes: &[u8], mut i: usize) -> usize {
    loop {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if bytes.get(i) == Some(&b'/') && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if bytes.get(i) == Some(&b'/') && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i += 2;
        } else {
            return i.min(bytes.len());
        }
    }
}
