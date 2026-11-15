//! The one grammar, `exact <verb> [host] [target]`, read against the rows of
//! the operation table. Nothing here names a verb but `help`, which `--help`
//! runs. Every refusal is a diagnostic record with its fix.

use std::collections::BTreeMap;
use std::path::Path;

use exact_diag::{ids, Applicability, Diagnostic, Fix, Id, Range};
use exact_op::Request;

use crate::spec::{FlagSpec, OpSpec};

/// The rows and vocabulary the parser reads.
pub struct Grammar {
    pub ops: &'static [OpSpec],
    pub hosts: &'static [&'static str],
    pub global_flags: &'static [FlagSpec],
}

/// The command line as one text, `exact` and the arguments joined by spaces,
/// which is what a record's range in `command` counts bytes of.
pub struct CommandLine {
    pub argv: Vec<String>,
    pub text: String,
    starts: Vec<usize>,
}

/// The name a command line's ranges give as their file.
pub const COMMAND: &str = "command";

impl CommandLine {
    pub fn new(args: &[String]) -> CommandLine {
        let mut argv = vec!["exact".to_string()];
        argv.extend(args.iter().cloned());
        let mut text = String::new();
        let mut starts = Vec::new();
        for (i, arg) in argv.iter().enumerate() {
            if i > 0 {
                text.push(' ');
            }
            starts.push(text.len());
            text.push_str(arg);
        }
        CommandLine { argv, text, starts }
    }

    /// The range of argument `i` (0 is `exact`).
    pub fn token(&self, i: usize) -> Range {
        self.span(i, i)
    }

    /// The range from the start of argument `first` to the end of `last`.
    pub fn span(&self, first: usize, last: usize) -> Range {
        let start = self.starts[first];
        let end = self.starts[last] + self.argv[last].len();
        Range::in_text(COMMAND, &self.text, start, end)
    }

    /// The empty range at the end of the line, where a missing word goes.
    pub fn end(&self) -> Range {
        Range::in_text(COMMAND, &self.text, self.text.len(), self.text.len())
    }

    /// The command line without the given arguments.
    pub fn without(&self, drop: &[usize]) -> Vec<String> {
        self.argv
            .iter()
            .enumerate()
            .filter(|(i, _)| !drop.contains(i))
            .map(|(_, a)| a.clone())
            .collect()
    }

    /// The command line with argument `i` replaced.
    pub fn with(&self, i: usize, word: &str) -> Vec<String> {
        let mut argv = self.argv.clone();
        argv[i] = word.to_string();
        argv
    }
}

/// A usage refusal: what every one of them shares.
pub fn refusal(id: Id, message: String, range: Range) -> Diagnostic {
    Diagnostic::new(id, message)
        .range(range)
        .lost("Nothing ran.")
}

pub fn help_fix(verb: Option<&str>) -> Fix {
    let mut argv = vec!["exact", "help"];
    argv.extend(verb);
    let title = match verb {
        Some(v) => format!("See what `{v}` takes"),
        None => "List the verbs".to_string(),
    };
    Fix::command(title, Applicability::MachineApplicable, argv)
}

/// The word in `candidates` nearest to `word`, if it is near enough to be a
/// likely slip.
pub fn nearest<'a>(word: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let limit = (word.chars().count() / 3).max(1);
    candidates
        .into_iter()
        .map(|c| (distance(word, c), c))
        .filter(|&(d, _)| d <= limit)
        .min_by_key(|&(d, _)| d)
        .map(|(_, c)| c)
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1)
                .min(row[j] + 1)
                .min(diagonal + usize::from(ca != cb));
            diagonal = above;
        }
    }
    row[b.len()]
}

/// `word`, at argument `i`, names no verb of the table.
pub fn unknown_verb(grammar: &Grammar, line: &CommandLine, i: usize) -> Diagnostic {
    let word = &line.argv[i];
    let verbs: Vec<&str> = grammar.ops.iter().map(|o| o.verb).collect();
    let mut d = refusal(
        ids::CLI_UNKNOWN_VERB,
        format!("`{word}` is not a verb"),
        line.token(i),
    )
    .expected(format!("one of: {}", verbs.join(", ")))
    .actual(format!("`{word}`"));
    if let Some(guess) = nearest(word, verbs.iter().copied()) {
        d = d.fix(Fix::command(
            format!("Did you mean `{guess}`?"),
            Applicability::PossiblyWrong,
            line.with(i, guess),
        ));
    }
    d.fix(help_fix(None))
}

enum Token<'a> {
    Word(usize),
    Flag(usize, &'a str),
}

/// Reads a command line. On success every host, target and flag in the
/// request is one its row declares.
pub fn parse(
    grammar: &Grammar,
    args: &[String],
    cwd: &Path,
) -> Result<(&'static OpSpec, Request), Vec<Diagnostic>> {
    let line = CommandLine::new(args);
    let tokens: Vec<Token> = line
        .argv
        .iter()
        .enumerate()
        .skip(1)
        .map(|(i, a)| match a.as_str() {
            "-h" => Token::Flag(i, "help"),
            a if a.starts_with("--") && a.len() > 2 => Token::Flag(i, &a[2..]),
            a if a.starts_with('-') && a.len() > 1 => Token::Flag(i, a),
            _ => Token::Word(i),
        })
        .collect();
    let words: Vec<usize> = tokens
        .iter()
        .filter_map(|t| {
            if let Token::Word(i) = t {
                Some(*i)
            } else {
                None
            }
        })
        .collect();
    let flags: Vec<(usize, &str)> = tokens
        .iter()
        .filter_map(|t| {
            if let Token::Flag(i, f) = t {
                Some((*i, *f))
            } else {
                None
            }
        })
        .collect();
    let asked_help = flags.iter().any(|&(_, f)| f == "help");
    let help_op = grammar
        .ops
        .iter()
        .find(|o| o.verb == "help")
        .expect("the build requires a help row");

    let Some(&verb_at) = words.first() else {
        if asked_help {
            let errors: Vec<Diagnostic> = flags
                .iter()
                .filter(|&&(_, name)| !takes_flag(grammar, help_op, name))
                .map(|&(at, _)| unknown_flag(grammar, help_op, &line, at))
                .collect();
            if !errors.is_empty() {
                return Err(errors);
            }
            return Ok((
                help_op,
                request(grammar, help_op, &line, None, None, &flags, cwd),
            ));
        }
        let d = refusal(
            ids::CLI_MISSING_VERB,
            "no verb was given".into(),
            line.end(),
        )
        .expected("`exact <verb> [host] [target]`")
        .actual(format!("`{}`", line.text))
        .fix(help_fix(None));
        return Err(vec![d]);
    };
    let Some(op) = grammar.ops.iter().find(|o| o.verb == line.argv[verb_at]) else {
        return Err(vec![unknown_verb(grammar, &line, verb_at)]);
    };
    // `--help` is refused for what any run of the verb is refused for (a host
    // it does not take, an extra word, a flag it does not have) but needs no
    // host or target.
    let mut errors = Vec::new();
    let mut rest = &words[1..];
    let mut host = None;
    if let Some(&at) = rest.first() {
        if let Some(&name) = grammar.hosts.iter().find(|&&h| h == line.argv[at]) {
            rest = &rest[1..];
            if op.hosts.contains(&name) {
                host = Some(name);
            } else {
                errors.push(host_unsupported(op, &line, at, name));
            }
        }
    }
    if host.is_none() && !op.hosts.is_empty() && errors.is_empty() && !asked_help {
        let d = refusal(
            ids::CLI_MISSING_ARGUMENT,
            format!("`{}` needs a host", op.verb),
            line.end(),
        )
        .expected(format!("one of: {}", op.hosts.join(", ")))
        .actual("no host".to_string())
        .fix(help_fix(Some(op.verb)));
        errors.push(d);
    }
    let mut target = None;
    if let Some(spec) = &op.target {
        if let Some((&at, more)) = rest.split_first() {
            target = Some(line.argv[at].clone());
            rest = more;
        } else if spec.required && !asked_help {
            let d = refusal(
                ids::CLI_MISSING_ARGUMENT,
                format!("`{}` needs <{}>", op.verb, spec.name),
                line.end(),
            )
            .expected(op.usage())
            .actual(format!("`{}`", line.text))
            .fix(help_fix(Some(op.verb)));
            errors.push(d);
        }
    }
    if let (Some(&first), Some(&last)) = (rest.first(), rest.last()) {
        let extra: Vec<&str> = rest.iter().map(|&i| line.argv[i].as_str()).collect();
        let takes = if op.target.is_some() {
            "one target"
        } else {
            "no target"
        };
        let message = format!(
            "`{}` takes {takes}, but was given `{}`",
            op.verb,
            extra.join(" ")
        );
        let d = refusal(
            ids::CLI_UNEXPECTED_ARGUMENT,
            message,
            line.span(first, last),
        )
        .expected(op.usage())
        .actual(format!("`{}`", extra.join(" ")));
        errors.push(dropping(
            d,
            op,
            &line,
            rest,
            "Run it without the extra words",
        ));
    }
    for &(at, name) in &flags {
        if !takes_flag(grammar, op, name) {
            errors.push(unknown_flag(grammar, op, &line, at));
        }
    }
    if !errors.is_empty() {
        Err(errors)
    } else if asked_help {
        let target = Some(op.verb.to_string());
        Ok((
            help_op,
            request(grammar, help_op, &line, None, target, &flags, cwd),
        ))
    } else {
        Ok((op, request(grammar, op, &line, host, target, &flags, cwd)))
    }
}

fn host_unsupported(op: &OpSpec, line: &CommandLine, at: usize, host: &str) -> Diagnostic {
    let (message, fact, expected) = if op.hosts.is_empty() {
        (
            format!("`{}` takes no host, and `{host}` is one", op.verb),
            format!("`{}` takes no host", op.verb),
            "no host".to_string(),
        )
    } else {
        let list = op.hosts.join(", ");
        (
            format!("`{}` does not run on `{host}`", op.verb),
            format!("`{}` runs on {list} only", op.verb),
            format!("one of: {list}"),
        )
    };
    let d = refusal(ids::CLI_HOST_UNSUPPORTED, message, line.token(at))
        .expected(expected)
        .actual(format!("`{host}`"))
        .host_fact(host, fact);
    if op.hosts.is_empty() {
        dropping(d, op, line, &[at], "Run it without the host")
    } else {
        d.fix(help_fix(Some(op.verb)))
    }
}

/// Adds the fix that drops arguments: machine-applicable unless the verb
/// changes files, when it is a guess to read and the help comes first.
fn dropping(
    d: Diagnostic,
    op: &OpSpec,
    line: &CommandLine,
    drop: &[usize],
    title: &str,
) -> Diagnostic {
    let fix = |level| Fix::command(title, level, line.without(drop));
    if op.writes() {
        d.fix(fix(Applicability::PossiblyWrong))
            .fix(help_fix(Some(op.verb)))
    } else {
        d.fix(fix(Applicability::MachineApplicable))
    }
}

fn takes_flag(grammar: &Grammar, op: &OpSpec, name: &str) -> bool {
    grammar
        .global_flags
        .iter()
        .chain(op.flags)
        .any(|f| f.name == name)
}

fn unknown_flag(grammar: &Grammar, op: &OpSpec, line: &CommandLine, at: usize) -> Diagnostic {
    let word = &line.argv[at];
    let names: Vec<&str> = grammar
        .global_flags
        .iter()
        .chain(op.flags)
        .map(|f| f.name)
        .collect();
    let listed: Vec<String> = names.iter().map(|n| format!("--{n}")).collect();
    let bare = word.trim_start_matches('-');
    let mut d = refusal(
        ids::CLI_UNKNOWN_FLAG,
        format!("`{word}` is not a flag of `{}`", op.verb),
        line.token(at),
    )
    .expected(format!("one of: {}", listed.join(", ")))
    .actual(format!("`{word}`"));
    if let Some(guess) = nearest(bare, names.iter().copied()) {
        let argv = line.with(at, &format!("--{guess}"));
        d = d.fix(Fix::command(
            format!("Did you mean `--{guess}`?"),
            Applicability::PossiblyWrong,
            argv,
        ));
    }
    d.fix(help_fix(Some(op.verb)))
}

fn request(
    grammar: &Grammar,
    op: &'static OpSpec,
    line: &CommandLine,
    host: Option<&'static str>,
    target: Option<String>,
    given: &[(usize, &str)],
    cwd: &Path,
) -> Request {
    let flags: BTreeMap<&'static str, bool> = grammar
        .global_flags
        .iter()
        .chain(op.flags)
        .map(|f| (f.name, given.iter().any(|&(_, g)| g == f.name)))
        .collect();
    Request {
        verb: op.verb,
        host,
        target,
        flags,
        argv: line.argv.clone(),
        cwd: cwd.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{Cancellation, Progress, TargetSpec};
    use exact_op::Outcome;

    fn nothing(_: &Request) -> Outcome {
        Outcome::default()
    }

    fn op(
        verb: &'static str,
        hosts: &'static [&'static str],
        target: Option<TargetSpec>,
    ) -> OpSpec {
        OpSpec {
            verb,
            summary: "s",
            description: "d",
            handler: nothing,
            hosts,
            target,
            flags: &[],
            side_effects: &[],
            progress: Progress::None,
            cancellation: Cancellation::Instant,
            refusals: &[],
            output: "{}",
        }
    }

    static GRAMMAR: std::sync::LazyLock<Grammar> = std::sync::LazyLock::new(|| {
        let ops: &'static [OpSpec] = Box::leak(Box::new([
            op("help", &[], None),
            op(
                "run",
                &["web", "ios"],
                Some(TargetSpec {
                    name: "app",
                    required: false,
                    help: "h",
                }),
            ),
        ]));
        Grammar {
            ops,
            hosts: &["web", "ios", "watchos"],
            global_flags: &[FlagSpec {
                name: "help",
                help: "h",
            }],
        }
    });

    fn parse_line(line: &str) -> Result<Request, Vec<String>> {
        let args: Vec<String> = line.split_whitespace().skip(1).map(String::from).collect();
        parse(&GRAMMAR, &args, Path::new("."))
            .map(|(_, r)| r)
            .map_err(|ds| ds.into_iter().map(|d| d.id).collect())
    }

    #[test]
    fn a_verb_with_hosts_reads_its_host_then_its_target() {
        let r = parse_line("exact run ios shop").unwrap();
        assert_eq!((r.host, r.target.as_deref()), (Some("ios"), Some("shop")));
    }

    #[test]
    fn a_verb_with_hosts_needs_one() {
        assert_eq!(
            parse_line("exact run").unwrap_err(),
            ["cli.missing-argument"]
        );
        assert_eq!(
            parse_line("exact run shop").unwrap_err(),
            ["cli.missing-argument"]
        );
    }

    #[test]
    fn a_host_the_row_does_not_name_is_refused_by_name() {
        let args: Vec<String> = ["run", "watchos"].map(String::from).to_vec();
        let errors = parse(&GRAMMAR, &args, Path::new(".")).unwrap_err();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].id, "cli.host-unsupported");
        assert_eq!(errors[0].message, "`run` does not run on `watchos`");
        assert_eq!(errors[0].host_fact.as_ref().unwrap().host, "watchos");
    }

    #[test]
    fn every_problem_in_a_command_is_reported() {
        let errors = parse_line("exact help ios extra --nope").unwrap_err();
        assert_eq!(
            errors,
            [
                "cli.host-unsupported",
                "cli.unexpected-argument",
                "cli.unknown-flag"
            ]
        );
    }

    #[test]
    fn help_flag_runs_help_for_the_verb() {
        let r = parse_line("exact run --help").unwrap();
        assert_eq!((r.verb, r.target.as_deref()), ("help", Some("run")));
    }

    #[test]
    fn help_is_refused_for_what_the_verb_is_refused_for_but_needs_no_host() {
        assert_eq!(parse_line("exact run --help").unwrap().verb, "help");
        assert_eq!(
            parse_line("exact run watchos --help").unwrap_err(),
            ["cli.host-unsupported"]
        );
        assert_eq!(
            parse_line("exact run ios shop extra --help").unwrap_err(),
            ["cli.unexpected-argument"]
        );
        assert_eq!(
            parse_line("exact --help --nope").unwrap_err(),
            ["cli.unknown-flag"]
        );
    }

    #[test]
    fn nearest_finds_a_slip_and_nothing_else() {
        assert_eq!(nearest("verison", ["help", "version"]), Some("version"));
        assert_eq!(nearest("deploy", ["help", "version"]), None);
    }
}
