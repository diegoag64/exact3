use super::*;
use std::process::Command;

fn compile(source: &str, release: bool) -> std::result::Result<(), String> {
    let dir = std::env::temp_dir().join(format!(
        "exact-look-fields-{}-{release}-{}",
        std::process::id(),
        std::thread::current().name().unwrap_or("test")
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("check.rs");
    std::fs::write(&src, source).unwrap();
    let result = Command::new("rustc")
        .arg("--crate-type=lib")
        .arg("-Adead_code")
        .arg(format!("-Cdebug-assertions={}", !release))
        .arg(&src)
        .arg("-o")
        .arg(dir.join("check.rlib"))
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    if result.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8(result.stderr).unwrap())
    }
}
fn declarations(input: TokenStream) -> String {
    expand(input).unwrap().to_string()
}
// Only top-level implementations and anonymous validation constants are compiled.
pub(super) fn methods(input: TokenStream) -> String {
    let mut item = TokenStream::new();
    let mut kept = String::new();
    for token in expand(input).unwrap() {
        let end = matches!(&token, proc_macro2::TokenTree::Group(g) if g.delimiter() == proc_macro2::Delimiter::Brace)
            || matches!(&token, proc_macro2::TokenTree::Punct(p) if p.as_char() == ';');
        item.extend([token]);
        if end {
            let text = item.to_string();
            if text.starts_with("impl :: exact_game_core :: Look") || text.starts_with("const _") {
                kept.push_str(&text);
                if text.starts_with("const _") {
                    kept.push(';');
                }
            }
            item = TokenStream::new();
        }
    }
    kept
}
const HEADER: &str = r#"
extern crate self as exact_game_core;
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)] pub struct Tick(u64);
pub struct Track<T>(T);
impl<T> Track<T> { fn deadline(&self) -> Option<Tick> { Some(Tick(1)) } }
trait Look { #[cfg(debug_assertions)] fn until(&self) -> Option<Tick> { None } }
"#;
#[test]
fn omitted_and_wrong_fields_are_refused_in_both_profiles() {
    for release in [false, true] {
        for (definition, fields, expected) in [
            ("struct Flash { short: Track<f32>, long: Track<f32> }", quote!(Flash(short)), Some("long")),
            ("struct Flash { short: Track<f32>, long: Track<f32> }", quote!(Flash(short, long)), None),
            ("struct Fake; impl Fake { fn deadline(&self)->Option<Tick> { None } } struct Flash { short: Fake }", quote!(Flash(short)), Some("Track")),
            ("struct Flash { short: Track<f32> }", quote!(Flash(short)), None),
        ] {
            let result = compile(&format!("{HEADER}\n{definition}\n{}", methods(quote!(tracks: [#fields]))), release);
            match expected { Some(text) => assert!(result.as_ref().is_err_and(|e| e.contains(text)), "expected {text}: {result:?}; {}", methods(quote!(tracks: [#fields]))), None => result.unwrap() }
        }
    }
}
#[test]
fn full_paths_are_matched_and_a_type_is_emitted_once() {
    let out = declarations(quote!(looks: [a::Glow], tracks: [a::Glow(alpha), b::Glow(scale)]));
    assert_eq!(out.matches("Look for a :: Glow").count(), 1);
    for release in [false, true] {
        let good = "mod a { pub struct Glow { pub alpha: crate::Track<f32> } } mod b { pub struct Glow { pub scale: crate::Track<f32> } }";
        let method = methods(quote!(tracks: [a::Glow(alpha), b::Glow(scale)]));
        compile(&format!("{HEADER}\n{good}\n{method}"), release).unwrap();
        let bad = good.replace("pub scale: crate::Track<f32>", "pub scale: u32");
        assert!(compile(&format!("{HEADER}\n{bad}\n{method}"), release)
            .unwrap_err()
            .contains("Track"));
    }
}

#[test]
fn plain_fields_are_explicit_and_tuple_fields_are_complete() {
    for release in [false, true] {
        for (definition, fields) in [
            (
                "struct Flash { short: Track<f32>, color: u32 }",
                quote!(Flash(short; color)),
            ),
            ("struct Flash(Track<f32>, u32);", quote!(Flash(0; 1))),
            ("struct Flash { color: u32 }", quote!(Flash(; color))),
        ] {
            compile(
                &format!(
                    "{HEADER}\n{definition}\n{}",
                    methods(quote!(tracks: [#fields]))
                ),
                release,
            )
            .unwrap();
        }
    }
}

#[test]
fn repeated_tracks_are_refused_with_compiling_twins_in_both_profiles() {
    for release in [false, true] {
        for (bad, good, expected) in [
            (
                quote!(looks: [Flash], tracks: [Flash(short, long)], tracks: []),
                quote!(looks: [Flash], tracks: [Flash(short, long)]),
                "tracks section is given twice",
            ),
            (
                quote!(tracks: [], tracks: [Flash(short, long)]),
                quote!(tracks: [Flash(short, long)]),
                "tracks section is given twice",
            ),
            (
                quote!(tracks: [Flash(short, long), Flash(short)]),
                quote!(tracks: [Flash(short, long)]),
                "tracked path is given twice",
            ),
        ] {
            let definition = "struct Flash { short: Track<f32>, long: Track<f32> }";
            let emitted = match expand(bad.clone()) {
                Ok(_) => methods(bad),
                Err(error) => error.to_compile_error().to_string(),
            };
            let result = compile(&format!("{HEADER}\n{definition}\n{emitted}"), release);
            assert!(
                result.as_ref().is_err_and(|e| e.contains(expected)),
                "expected {expected}: {result:?}"
            );
            compile(
                &format!("{HEADER}\n{definition}\n{}", methods(good)),
                release,
            )
            .unwrap();
        }
    }
}
