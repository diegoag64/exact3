mod browser;
mod captures;
#[cfg(test)]
mod computed;
#[cfg(test)]
mod controls;
mod document;
mod engine;
mod generate;
mod geometry;
mod ledger;
#[cfg(test)]
mod observe;
mod property;
mod reduce;
mod representatives;

fn run(args: &[String]) -> Result<(), String> {
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let engine = || {
        if cfg!(panic = "unwind") {
            Ok(())
        } else {
            Err("Use the default Cargo profile to classify solver traps".to_owned())
        }
    };
    let seed_number = |seed: &str| {
        seed.parse::<u64>()
            .map_err(|_| "Expected a development seed number".to_owned())
    };
    match args.as_slice() {
        ["capture"] => captures::record(),
        ["recapture"] => captures::rotation()
            .and_then(captures::validate_sample)
            .map(|n| println!("Recaptured {n} documents")),
        ["check"] => engine().and_then(|()| ledger::verify()),
        ["refresh-ledger"] => engine().and_then(|()| ledger::refresh()),
        ["case", seed] => engine().and_then(|()| reduce::inspect(seed_number(seed)?)),
        ["reduce", seed] => engine().and_then(|()| reduce::one(seed_number(seed)?)),
        ["cluster"] => engine().and_then(|()| reduce::all()),
        _ => Err("usage: exact-layout-corpus capture | recapture | check | refresh-ledger | case SEED | reduce SEED | cluster".into()),
    }
}

fn main() {
    if let Err(error) = run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
