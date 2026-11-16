use std::path::PathBuf;

pub fn main() {
    let given: Result<Vec<String>, _> = std::env::args_os()
        .skip(2)
        .map(|s| s.into_string())
        .collect();
    let (args, mut envelope) = match given {
        Ok(args) => {
            let envelope = match parse(&args) {
                Ok(options) => exact_static_web::build(&options),
                Err(message) => exact_static_web::usage(message),
            };
            (args, envelope)
        }
        Err(_) => (
            Vec::new(),
            exact_static_web::usage("Arguments must be UTF-8"),
        ),
    };
    envelope.receipt.argv = args.clone();
    let output = if args.iter().any(|s| s == "--json") {
        serde_json::to_string(&envelope).expect("An operation envelope serializes")
    } else {
        let mut text = format!("{}: {}", envelope.verdict.word(), envelope.text);
        for finding in &envelope.findings {
            text.push_str(&format!("\n{}", exact_diag::render(finding)));
        }
        text
    };
    use std::io::Write;
    if let Err(error) = writeln!(std::io::stdout().lock(), "{output}") {
        eprintln!("Cannot write the build result: {error}");
        std::process::exit(3);
    }
    std::process::exit(envelope.exit_code);
}

pub(super) fn parse(args: &[String]) -> Result<exact_static_web::Build, String> {
    if args.first().map(String::as_str) != Some("build") {
        return Err("Expected build APP --out DIRECTORY".into());
    }
    let app = args
        .get(1)
        .filter(|s| !s.starts_with('-'))
        .ok_or("Expected an app directory")?;
    let mut out = None;
    let mut fragment = None;
    let mut development = false;
    let mut json = false;
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--dev" if !development => development = true,
            "--json" if !json => json = true,
            flag @ ("--out" | "--fragment") => {
                i += 1;
                let value = args
                    .get(i)
                    .filter(|s| !s.starts_with('-'))
                    .ok_or_else(|| format!("{flag} needs a value"))?;
                let slot = if flag == "--out" {
                    &mut out
                } else {
                    &mut fragment
                };
                if slot.replace(value.clone()).is_some() {
                    return Err(format!("{flag} is repeated"));
                }
            }
            flag => return Err(format!("Unexpected argument {flag}")),
        }
        i += 1;
    }
    Ok(exact_static_web::Build {
        app: PathBuf::from(app),
        out: PathBuf::from(out.ok_or("Expected --out DIRECTORY")?),
        development,
        fragment,
    })
}
