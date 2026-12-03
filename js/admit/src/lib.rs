//! Total `(origin × position × guard)` JS/TS static admission pass
//! (LLP 1192 D3.1, amending LLP 1172.005 E17).
//!
//! Static admission pairs with execution-realm defense in depth (disabling
//! string code generation / CSP without `'unsafe-eval'`).
#![forbid(unsafe_code)]

mod lex;
use lex::{import_meta_at, is_member_op, tokenize, Tok, TokKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleOrigin {
    AppAuthored,
    NodeModules,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GrantedCapabilities {
    pub clock: bool,
    pub timers: bool,
    pub crypto_random: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    AdmittedGuardedProbe,
    AdmittedBridgedE14,
    AdmittedLazyTrap,
    Refused,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub symbol: String,
    pub line: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub in_function: bool,
    /// When `true`, the finding is an object-literal shorthand property (`{ window }`)
    /// so trap rewriting emits `window: (()=>{throw ...})()` to preserve valid JS syntax.
    pub shorthand_key: bool,
    pub disposition: Disposition,
    pub reason: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdmissionReport {
    pub findings: Vec<Finding>,
    pub admitted_traps: Vec<Finding>,
    pub bridged_e14: Vec<Finding>,
    pub guarded_probes: Vec<Finding>,
}

impl AdmissionReport {
    /// Strict admission passes ONLY when zero refusals AND zero unwrapped lazy
    /// traps exist (fail-closed when no trap-rewriting pass has run).
    pub fn passed(&self) -> bool {
        self.findings.is_empty() && self.admitted_traps.is_empty()
    }

    /// Passes once the bundler's lazy-trap rewriter wraps every site in `admitted_traps`.
    pub fn passed_after_trap_rewrite(&self) -> bool {
        self.findings.is_empty()
    }
}

fn is_foreign_global(name: &str) -> bool {
    matches!(
        name,
        "window"
            | "document"
            | "process"
            | "global"
            | "self"
            | "top"
            | "parent"
            | "frames"
            | "opener"
            | "content"
            | "navigator"
            | "localStorage"
    )
}

fn is_nondeterministic_global(name: &str) -> bool {
    matches!(name, "setInterval" | "setImmediate" | "XMLHttpRequest")
}

/// Explicit ECMA-262 allowlist of pure deterministic `Math` constants and functions.
/// Every non-allowlisted property (including `random`, `valueOf`, `toString`,
/// `constructor`, `__proto__`) is denied or gated so `Math.valueOf()` cannot leak `Math`.
fn is_safe_math_member(prop: &str) -> bool {
    matches!(
        prop,
        "E" | "LN10"
            | "LN2"
            | "LOG2E"
            | "LOG10E"
            | "PI"
            | "SQRT1_2"
            | "SQRT2"
            | "abs"
            | "acos"
            | "acosh"
            | "asin"
            | "asinh"
            | "atan"
            | "atanh"
            | "atan2"
            | "cbrt"
            | "ceil"
            | "clz32"
            | "cos"
            | "cosh"
            | "exp"
            | "expm1"
            | "floor"
            | "fround"
            | "f16round"
            | "hypot"
            | "imul"
            | "log"
            | "log1p"
            | "log10"
            | "log2"
            | "max"
            | "min"
            | "pow"
            | "round"
            | "sign"
            | "sin"
            | "sinh"
            | "sqrt"
            | "tan"
            | "tanh"
            | "trunc"
    )
}

fn is_forbidden_builtin_specifier(spec: &str) -> bool {
    spec.starts_with("node:")
        || matches!(
            spec,
            "fs" | "fs/promises"
                | "path"
                | "child_process"
                | "os"
                | "net"
                | "http"
                | "https"
                | "vm"
                | "worker_threads"
                | "crypto"
                | "stream"
                | "stream/promises"
                | "buffer"
                | "url"
                | "module"
                | "process"
                | "dgram"
                | "dns"
                | "tls"
                | "zlib"
                | "readline"
                | "cluster"
                | "inspector"
                | "perf_hooks"
                | "v8"
                | "async_hooks"
                | "diagnostics_channel"
                | "timers/promises"
        )
}

fn is_continuation(kind: &TokKind) -> bool {
    matches!(
        kind,
        TokKind::Dot
            | TokKind::OptDot
            | TokKind::LParen
            | TokKind::LBracket
            | TokKind::TemplateStart
    )
}

const MAX_CONST_EXPR_DEPTH: usize = 64;

enum ConstStrEval {
    Value(String),
    Dynamic,
    TooDeep,
}

/// Evaluates a constant string atom (`"x"`, `` `x` ``, `` `${"a"}b` ``, or `(<const-str-expr>)`)
/// starting at `tokens[*idx]`, advancing `*idx` past it on success. Bounded by
/// `MAX_CONST_EXPR_DEPTH` so pathological parenthesized nesting cannot exhaust the stack.
fn eval_const_string_atom(tokens: &[Tok], idx: &mut usize, depth: usize) -> ConstStrEval {
    if depth > MAX_CONST_EXPR_DEPTH {
        return ConstStrEval::TooDeep;
    }
    match tokens.get(*idx).map(|t| &t.kind) {
        Some(TokKind::Str(s)) => {
            *idx += 1;
            ConstStrEval::Value(s.clone())
        }
        Some(TokKind::TemplateStart) => {
            let mut at = *idx + 1;
            let mut out = String::new();
            loop {
                match tokens.get(at).map(|t| &t.kind) {
                    Some(TokKind::Str(chunk)) => {
                        out.push_str(chunk);
                        at += 1;
                    }
                    Some(TokKind::TemplateExprStart) => {
                        at += 1;
                        let inner = match eval_const_string_expr(tokens, &mut at, depth + 1) {
                            ConstStrEval::Value(v) => v,
                            other => return other,
                        };
                        if !matches!(
                            tokens.get(at).map(|t| &t.kind),
                            Some(TokKind::TemplateExprEnd)
                        ) {
                            return ConstStrEval::Dynamic;
                        }
                        out.push_str(&inner);
                        at += 1;
                    }
                    Some(TokKind::TemplateEnd) => {
                        *idx = at + 1;
                        return ConstStrEval::Value(out);
                    }
                    _ => return ConstStrEval::Dynamic,
                }
            }
        }
        Some(TokKind::LParen) => {
            let mut at = *idx + 1;
            let inner = match eval_const_string_expr(tokens, &mut at, depth + 1) {
                ConstStrEval::Value(v) => v,
                other => return other,
            };
            if matches!(tokens.get(at).map(|t| &t.kind), Some(TokKind::RParen)) {
                *idx = at + 1;
                ConstStrEval::Value(inner)
            } else {
                ConstStrEval::Dynamic
            }
        }
        _ => ConstStrEval::Dynamic,
    }
}

/// Evaluates constant `+` concatenations of string/template/parenthesized atoms.
fn eval_const_string_expr(tokens: &[Tok], idx: &mut usize, depth: usize) -> ConstStrEval {
    if depth > MAX_CONST_EXPR_DEPTH {
        return ConstStrEval::TooDeep;
    }
    let mut at = *idx;
    let mut out = match eval_const_string_atom(tokens, &mut at, depth + 1) {
        ConstStrEval::Value(v) => v,
        other => return other,
    };
    while matches!(tokens.get(at).map(|t| &t.kind), Some(TokKind::Other('+'))) {
        at += 1;
        let rhs = match eval_const_string_atom(tokens, &mut at, depth + 1) {
            ConstStrEval::Value(v) => v,
            other => return other,
        };
        out.push_str(&rhs);
    }
    *idx = at;
    ConstStrEval::Value(out)
}

/// Finds the matching `RBracket` for `LBracket` at `open_idx`, returning `(eval, close_idx)`.
fn inspect_bracket_key(tokens: &[Tok], open_idx: usize) -> Option<(ConstStrEval, usize)> {
    if !matches!(
        tokens.get(open_idx).map(|t| &t.kind),
        Some(TokKind::LBracket)
    ) {
        return None;
    }
    let mut depth = 0usize;
    let mut close_idx = None;
    for (j, tok) in tokens.iter().enumerate().skip(open_idx) {
        match tok.kind {
            TokKind::LBracket => depth += 1,
            TokKind::RBracket => {
                depth -= 1;
                if depth == 0 {
                    close_idx = Some(j);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close_idx?;
    let mut at = open_idx + 1;
    let eval = match eval_const_string_expr(tokens, &mut at, 0) {
        ConstStrEval::Value(s) if at == close => ConstStrEval::Value(s),
        ConstStrEval::TooDeep => ConstStrEval::TooDeep,
        _ => ConstStrEval::Dynamic,
    };
    Some((eval, close))
}

/// Finds the matching `RParen` for `LParen` at `open_idx`.
fn find_matching_rparen(tokens: &[Tok], open_idx: usize) -> Option<usize> {
    if !matches!(tokens.get(open_idx).map(|t| &t.kind), Some(TokKind::LParen)) {
        return None;
    }
    let mut depth = 0usize;
    for (j, tok) in tokens.iter().enumerate().skip(open_idx) {
        match tok.kind {
            TokKind::LParen => depth += 1,
            TokKind::RParen | TokKind::ControlRParen => {
                depth -= 1;
                if depth == 0 {
                    return Some(j);
                }
            }
            _ => {}
        }
    }
    None
}

/// Whether `LBracket` at `open_idx` is a computed member access (`recv[key]`) rather than
/// an array literal, destructuring pattern, or computed object-property declaration.
/// Includes `RBrace` and `Regex` receivers (`function(){}[k]`, `/a/[k]`) while distinguishing
/// `for (... of [arr])`, `yield [arr]`, and async-context `await [arr]` from receiver variables.
fn is_computed_member_bracket(
    tokens: &[Tok],
    open_idx: usize,
    in_for_of_lhs: bool,
    in_async_context: bool,
    last_rbrace_was_expr: bool,
) -> bool {
    let Some(prev_idx) = open_idx.checked_sub(1) else {
        return false;
    };
    let prev_after_dot = prev_idx
        .checked_sub(1)
        .is_some_and(|j| matches!(tokens[j].kind, TokKind::Dot | TokKind::OptDot));
    match &tokens[prev_idx].kind {
        TokKind::RBrace => last_rbrace_was_expr,
        TokKind::RParen
        | TokKind::RBracket
        | TokKind::Regex
        | TokKind::Str(_)
        | TokKind::Num
        | TokKind::TemplateEnd
        | TokKind::OptDot => true,
        TokKind::Ident(id) => {
            if prev_after_dot {
                return true;
            }
            if id == "of" {
                let is_for_of_kw = in_for_of_lhs
                    && prev_idx.checked_sub(1).is_some_and(|b| {
                        let b_dot = b
                            .checked_sub(1)
                            .is_some_and(|j| matches!(tokens[j].kind, TokKind::Dot | TokKind::OptDot));
                        matches!(&tokens[b].kind, TokKind::RBracket | TokKind::RBrace | TokKind::RParen)
                            || matches!(&tokens[b].kind, TokKind::Ident(lhs) if b_dot || !matches!(lhs.as_str(),
                                "typeof" | "void" | "delete" | "new" | "in" | "instanceof"
                                | "return" | "throw" | "yield" | "await" | "const" | "let" | "var" | "of"))
                    });
                return !is_for_of_kw;
            }
            if id == "yield" {
                return false;
            }
            if id == "await" {
                return !in_async_context;
            }
            !matches!(
                id.as_str(),
                "const"
                    | "let"
                    | "var"
                    | "return"
                    | "throw"
                    | "typeof"
                    | "delete"
                    | "void"
                    | "in"
                    | "instanceof"
                    | "new"
                    | "case"
                    | "else"
                    | "do"
                    | "export"
                    | "default"
                    | "extends"
            )
        }
        _ => false,
    }
}

/// Whether `tokens[open_idx + 1 .. close_idx]` matches a closed provably-numeric index grammar:
/// `[Num]`, `[+x]`/`[-x]`/`[~x]` (`x` is `Num` or `Ident`), `[x | Num]`, `[x & Num]`, or
/// `[x >>> Num]`. Rejects all conditionals, logical/nullish operators, commas, and strings.
fn is_provably_numeric_bracket(tokens: &[Tok], open_idx: usize, close_idx: usize) -> bool {
    let slice = &tokens[(open_idx + 1)..close_idx];
    let is_atom = |t: &Tok| matches!(t.kind, TokKind::Num | TokKind::Ident(_));
    match slice {
        [a] => matches!(a.kind, TokKind::Num),
        [op, a] => matches!(op.kind, TokKind::Other('+' | '-' | '~')) && is_atom(a),
        [a, op, b] => {
            is_atom(a)
                && matches!(op.kind, TokKind::Other('|' | '&'))
                && matches!(b.kind, TokKind::Num)
        }
        [a, g1, g2, g3, b] => {
            is_atom(a)
                && matches!(g1.kind, TokKind::Other('>'))
                && matches!(g2.kind, TokKind::Other('>'))
                && matches!(g3.kind, TokKind::Other('>'))
                && matches!(b.kind, TokKind::Num)
        }
        _ => false,
    }
}

/// Extracts static property name after `tokens[i]` from `.prop`, `?.prop`, `[<const-str>]`,
/// or `?.[<const-str>]`, returning `(prop_name, next_token_index, end_byte)`.
fn static_member_after(tokens: &[Tok], i: usize) -> Option<(String, usize, usize)> {
    match tokens.get(i + 1).map(|t| &t.kind) {
        Some(TokKind::Dot) => match tokens.get(i + 2) {
            Some(Tok {
                kind: TokKind::Ident(m),
                end,
                ..
            }) => Some((m.clone(), i + 3, *end)),
            _ => None,
        },
        Some(TokKind::OptDot) => match tokens.get(i + 2) {
            Some(Tok {
                kind: TokKind::Ident(m),
                end,
                ..
            }) => Some((m.clone(), i + 3, *end)),
            Some(Tok {
                kind: TokKind::LBracket,
                ..
            }) => {
                let (eval, close) = inspect_bracket_key(tokens, i + 2)?;
                let ConstStrEval::Value(key) = eval else {
                    return None;
                };
                Some((key, close + 1, tokens[close].end))
            }
            _ => None,
        },
        Some(TokKind::LBracket) => {
            let (eval, close) = inspect_bracket_key(tokens, i + 1)?;
            let ConstStrEval::Value(key) = eval else {
                return None;
            };
            Some((key, close + 1, tokens[close].end))
        }
        _ => None,
    }
}

/// Whether `LBrace` at `tokens[i]` starts an object literal rather than a statement/function/class block.
fn brace_opens_object_literal(tokens: &[Tok], i: usize, pending_fn_brace: bool) -> bool {
    if pending_fn_brace || i == 0 {
        return false;
    }
    match &tokens[i - 1].kind {
        TokKind::LParen | TokKind::LBracket => true,
        TokKind::Other('=' | ',' | ':' | '?' | '&' | '|' | '!') => true,
        TokKind::Ident(id) if matches!(id.as_str(), "return" | "throw" | "yield" | "await") => true,
        _ => false,
    }
}

/// Whether the token sequence starting at `pos` is a JavaScript assignment or update operator
/// (`=`, `+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`, `**=`, `<<=`, `>>=`, `&&=`, `||=`, `??=`, `>>>=`, `++`, `--`).
fn is_assignment_op_at(tokens: &[Tok], pos: usize) -> bool {
    let k0 = tokens.get(pos).map(|t| &t.kind);
    let k1 = tokens.get(pos + 1).map(|t| &t.kind);
    let k2 = tokens.get(pos + 2).map(|t| &t.kind);
    let k3 = tokens.get(pos + 3).map(|t| &t.kind);
    match (k0, k1, k2, k3) {
        (Some(TokKind::PostfixUpdate), _, _, _) => true,
        (Some(TokKind::Other('=')), Some(TokKind::Other('=' | '>')), _, _) => false,
        (Some(TokKind::Other('=')), _, _, _) => true,
        (
            Some(TokKind::Other('+' | '-' | '*' | '/' | '%' | '&' | '|' | '^')),
            Some(TokKind::Other('=')),
            _,
            _,
        ) => true,
        (Some(TokKind::Other('*')), Some(TokKind::Other('*')), Some(TokKind::Other('=')), _) => {
            true
        }
        (Some(TokKind::Other('<')), Some(TokKind::Other('<')), Some(TokKind::Other('=')), _) => {
            true
        }
        (Some(TokKind::Other('>')), Some(TokKind::Other('>')), Some(TokKind::Other('=')), _) => {
            true
        }
        (Some(TokKind::Other('&')), Some(TokKind::Other('&')), Some(TokKind::Other('=')), _) => {
            true
        }
        (Some(TokKind::Other('|')), Some(TokKind::Other('|')), Some(TokKind::Other('=')), _) => {
            true
        }
        (Some(TokKind::Other('?')), Some(TokKind::Other('?')), Some(TokKind::Other('=')), _) => {
            true
        }
        (
            Some(TokKind::Other('>')),
            Some(TokKind::Other('>')),
            Some(TokKind::Other('>')),
            Some(TokKind::Other('=')),
        ) => true,
        _ => false,
    }
}

/// Whether `tokens[start_idx]` is enclosed at any nesting depth inside an object or array
/// destructuring assignment target (`({ window } = x)`, `({ a: { window } } = x)`,
/// `({ a: { window }, b = function(){;} } = x)`, `[window] = x`, `for ({ window } of xs)`).
fn is_inside_destructuring_target(tokens: &[Tok], start_idx: usize) -> bool {
    let mut brace_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut paren_depth = 0usize;
    for (j, tok) in tokens.iter().enumerate().skip(start_idx + 1) {
        match tok.kind {
            TokKind::LParen => paren_depth += 1,
            TokKind::RParen | TokKind::ControlRParen => {
                if paren_depth == 0 {
                    break;
                }
                paren_depth -= 1;
            }
            TokKind::LBrace => brace_depth += 1,
            TokKind::RBrace => {
                if brace_depth == 0 && paren_depth == 0 {
                    if is_assignment_op_at(tokens, j + 1)
                        || matches!(
                            tokens.get(j + 1).map(|t| &t.kind),
                            Some(TokKind::Ident(id)) if id == "of" || id == "in"
                        )
                    {
                        return true;
                    }
                    if matches!(
                        tokens.get(j + 1).map(|t| &t.kind),
                        Some(
                            TokKind::Other(',')
                                | TokKind::RBrace
                                | TokKind::RBracket
                                | TokKind::RParen
                        )
                    ) {
                        continue;
                    }
                    break;
                }
                brace_depth = brace_depth.saturating_sub(1);
            }
            TokKind::LBracket => bracket_depth += 1,
            TokKind::RBracket => {
                if bracket_depth == 0 && paren_depth == 0 {
                    if is_assignment_op_at(tokens, j + 1)
                        || matches!(
                            tokens.get(j + 1).map(|t| &t.kind),
                            Some(TokKind::Ident(id)) if id == "of" || id == "in"
                        )
                    {
                        return true;
                    }
                    if matches!(
                        tokens.get(j + 1).map(|t| &t.kind),
                        Some(
                            TokKind::Other(',')
                                | TokKind::RBrace
                                | TokKind::RBracket
                                | TokKind::RParen
                        )
                    ) {
                        continue;
                    }
                    break;
                }
                bracket_depth = bracket_depth.saturating_sub(1);
            }
            TokKind::Other(';') if brace_depth == 0 && bracket_depth == 0 && paren_depth == 0 => {
                break;
            }
            _ => {}
        }
    }
    false
}

/// Whether replacing `tokens[start_idx..end_idx]` with a call-expression trap would land
/// on a JavaScript assignment, update, or destructuring target (emitting invalid syntax).
fn is_assignment_target(tokens: &[Tok], start_idx: usize, end_idx: usize) -> bool {
    if start_idx > 0 && matches!(tokens[start_idx - 1].kind, TokKind::PrefixUpdate) {
        return true;
    }
    if is_assignment_op_at(tokens, end_idx) {
        return true;
    }
    // Check shorthand/element destructuring (`({ window } = x)`, `[window] = x`).
    let prev_delim = start_idx > 0
        && matches!(
            tokens[start_idx - 1].kind,
            TokKind::LBrace | TokKind::LBracket | TokKind::Other(',' | ':')
        );
    let next_delim = matches!(
        tokens.get(end_idx).map(|t| &t.kind),
        Some(TokKind::RBrace | TokKind::RBracket | TokKind::Other(',' | '='))
    );
    prev_delim && next_delim && is_inside_destructuring_target(tokens, start_idx)
}

/// Inspects JS/TS source under the total `(origin × position × guard)` table.
pub fn admit_source(
    src: &str,
    origin: ModuleOrigin,
    grants: GrantedCapabilities,
) -> AdmissionReport {
    let mut report = AdmissionReport {
        findings: Vec::new(),
        admitted_traps: Vec::new(),
        bridged_e14: Vec::new(),
        guarded_probes: Vec::new(),
    };
    let tokens = match tokenize(src) {
        Ok(t) => t,
        Err(err) => {
            report.findings.push(err);
            return report;
        }
    };

    let mut brace_is_fn: Vec<bool> = Vec::new();
    let mut brace_is_async: Vec<bool> = Vec::new();
    let mut brace_is_obj: Vec<bool> = Vec::new();
    let mut brace_is_expr: Vec<bool> = Vec::new();
    let mut brace_is_class: Vec<bool> = Vec::new();
    let mut paren_for_state: Vec<Option<bool>> = Vec::new(); // Some(saw_semi) when `for (...)`
    let mut fn_depth = 0usize;
    let mut pending_fn_paren_depth: Option<usize> = None;
    let mut pending_fn_is_expr = false;
    let mut pending_async = false;
    let mut pending_class_braces: Vec<(bool, usize)> = Vec::new();
    let mut paren_depth = 0usize;
    let mut last_rbrace_was_expr = false;

    let mut i = 0usize;
    while i < tokens.len() {
        let tok = &tokens[i];
        let is_expr_pos = i > 0
            && !matches!(
                &tokens[i - 1].kind,
                TokKind::Other(';') | TokKind::LBrace | TokKind::RBrace | TokKind::ControlRParen
            )
            && !matches!(
                &tokens[i - 1].kind,
                TokKind::Ident(id) if matches!(id.as_str(), "export" | "default" | "async")
            );
        match &tok.kind {
            TokKind::Ident(id) if id == "async" => {
                pending_async = true;
            }
            TokKind::Ident(id) if id == "function" => {
                pending_fn_paren_depth = Some(paren_depth);
                let prev_async_expr = i >= 2
                    && matches!(&tokens[i - 1].kind, TokKind::Ident(a) if a == "async")
                    && !matches!(
                        &tokens[i - 2].kind,
                        TokKind::Other(';')
                            | TokKind::LBrace
                            | TokKind::RBrace
                            | TokKind::ControlRParen
                    )
                    && !matches!(
                        &tokens[i - 2].kind,
                        TokKind::Ident(id) if matches!(id.as_str(), "export" | "default")
                    );
                pending_fn_is_expr = is_expr_pos || prev_async_expr;
            }
            TokKind::Ident(id) if id == "class" => {
                pending_class_braces.push((is_expr_pos, paren_depth));
                pending_async = false;
            }
            TokKind::Other('=')
                if matches!(
                    tokens.get(i + 1).map(|t| &t.kind),
                    Some(TokKind::Other('>'))
                ) =>
            {
                if matches!(tokens.get(i + 2).map(|t| &t.kind), Some(TokKind::LBrace)) {
                    pending_fn_paren_depth = Some(paren_depth);
                    pending_fn_is_expr = true;
                }
            }
            TokKind::LParen => {
                let is_for = i > 0
                    && ((matches!(&tokens[i - 1].kind, TokKind::Ident(id) if id == "for")
                        && (i < 2 || !is_member_op(&tokens[i - 2].kind)))
                        || (i >= 2
                            && matches!(&tokens[i - 1].kind, TokKind::Ident(id) if id == "await")
                            && matches!(&tokens[i - 2].kind, TokKind::Ident(id) if id == "for")
                            && (i < 3 || !is_member_op(&tokens[i - 3].kind))));
                paren_for_state.push(is_for.then_some(false));
                paren_depth += 1;
            }
            TokKind::RParen | TokKind::ControlRParen => {
                let _ = paren_for_state.pop();
                paren_depth = paren_depth.saturating_sub(1);
            }
            TokKind::LBrace => {
                let class_expr = if pending_class_braces
                    .last()
                    .is_some_and(|&(_, pd)| pd == paren_depth)
                {
                    pending_class_braces.pop().map(|(is_e, _)| is_e)
                } else {
                    None
                };
                let is_class = class_expr.is_some();
                let is_fn = !is_class && pending_fn_paren_depth == Some(paren_depth);
                let is_async = is_fn && pending_async;
                let is_obj = !is_class
                    && brace_opens_object_literal(&tokens, i, pending_fn_paren_depth.is_some());
                let is_expr = is_obj || class_expr == Some(true) || (is_fn && pending_fn_is_expr);
                if is_fn {
                    pending_fn_paren_depth = None;
                    pending_fn_is_expr = false;
                    pending_async = false;
                    fn_depth += 1;
                }
                brace_is_class.push(is_class);
                brace_is_fn.push(is_fn);
                brace_is_async.push(is_async);
                brace_is_obj.push(is_obj);
                brace_is_expr.push(is_expr);
            }
            TokKind::RBrace => {
                if let Some(was_fn) = brace_is_fn.pop() {
                    if was_fn {
                        fn_depth = fn_depth.saturating_sub(1);
                    }
                }
                let _ = brace_is_async.pop();
                let _ = brace_is_obj.pop();
                let _ = brace_is_class.pop();
                last_rbrace_was_expr = brace_is_expr.pop().unwrap_or(false);
            }
            TokKind::Other(';') => {
                pending_async = false;
                if let Some(Some(saw_semi)) = paren_for_state.last_mut() {
                    *saw_semi = true;
                }
            }
            _ => {}
        }

        let in_fn = fn_depth > 0;
        let in_async_context = !in_fn
            || pending_async
            || brace_is_fn
                .iter()
                .zip(&brace_is_async)
                .rev()
                .find(|(is_f, _)| **is_f)
                .is_some_and(|(_, is_a)| *is_a);
        let in_for_of_lhs = paren_for_state.last().copied().flatten() == Some(false);
        let in_obj_literal = brace_is_obj.last().copied().unwrap_or(false);
        let in_class_body = brace_is_class.last().copied().unwrap_or(false);
        let prev_is_member = i > 0 && is_member_op(&tokens[i - 1].kind);
        let prev_is_typeof =
            i > 0 && matches!(&tokens[i - 1].kind, TokKind::Ident(id) if id == "typeof");
        let in_prop_key_pos =
            i > 0 && matches!(tokens[i - 1].kind, TokKind::LBrace | TokKind::Other(','));

        // Dynamic code / require via computed property `[<const-str>]`, overly nested
        // constant expressions, or unresolved non-numeric computed member/property keys
        // (`Math.abs[k]`, `f[k]`, `function(){}[k]`, `/a/[k]`, `{[k]: make}`) — build-refused!
        if matches!(tok.kind, TokKind::LBracket) {
            if let Some((eval, close)) = inspect_bracket_key(&tokens, i) {
                let is_computed_prop_key = in_prop_key_pos
                    && matches!(
                        tokens.get(close + 1).map(|t| &t.kind),
                        Some(TokKind::Other(':'))
                    );
                match eval {
                    ConstStrEval::TooDeep => {
                        report.findings.push(Finding {
                            symbol: "[<deep>]".into(),
                            line: tok.line,
                            byte_start: tok.start,
                            byte_end: tokens[close].end,
                            in_function: in_fn,
                            shorthand_key: false,
                            disposition: Disposition::Refused,
                            reason: "computed property expression nesting exceeds limit",
                        });
                        i = close + 1;
                        continue;
                    }
                    ConstStrEval::Value(key) => {
                        if matches!(
                            key.as_str(),
                            "eval" | "Function" | "constructor" | "require"
                        ) {
                            report.findings.push(Finding {
                                symbol: format!("[\"{key}\"]"),
                                line: tok.line,
                                byte_start: tok.start,
                                byte_end: tokens[close].end,
                                in_function: in_fn,
                                shorthand_key: false,
                                disposition: Disposition::Refused,
                                reason: "computed dynamic code/require property access is build-refused",
                            });
                            i = close + 1;
                            continue;
                        }
                    }
                    ConstStrEval::Dynamic => {
                        if (is_computed_member_bracket(
                            &tokens,
                            i,
                            in_for_of_lhs,
                            in_async_context,
                            last_rbrace_was_expr,
                        ) || is_computed_prop_key)
                            && !is_provably_numeric_bracket(&tokens, i, close)
                        {
                            report.findings.push(Finding {
                                symbol: "[<dynamic>]".into(),
                                line: tok.line,
                                byte_start: tok.start,
                                byte_end: tokens[close].end,
                                in_function: in_fn,
                                shorthand_key: false,
                                disposition: Disposition::Refused,
                                reason:
                                    "unresolved dynamic computed member/property key is build-refused",
                            });
                        }
                    }
                }
            }
        }

        // Quoted destructuring / object property key naming dynamic code or require
        // (e.g. `const {"constructor": make} = Math.abs`) — ALWAYS build-refused!
        if let TokKind::Str(key) = &tok.kind {
            if in_prop_key_pos
                && matches!(
                    key.as_str(),
                    "constructor" | "eval" | "Function" | "require"
                )
                && matches!(
                    tokens.get(i + 1).map(|t| &t.kind),
                    Some(TokKind::Other(':'))
                )
            {
                report.findings.push(Finding {
                    symbol: format!("\"{key}\":"),
                    line: tok.line,
                    byte_start: tok.start,
                    byte_end: tokens[i + 1].end,
                    in_function: in_fn,
                    shorthand_key: false,
                    disposition: Disposition::Refused,
                    reason: "quoted dynamic code/require property key is build-refused",
                });
                i += 2;
                continue;
            }
        }

        // Member `.constructor` / `.eval` / `.Function` / `.require` (and optional `?.`)
        // — ALWAYS build-refused across all origins!
        if prev_is_member {
            if let TokKind::Ident(prop) = &tok.kind {
                if matches!(
                    prop.as_str(),
                    "constructor" | "eval" | "Function" | "require"
                ) {
                    report.findings.push(Finding {
                        symbol: format!(".{prop}"),
                        line: tok.line,
                        byte_start: tokens[i - 1].start,
                        byte_end: tok.end,
                        in_function: in_fn,
                        shorthand_key: false,
                        disposition: Disposition::Refused,
                        reason: "member dynamic code/require access (.constructor/.eval/.Function/.require) is build-refused",
                    });
                }
            }
            i += 1;
            continue;
        }

        // Guarded probe 1: ONLY exact non-evaluating `"prop" in globalThis`
        // (must NOT be followed by `.`, `?.`, `[`, `(`, or `` ` ``).
        if let TokKind::Str(prop) = &tok.kind {
            if matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::Ident(id)) if id == "in")
                && matches!(tokens.get(i + 2).map(|t| &t.kind), Some(TokKind::Ident(id)) if id == "globalThis")
                && tokens.get(i + 3).is_none_or(|t| !is_continuation(&t.kind))
            {
                report.guarded_probes.push(Finding {
                    symbol: format!("\"{prop}\" in globalThis"),
                    line: tok.line,
                    byte_start: tok.start,
                    byte_end: tokens[i + 2].end,
                    in_function: in_fn,
                    shorthand_key: false,
                    disposition: Disposition::AdmittedGuardedProbe,
                    reason: "recognized feature-detection probe",
                });
                i += 3;
                continue;
            }
        }

        // Dynamic code identifiers — ALWAYS build-refused across all origins!
        if matches!(&tok.kind, TokKind::Ident(id) if id == "eval") {
            report.findings.push(Finding {
                symbol: "eval".into(),
                line: tok.line,
                byte_start: tok.start,
                byte_end: tok.end,
                in_function: in_fn,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason: "eval is build-refused across all origins",
            });
            i += 1;
            continue;
        }
        if matches!(&tok.kind, TokKind::Ident(id) if id == "new")
            && matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::Ident(f)) if f == "Function")
        {
            report.findings.push(Finding {
                symbol: "new Function".into(),
                line: tok.line,
                byte_start: tok.start,
                byte_end: tokens[i + 1].end,
                in_function: in_fn,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason: "dynamic Function constructor is build-refused",
            });
            i += 2;
            continue;
        }
        if matches!(&tok.kind, TokKind::Ident(id) if id == "Function") {
            report.findings.push(Finding {
                symbol: "Function".into(),
                line: tok.line,
                byte_start: tok.start,
                byte_end: tok.end,
                in_function: in_fn,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason: "dynamic Function invocation is build-refused",
            });
            i += 1;
            continue;
        }
        let import_refusal = if import_meta_at(&tokens, i) {
            let reason = "App logic has no module URL. Pass the URL as an argument or use an explicit configured URL.";
            Some(("import.meta", i + 2, reason))
        } else if matches!(&tok.kind, TokKind::Ident(id) if id == "import")
            && matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::LParen))
        {
            Some(("import(...)", i + 1, "dynamic import() is build-refused"))
        } else {
            None
        };
        if let Some((symbol, last, reason)) = import_refusal {
            report.findings.push(Finding {
                symbol: symbol.into(),
                line: tok.line,
                byte_start: tok.start,
                byte_end: tokens[last].end,
                in_function: in_fn,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason,
            });
            i = last + 1;
            continue;
        }
        // `with (...)` creates dynamic object environments and is forbidden in ES modules.
        if matches!(&tok.kind, TokKind::Ident(id) if id == "with")
            && matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::LParen))
        {
            report.findings.push(Finding {
                symbol: "with".into(),
                line: tok.line,
                byte_start: tok.start,
                byte_end: tok.end,
                in_function: in_fn,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason: "with statement creates dynamic object scope and is build-refused",
            });
            i += 1;
            continue;
        }
        // Destructured or bare `constructor` identifier is build-refused everywhere except
        // a class-element `constructor(...)` method definition (including ASI-separated elements
        // and `static`/`async`, while refusing `=`, `(`, `,`, `:`, `.`, `?.` expression positions).
        if matches!(&tok.kind, TokKind::Ident(id) if id == "constructor") {
            let prev_is_expr_op = i > 0
                && matches!(
                    &tokens[i - 1].kind,
                    TokKind::LParen
                        | TokKind::LBracket
                        | TokKind::Dot
                        | TokKind::OptDot
                        | TokKind::Other(
                            '=' | ',' | ':' | '?' | '!' | '+' | '-' | '*' | '/' | '&' | '|' | '^'
                        )
                );
            let is_class_ctor = in_class_body
                && !prev_is_expr_op
                && matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::LParen));
            if !is_class_ctor {
                report.findings.push(Finding {
                    symbol: "constructor".into(),
                    line: tok.line,
                    byte_start: tok.start,
                    byte_end: tok.end,
                    in_function: in_fn,
                    shorthand_key: false,
                    disposition: Disposition::Refused,
                    reason: "constructor identifier/destructuring access is build-refused",
                });
                i += 1;
                continue;
            }
        }
        if matches!(&tok.kind, TokKind::Ident(id) if id == "require") {
            if matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::LParen)) {
                if let Some(close) = find_matching_rparen(&tokens, i + 1) {
                    let mut at = i + 2;
                    match eval_const_string_expr(&tokens, &mut at, 0) {
                        ConstStrEval::TooDeep => {
                            report.findings.push(Finding {
                                symbol: "require(<deep>)".into(),
                                line: tok.line,
                                byte_start: tok.start,
                                byte_end: tokens[close].end,
                                in_function: in_fn,
                                shorthand_key: false,
                                disposition: Disposition::Refused,
                                reason: "require() specifier nesting exceeds limit",
                            });
                            i = close + 1;
                            continue;
                        }
                        ConstStrEval::Value(spec) if at == close => {
                            if is_forbidden_builtin_specifier(&spec) {
                                report.findings.push(Finding {
                                    symbol: spec,
                                    line: tok.line,
                                    byte_start: tok.start,
                                    byte_end: tokens[close].end,
                                    in_function: in_fn,
                                    shorthand_key: false,
                                    disposition: Disposition::Refused,
                                    reason: "builtin host module require() is build-refused",
                                });
                            }
                            i = close + 1;
                            continue;
                        }
                        _ => {
                            report.findings.push(Finding {
                                symbol: "require(<dynamic>)".into(),
                                line: tok.line,
                                byte_start: tok.start,
                                byte_end: tokens[close].end,
                                in_function: in_fn,
                                shorthand_key: false,
                                disposition: Disposition::Refused,
                                reason: "dynamic require() specifier is build-refused",
                            });
                        }
                    }
                }
            } else {
                // Any non-direct `require` reference (`const load = require`, `(require)(...)`,
                // `require?.(...)`) escapes static specifier validation and is build-refused.
                report.findings.push(Finding {
                    symbol: "require".into(),
                    line: tok.line,
                    byte_start: tok.start,
                    byte_end: tok.end,
                    in_function: in_fn,
                    shorthand_key: false,
                    disposition: Disposition::Refused,
                    reason: "aliased or indirect require reference is build-refused",
                });
                i += 1;
                continue;
            }
        }
        if matches!(&tok.kind, TokKind::Ident(id) if id == "from" || id == "import") {
            if let Some(TokKind::Str(spec)) = tokens.get(i + 1).map(|t| &t.kind) {
                if is_forbidden_builtin_specifier(spec) {
                    report.findings.push(Finding {
                        symbol: spec.clone(),
                        line: tok.line,
                        byte_start: tok.start,
                        byte_end: tokens[i + 1].end,
                        in_function: in_fn,
                        shorthand_key: false,
                        disposition: Disposition::Refused,
                        reason: "builtin host module import is build-refused",
                    });
                    i += 2;
                    continue;
                }
            }
        }

        if let TokKind::Ident(name) = &tok.kind {
            // Skip explicit object-literal property keys (`{ window: 1 }`).
            let is_object_key = matches!(
                tokens.get(i + 1).map(|t| &t.kind),
                Some(TokKind::Other(':'))
            ) && (i == 0
                || matches!(tokens[i - 1].kind, TokKind::LBrace | TokKind::Other(',')));
            if is_object_key {
                i += 1;
                continue;
            }

            // Detect object-literal shorthand property (`{ window }` or `{ a: 1, window }`)
            // so lazy-trap rewriting preserves the property key as `window: <trap>`.
            let is_shorthand = in_obj_literal
                && i > 0
                && matches!(tokens[i - 1].kind, TokKind::LBrace | TokKind::Other(','))
                && matches!(
                    tokens.get(i + 1).map(|t| &t.kind),
                    Some(TokKind::RBrace | TokKind::Other(','))
                );

            let dot_member = if matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::Dot)) {
                match tokens.get(i + 2) {
                    Some(Tok {
                        kind: TokKind::Ident(m),
                        end,
                        ..
                    }) => Some((m.as_str(), i + 3, *end)),
                    _ => None,
                }
            } else {
                None
            };

            // Guarded probe 2: ONLY non-evaluating `typeof <ident>` or `typeof <ident>.<prop>`
            // (must NOT be followed by `.`, `?.`, `(`, `[`, or `` ` ``).
            if prev_is_typeof {
                let (sym, after_idx, end) = match dot_member {
                    Some((m, next_i, e)) if !matches!(m, "constructor" | "eval" | "Function") => {
                        (format!("typeof {name}.{m}"), next_i, e)
                    }
                    Some(_) => (String::new(), 0, 0),
                    None => (format!("typeof {name}"), i + 1, tok.end),
                };
                if !sym.is_empty()
                    && tokens
                        .get(after_idx)
                        .is_none_or(|t| !is_continuation(&t.kind))
                {
                    report.guarded_probes.push(Finding {
                        symbol: sym,
                        line: tok.line,
                        byte_start: tok.start,
                        byte_end: end,
                        in_function: in_fn,
                        shorthand_key: false,
                        disposition: Disposition::AdmittedGuardedProbe,
                        reason: "recognized non-evaluating typeof feature-detection probe",
                    });
                    i = after_idx;
                    continue;
                }
            }

            if name == "globalThis" {
                let (sym, end) = match static_member_after(&tokens, i) {
                    Some((m, _, e)) => (format!("globalThis.{m}"), e),
                    None => ("globalThis".into(), tok.end),
                };
                report.findings.push(Finding {
                    symbol: sym,
                    line: tok.line,
                    byte_start: tok.start,
                    byte_end: end,
                    in_function: in_fn,
                    shorthand_key: false,
                    disposition: Disposition::Refused,
                    reason: "unguarded globalThis access is build-refused",
                });
                i += 1;
                continue;
            }

            let static_mem = static_member_after(&tokens, i);
            let bare_assign_lhs = is_assignment_target(&tokens, i, i + 1);

            if name == "crypto" {
                let (sym, next_i, end) = match &static_mem {
                    Some((m, ni, e)) => (format!("crypto.{m}"), *ni, *e),
                    None => ("crypto".into(), i + 1, tok.end),
                };
                let assign_lhs = is_assignment_target(&tokens, i, next_i);
                if !assign_lhs
                    && grants.crypto_random
                    && matches!(
                        static_mem.as_ref().map(|(m, _, _)| m.as_str()),
                        Some("getRandomValues" | "randomUUID")
                    )
                {
                    report.bridged_e14.push(Finding {
                        symbol: sym,
                        line: tok.line,
                        byte_start: tok.start,
                        byte_end: end,
                        in_function: in_fn,
                        shorthand_key: false,
                        disposition: Disposition::AdmittedBridgedE14,
                        reason: "bridged E14 deterministic crypto under grant",
                    });
                } else {
                    record_ungranted(
                        &mut report,
                        sym,
                        tok.line,
                        tok.start,
                        end,
                        origin,
                        in_fn && !assign_lhs,
                        is_shorthand,
                        "crypto grant missing or unresolved crypto alias/access",
                    );
                }
                i = next_i;
                continue;
            }

            if name == "Date" {
                if let Some((ref prop, ni, _)) = static_mem {
                    if !is_assignment_target(&tokens, i, ni)
                        && matches!(prop.as_str(), "UTC" | "parse")
                    {
                        i = ni;
                        continue;
                    }
                }
                let (sym, next_i, end) = match &static_mem {
                    Some((m, ni, e)) if m == "now" => ("Date.now".into(), *ni, *e),
                    _ => ("Date".into(), i + 1, tok.end),
                };
                let assign_lhs = is_assignment_target(&tokens, i, next_i);
                if !assign_lhs && grants.clock {
                    report.bridged_e14.push(Finding {
                        symbol: sym,
                        line: tok.line,
                        byte_start: tok.start,
                        byte_end: end,
                        in_function: in_fn,
                        shorthand_key: false,
                        disposition: Disposition::AdmittedBridgedE14,
                        reason: "bridged E14 deterministic clock under grant",
                    });
                } else {
                    record_ungranted(
                        &mut report,
                        sym,
                        tok.line,
                        tok.start,
                        end,
                        origin,
                        in_fn && !assign_lhs,
                        is_shorthand,
                        "ungranted Date clock access or alias",
                    );
                }
                i = next_i;
                continue;
            }

            // `Math`: ONLY explicit deterministic ECMA-262 members are allowed;
            // `Math.random`, `Math.valueOf`, `Math.toString`, dynamic `Math[k]`, and bare `Math`
            // are refused (or trapped in `node_modules` functions, never `.constructor`).
            if name == "Math" {
                match static_mem {
                    Some((ref prop, ni, _))
                        if !is_assignment_target(&tokens, i, ni) && is_safe_math_member(prop) =>
                    {
                        i = ni;
                        continue;
                    }
                    Some((ref prop, ni, e)) if prop == "constructor" => {
                        report.findings.push(Finding {
                            symbol: "Math.constructor".into(),
                            line: tok.line,
                            byte_start: tok.start,
                            byte_end: e,
                            in_function: in_fn,
                            shorthand_key: false,
                            disposition: Disposition::Refused,
                            reason: "member dynamic code access (.constructor) is build-refused",
                        });
                        i = ni;
                        continue;
                    }
                    Some((prop, ni, e)) => {
                        let assign_lhs = is_assignment_target(&tokens, i, ni);
                        record_ungranted(
                            &mut report,
                            format!("Math.{prop}"),
                            tok.line,
                            tok.start,
                            e,
                            origin,
                            in_fn && !assign_lhs,
                            false,
                            "non-allowlisted Math member (random or alias-exposing inherited method)",
                        );
                        i = ni;
                        continue;
                    }
                    None => {
                        record_ungranted(
                            &mut report,
                            "Math".into(),
                            tok.line,
                            tok.start,
                            tok.end,
                            origin,
                            in_fn && !bare_assign_lhs,
                            is_shorthand,
                            "unresolved Math alias or dynamic computed access",
                        );
                        i += 1;
                        continue;
                    }
                }
            }

            if name == "setTimeout" {
                if !bare_assign_lhs && grants.timers {
                    report.bridged_e14.push(Finding {
                        symbol: "setTimeout".into(),
                        line: tok.line,
                        byte_start: tok.start,
                        byte_end: tok.end,
                        in_function: in_fn,
                        shorthand_key: false,
                        disposition: Disposition::AdmittedBridgedE14,
                        reason: "bridged E14 deterministic timer under grant",
                    });
                } else {
                    record_ungranted(
                        &mut report,
                        "setTimeout".into(),
                        tok.line,
                        tok.start,
                        tok.end,
                        origin,
                        in_fn && !bare_assign_lhs,
                        is_shorthand,
                        "ungranted setTimeout",
                    );
                }
                i += 1;
                continue;
            }

            if is_foreign_global(name) || is_nondeterministic_global(name) {
                record_ungranted(
                    &mut report,
                    name.clone(),
                    tok.line,
                    tok.start,
                    tok.end,
                    origin,
                    in_fn && !bare_assign_lhs,
                    is_shorthand,
                    "foreign host or nondeterministic global",
                );
                i += 1;
                continue;
            }
        }
        i += 1;
    }
    report
}

/// Runs admission and rewrites any admitted `node_modules` lazy-trap sites to
/// explicit `ExactForbiddenGlobalError` throws so emitted bundles never retain
/// unrewritten forbidden globals, preserving valid syntax for shorthand object properties.
pub fn admit_and_rewrite_traps(
    src: &str,
    origin: ModuleOrigin,
    grants: GrantedCapabilities,
) -> Result<(String, AdmissionReport), AdmissionReport> {
    let report = admit_source(src, origin, grants);
    if !report.passed_after_trap_rewrite() {
        return Err(report);
    }
    if report.admitted_traps.is_empty() {
        return Ok((src.to_string(), report));
    }
    let mut rewritten = src.to_string();
    let mut traps = report.admitted_traps.clone();
    traps.sort_by_key(|b| std::cmp::Reverse(b.byte_start));
    for trap in traps {
        let escaped = trap.symbol.replace('\\', "\\\\").replace('"', "\\\"");
        let trap_expr = format!("(()=>{{throw new ExactForbiddenGlobalError(\"{escaped}\");}})()");
        let replacement = if trap.shorthand_key {
            let key = &src[trap.byte_start..trap.byte_end];
            format!("{key}: {trap_expr}")
        } else {
            trap_expr
        };
        rewritten.replace_range(trap.byte_start..trap.byte_end, &replacement);
    }
    Ok((rewritten, report))
}

#[allow(clippy::too_many_arguments)]
fn record_ungranted(
    report: &mut AdmissionReport,
    symbol: String,
    line: usize,
    byte_start: usize,
    byte_end: usize,
    origin: ModuleOrigin,
    trappable: bool,
    shorthand_key: bool,
    reason: &'static str,
) {
    match (origin, trappable) {
        (ModuleOrigin::NodeModules, true) => {
            report.admitted_traps.push(Finding {
                symbol,
                line,
                byte_start,
                byte_end,
                in_function: true,
                shorthand_key,
                disposition: Disposition::AdmittedLazyTrap,
                reason: "wrapped as ExactForbiddenGlobalError runtime trap",
            });
        }
        _ => {
            report.findings.push(Finding {
                symbol,
                line,
                byte_start,
                byte_end,
                in_function: trappable,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason,
            });
        }
    }
}
