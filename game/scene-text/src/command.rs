//! `scene-check <description> <content dir> [--bake <bundle>] [--assets <assets
//! dir> <out dir>]`: checks every `.scene` file of a directory against an
//! authoring description, prints every refusal, and exits with 1 when there is
//! one and 2 when it could not read its inputs; with `--bake`, makes the bundle,
//! and with `--assets`, checks the game's declared assets and the handles its
//! scenes and tables name against the files and bakes them (LLP 1183.006).
//! Nothing is written unless every check of both passes: then the bundle and
//! its digest, `<bundle>.keys` beside it with its key texts, and the assets'
//! out directory.

use crate::{bake, check, Desc, Diagnostic, PartKind, Pos, Seed, Seeds, Verdict};
use exact_game_asset_bake::{prepare_dir, write_dir, Named, Prepared};
use exact_game_core::data::{encode, Hasher};

const USAGE: &str = "usage: scene-check <description> <content dir> [--bake <bundle>] [--assets <assets dir> <out dir>]";

/// Runs the command on its arguments, and gives its exit code.
pub fn command(args: &[String]) -> u8 {
    run(args, Seeds::default())
}

/// [`command`] with a seeded failure.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn command_seeded(args: &[String], seed: Seed) -> u8 {
    run(args, Seeds(Some(seed)))
}

/// A bundle made and not yet written: its path, bytes and key texts.
type Bundle<'a> = (&'a String, Vec<u8>, Vec<u8>);

fn run(args: &[String], seeds: Seeds) -> u8 {
    let (mut out, mut assets, mut bad) = (None, None, args.len() < 2);
    let mut rest = args.iter().skip(2);
    while let Some(flag) = rest.next() {
        match flag.as_str() {
            "--bake" => (out, bad) = (rest.next(), bad || out.is_some()),
            "--assets" => assets = rest.next().zip(rest.next()),
            _ => bad = true,
        }
    }
    let wanted = |flag: &str, given: bool| !args.iter().any(|a| a == flag) || given;
    if bad || !wanted("--bake", out.is_some()) || !wanted("--assets", assets.is_some()) {
        eprintln!("{USAGE}");
        return 2;
    }
    let (description, dir) = (&args[0], &args[1]);
    let bytes = match std::fs::read(description) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("{description}: {e}");
            return 2;
        }
    };
    let desc = match Desc::read(&bytes) {
        Ok(desc) => desc,
        Err(fault) => {
            let (file, pos) = (description.clone(), Pos { line: 1, col: 1 });
            println!("{}", Diagnostic { file, pos, fault });
            return 1;
        }
    };
    let mut files = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            eprintln!("{dir}: {e}");
            return 2;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "scene") {
            match std::fs::read_to_string(&path) {
                Ok(text) => files.push((path.display().to_string(), text)),
                Err(e) => {
                    eprintln!("{}: {e}", path.display());
                    return 2;
                }
            }
        }
    }
    let verdict = check(&desc, &files);
    let early = seeds.has(Seed::WrittenBeforeChecked);
    let mut refused = !verdict.diagnostics.is_empty();
    let mut bundle = None;
    if let Some(out) = out.filter(|_| !refused) {
        match bake(&desc, &verdict) {
            Ok(b) => bundle = Some(made(out, &verdict, encode(&b))),
            Err(why) => (println!("{out}: {why}"), refused = true).1,
        }
    }
    if early {
        if let Some(code) = bundle.take().and_then(write_bundle) {
            return code;
        }
    }
    let mut prepared = None;
    if let Some((from, to)) = assets {
        match prepare_assets(&desc, &verdict, from, to) {
            Ok(p) if early => drop(write_assets(to, p)),
            Ok(p) => prepared = Some((to, p)),
            Err(refusals) => {
                (
                    refusals.iter().for_each(|r| println!("{r}")),
                    refused = true,
                )
                    .1
            }
        }
    }
    if refused {
        if !verdict.diagnostics.is_empty() {
            println!("{}", verdict.report());
        }
        return 1;
    }
    if let Some(code) = bundle.and_then(write_bundle) {
        return code;
    }
    if let Some(code) = prepared.and_then(|(to, p)| write_assets(to, p)) {
        return code;
    }
    println!(
        "{} files checked against description {:#018x}: no refusal",
        files.len(),
        verdict.digest
    );
    0
}

/// The bundle's bytes and its key texts, beside it and out of its digest
/// (LLP 1183.004 K17).
fn made<'a>(out: &'a String, verdict: &Verdict, bytes: Vec<u8>) -> Bundle<'a> {
    let texts = verdict.parts.iter().flat_map(|p| match p.kind {
        PartKind::Table => p.rows.iter().map(|(k, _)| k.as_str()).collect(),
        PartKind::Scene => p.paths.iter().map(String::as_str).collect(),
        PartKind::Prefab => Vec::new(),
    });
    let keys = exact_game_scene::key_texts(texts);
    (out, bytes, keys)
}

/// Writes a bundle and its keys; the exit code where it could not.
fn write_bundle((out, bytes, keys): Bundle) -> Option<u8> {
    let mut digest = Hasher::new();
    digest.bytes(&bytes);
    for (path, bytes) in [(out.clone(), &bytes), (format!("{out}.keys"), &keys)] {
        if let Err(e) = std::fs::write(&path, bytes) {
            eprintln!("{path}: {e}");
            return Some(2);
        }
    }
    println!("bundle {:#018x}, {} bytes", digest.finish(), bytes.len());
    None
}

/// The asset pass: every declared asset and every handle the scenes name,
/// checked against the files and baked, nothing written.
fn prepare_assets(
    desc: &Desc,
    verdict: &Verdict,
    from: &str,
    to: &str,
) -> Result<Prepared, Vec<String>> {
    use exact_game_asset::Kind;
    let named = (verdict.assets.iter())
        .map(|h| Named {
            path: h.path.clone(),
            kind: [Kind::Picture, Kind::Sound][(h.kind == 2) as usize],
            file: h.file.clone(),
            line: h.pos.line,
        })
        .collect();
    let (d, at) = (&desc.description, std::path::Path::new);
    let seeds = exact_game_asset_bake::Seeds::default();
    prepare_dir(at(from), at(to), d.assets.clone(), named, d.hz, seeds)
}

/// Writes a prepared asset bake and reports it; the exit code where it could
/// not.
fn write_assets(to: &str, prepared: Prepared) -> Option<u8> {
    let report = match write_dir(std::path::Path::new(to), prepared) {
        Ok(report) => report,
        Err(errors) => {
            errors.iter().for_each(|e| eprintln!("{e}"));
            return Some(2);
        }
    };
    let b = &report.baked;
    let mut h = Hasher::new();
    h.bytes(&b.facts);
    println!(
        "assets: {} records ({} written, {} decoded), catalogue {} bytes, facts {:#018x}",
        b.records.len(),
        report.written,
        b.work.decoded,
        b.catalogue.len(),
        h.finish()
    );
    b.notes.iter().for_each(|n| println!("{n}"));
    print!("{}", b.ledger);
    None
}
