//! The build CLI's human and structured diagnostics. @ref LLP 1035.005 D2.

use std::{io::Write, path::Path, process::ExitCode};

pub(crate) const USAGE: &str = "usage: contract build <file.contract> [--stdin | --stdin-as <used.contract>] [-o <file.plan>] [--json] [--errors-only] [--map (requires -o)] [--entry <kind> (requires -o; no --map or --stdin)] [--surface terminal (no --entry)]";

struct Options<'a> {
    input: &'a str,
    output: Option<&'a str>,
    json: bool,
    errors_only: bool,
    map: bool,
    /// The file's text is stdin's, read as if saved at `input` (an editor's
    /// unsaved buffer): its `use` lines and diagnostics name that path.
    stdin: bool,
    /// `--stdin-as`: stdin's text is instead read as if saved at this file,
    /// one the input uses (the unsaved buffer of a file built with its app).
    stdin_as: Option<&'a str>,
    /// A widget entry's kind (LLP 1126 D2): its plan instead of the app's,
    /// compiled as the bake compiles it from `app.json` beside the input.
    entry: Option<&'a str>,
    /// `--surface terminal`: the terminal's lowering of a GUI source, for
    /// measuring it on the terminal host (LLP 1121 stage 11 C), which runs
    /// only a terminal plan (LLP 1101.003 D9).
    profile: contract_lower::Profile,
}

fn options(args: &[String]) -> Option<Options<'_>> {
    let (mut input, mut output, mut json, mut map, mut entry) = (None, None, false, false, None);
    let (mut errors_only, mut stdin, mut profile) = (false, false, None);
    let mut stdin_as = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" if !json => json = true,
            "--errors-only" if !errors_only => errors_only = true,
            "--map" if !map => map = true,
            "--stdin" if !stdin => stdin = true,
            "--stdin-as" if !stdin => {
                stdin = true;
                stdin_as = Some(args.next()?.as_str());
                if stdin_as?.starts_with('-') {
                    return None;
                }
            }
            "-o" if output.is_none() => {
                output = Some(args.next()?.as_str());
                if output?.starts_with('-') {
                    return None;
                }
            }
            "--entry" if entry.is_none() => {
                entry = Some(args.next()?.as_str());
                if entry?.starts_with('-') {
                    return None;
                }
            }
            "--surface" if profile.is_none() => {
                profile = Some(match args.next()?.as_str() {
                    "gui" => contract_lower::Profile::Web,
                    "terminal" => contract_lower::Profile::Terminal,
                    _ => return None,
                });
            }
            name if !name.starts_with('-') && input.is_none() => input = Some(name),
            _ => return None,
        }
    }
    // An entry plan has no source map yet: `--map` with `--entry` is refused.
    if (map || entry.is_some()) && output.is_none()
        || (map || stdin || profile.is_some()) && entry.is_some()
    {
        return None;
    }
    Some(Options {
        input: input?,
        output,
        json,
        errors_only,
        map,
        stdin,
        stdin_as,
        entry,
        profile: profile.unwrap_or_default(),
    })
}

/// `--entry`: the named widget's plan, from `app.json` beside the input.
fn build_entry(input: &str, kind: &str, output: &str, json: bool, errors_only: bool) -> ExitCode {
    let dir = Path::new(input)
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let manifest = match contract::Manifest::read(dir) {
        Ok(manifest) => manifest,
        Err(message) => {
            return report(
                &error("contract-build-manifest", message, Some(input)),
                json,
                1,
            )
        }
    };
    let entries = match contract::snapshot::compile_entries(dir, &manifest) {
        Ok(entries) => entries,
        Err(errors) => return report_all(&errors, &[], json, 1),
    };
    let Some(entry) = entries.get(kind) else {
        let message = format!(
            "app.json declares no widget `{kind}`; its kinds are {:?}",
            entries.keys().collect::<Vec<_>>()
        );
        return report(
            &error("contract-build-entry", message, Some(input)),
            json,
            1,
        );
    };
    let warnings: Vec<_> = if errors_only {
        Vec::new()
    } else {
        contract_lower::termination::plan_warnings(&entry.plan)
            .into_iter()
            .map(|finding| {
                let mut warning = contract::CompileError::warning(finding);
                warning.file = Some(Path::new(input).into());
                warning
            })
            .collect()
    };
    let bytes = entry.plan.encode();
    if let Err(error) = write_output(output, &bytes) {
        return report(&error, json, 1);
    }
    if json {
        return report_all(&[], &warnings, true, 0);
    }
    println!(
        "{input}: entry {kind}, {} nodes, {} bytes",
        entry.plan.nodes.len(),
        bytes.len()
    );
    print_warnings(&warnings);
    ExitCode::SUCCESS
}

fn error(id: &str, message: String, file: Option<&str>) -> contract::CompileError {
    contract::CompileError {
        pass: "cli",
        id: id.into(),
        message,
        span: contract_syntax::Span::default(),
        file: file.map(|file| Path::new(file).into()),
        related: Box::new([]),
    }
}

fn report(error: &contract::CompileError, json: bool, code: u8) -> ExitCode {
    report_all(std::slice::from_ref(error), &[], json, code)
}

/// Every diagnostic, the refusals and then the warnings (LLP 1116 D6): one
/// JSON array, or each on its own lines.
fn report_all(
    errors: &[contract::CompileError],
    warnings: &[contract::CompileError],
    json: bool,
    code: u8,
) -> ExitCode {
    if json {
        let all: Vec<String> = errors.iter().chain(warnings).map(|e| e.to_json()).collect();
        println!("[{}]", all.join(","));
    } else {
        for error in errors {
            eprintln!("{error}{}", contract::excerpt(error));
        }
        print_warnings(warnings);
    }
    ExitCode::from(code)
}

/// The warnings as text, in their rank's order (`contract::warning_rank`),
/// with the SF Symbols only the web draws blank in one line
/// (`contract::web_only_line`), and the literal colours that stay one in
/// dark mode in one line past one (`warning_rank::one_scheme_line`).
fn print_warnings(warnings: &[contract::CompileError]) {
    use contract_lower::warning_rank::{one_scheme_close, one_scheme_line, one_scheme_site};
    let (web, rest): (Vec<_>, Vec<_>) = warnings.iter().partition(|w| contract::web_only(w));
    let sites: Vec<String> = rest
        .iter()
        .filter(|w| one_scheme_site(&w.id, &w.message))
        .map(|w| w.to_string())
        .collect();
    let close = rest.iter().find(|w| one_scheme_close(&w.id, &w.message));
    let one = match close {
        Some(close) if sites.len() > 1 => Some(one_scheme_line(&close.to_string(), &sites)),
        _ => None,
    };
    let mut said = false;
    for warning in rest {
        if let Some(line) = one.as_ref().filter(|_| {
            one_scheme_site(&warning.id, &warning.message)
                || one_scheme_close(&warning.id, &warning.message)
        }) {
            if !said {
                eprintln!("{line}{}", contract::excerpt(warning));
                said = true;
            }
            continue;
        }
        eprintln!("{warning}{}", contract::excerpt(warning));
    }
    if let Some(first) = web.first() {
        eprintln!("{}", contract::web_only_line(&first.to_string(), web.len()));
    }
}

pub(super) fn run(args: &[String]) -> ExitCode {
    if matches!(args, [flag] if flag == "--help" || flag == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let Some(options) = options(args) else {
        return report(
            &error("contract-build-usage", USAGE.into(), None),
            args.iter().any(|arg| arg == "--json"),
            2,
        );
    };
    // The TypeScript bake owns ambient API checks; refuse its inputs until it returns.
    let dir = Path::new(options.input)
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let module = dir.join("app.ts");
    if module.exists() {
        return report(
            &error(
                "contract-typescript-unsupported",
                "TypeScript data modules are not supported yet in exact3; replace app.ts with Rust data or declared sources before building".into(),
                module.to_str(),
            ),
            options.json,
            1,
        );
    }
    if let (Some(kind), Some(output)) = (options.entry, options.output) {
        return build_entry(
            options.input,
            kind,
            output,
            options.json,
            options.errors_only,
        );
    }
    if !options.stdin {
        return build(&options);
    }
    let mut text = String::new();
    if let Err(cause) = std::io::Read::read_to_string(&mut std::io::stdin(), &mut text) {
        let message = format!("stdin: {cause}");
        return report(
            &error("contract-build-stdin", message, Some(options.input)),
            options.json,
            1,
        );
    }
    let held = options.stdin_as.unwrap_or(options.input);
    contract::with_contract_texts(vec![(held.into(), text)], || build(&options))
}

fn build(options: &Options) -> ExitCode {
    let &Options {
        input,
        output,
        json,
        errors_only,
        map,
        stdin,
        profile,
        ..
    } = options;
    // The map is always built: it prices each component for the summary.
    let want_map = map;
    // A game's surface arguments are checked apart: against a declaration older than the
    // game's Rust they are warnings, never hiding the compile's own refusals.
    let contract::Advised {
        compiled: (compiled, mut warnings),
        surfaces,
        clocks,
    } = contract::compile_path_advised(Path::new(input), true, profile);
    let refused = match &surfaces {
        Ok(s) if s.newer.is_none() => s.findings.clone(),
        Ok(_) => Vec::new(),
        // An unreadable declaration; the compile reports unreadable sources.
        Err(all) => all
            .iter()
            .filter(|e| e.id == "analyze-surface-declaration")
            .cloned()
            .collect(),
    };
    if !json && !errors_only {
        for finding in &clocks {
            eprintln!("{}", crate::warning(finding.clone()));
        }
    }
    // Warnings never fail the build; they follow its refusals (LLP 1116 D6).
    if let Ok(s) = &surfaces {
        if s.newer.is_some() && !json && !errors_only {
            crate::surface_warnings(s);
        }
    }
    // Under `--json` the advice above joins the array's warnings: stdout is
    // one JSON value and stderr stays empty.
    if json {
        let stale = surfaces.as_ref().ok().filter(|s| s.newer.is_some());
        warnings.extend(
            clocks
                .into_iter()
                .chain(stale.map(|s| s.findings.clone()).unwrap_or_default())
                .map(|e| contract::CompileError {
                    pass: "warning",
                    ..e
                }),
        );
    }
    if errors_only {
        warnings.clear();
    }
    let (plan, map) = match compiled {
        Ok(_) if !refused.is_empty() => return report_all(&refused, &warnings, json, 1),
        Ok(compiled) => compiled,
        Err(mut errors) => {
            errors.extend(refused);
            if !errors
                .iter()
                .any(|e| contract_syntax::migrate::is_retired(&e.id))
            {
                errors = contract::cap_diagnostics(errors);
            }
            return report_all(&errors, &warnings, json, 1);
        }
    };
    // Existing declarations are an author's data seam. Refresh them from this
    // successful compile, including imported source changes, without creating
    // declarations for builds that never requested TypeScript. Text that is
    // not saved (`--stdin`) writes none: they stay the saved sources'.
    let declaration = format!("{input}.d.ts");
    if !stdin && Path::new(&declaration).is_file() {
        let exports = contract::design_exports(Path::new(&input));
        let types = match contract::typescript_exporting(&plan, exports.as_deref(), &[]) {
            Ok(types) => types,
            Err(message) => return report(&error("contract-types", message, Some(input)), json, 1),
        };
        if std::fs::read(&declaration).ok().as_deref() != Some(types.as_bytes()) {
            if let Err(error) = write_output(&declaration, types.as_bytes()) {
                return report(&error, json, 1);
            }
            if !json {
                eprintln!("{declaration}: regenerated, since a source's signature changed (the types app.ts imports)");
            }
        }
    }
    let bytes = plan.encode();
    if let Some(output) = output {
        if let Some(map) = map.as_ref().filter(|_| want_map) {
            // Publish the map first. Between these atomic renames a reader
            // may see a digest mismatch, which it must refuse; it can never
            // mistake a partial map or a partial plan for an accepted pair.
            if let Err(error) =
                write_output(&format!("{output}.map.json"), map.json(&bytes).as_bytes())
            {
                return report(&error, json, 1);
            }
        }
        if let Err(error) = write_output(output, &bytes) {
            return report(&error, json, 1);
        }
    }
    if json {
        // A complete JSON value even on success, the warnings its only
        // entries; no prose on either stream.
        return report_all(&[], &warnings, true, 0);
    } else {
        println!(
            "{input}: {} slots, {} derives, {} resources, {} actions, {} nodes, {} regions, {} bytes",
            plan.slots.len(),
            plan.derives.len(),
            plan.resources.len(),
            plan.actions.len(),
            plan.nodes.len(),
            plan.regions.len(),
            bytes.len()
        );
        // Every use is inlined: name what the plan's size is made of.
        if let Some(map) = &map {
            let code = map.component_code_costs(&plan);
            let top: Vec<_> = code
                .iter()
                .take(5)
                .map(|(name, instances, bytes)| {
                    format!(
                        "{name}: {bytes} B ({instances} instance{})",
                        if *instances == 1 { "" } else { "s" }
                    )
                })
                .collect();
            println!(
                "  own plan code by component (shared bodies counted per use): {}",
                top.join(", ")
            );
            let costs = map.component_costs();
            if !costs.is_empty() {
                let top: Vec<String> = costs
                    .iter()
                    .take(5)
                    .map(|(name, uses, nodes)| format!("{name} {nodes} ({uses}×)"))
                    .collect();
                println!(
                    "  nodes by component, inlined uses included: {}",
                    top.join(", ")
                );
            }
        }
        print_warnings(&warnings);
    }
    ExitCode::SUCCESS
}

// A reader observes either complete output. Only a temporary file this
// invocation successfully created is removed on failure.
fn write_output(path: &str, bytes: &[u8]) -> Result<(), contract::CompileError> {
    let temporary = format!("{path}.{}.tmp", std::process::id());
    let refusal =
        |cause: std::io::Error| error("contract-output-write", cause.to_string(), Some(path));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(refusal)?;
    let written = file.write_all(bytes);
    drop(file);
    let result = written.and_then(|_| std::fs::rename(&temporary, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result.map_err(refusal)
}

#[cfg(test)]
mod options_tests {
    use super::options;

    #[test]
    fn an_entry_takes_an_output_and_no_map() {
        let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(options(&args(&["a.contract", "--entry", "card", "-o", "card.plan"])).is_some());
        assert!(options(&args(&["a.contract", "--entry", "card"])).is_none());
        assert!(options(&args(&[
            "a.contract",
            "--entry",
            "card",
            "--map",
            "-o",
            "card.plan"
        ]))
        .is_none());
    }
}
