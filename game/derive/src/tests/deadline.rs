use super::*;
use std::process::Command;

fn accepts(earliest: bool) -> bool {
    let method = super::classified::methods(quote!(tracks: [Value(a, b)]));
    let method = if earliest {
        method.replace("max", "min")
    } else {
        method
    };
    let code = format!(
        r#"
extern crate self as exact_game_core;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Tick(u64);
struct Track<T>(Option<Tick>, std::marker::PhantomData<T>);
impl<T> Track<T> {{ fn deadline(&self) -> Option<Tick> {{ self.0 }} }}
struct Value {{ a: Track<()>, b: Track<()> }}
trait Look {{ fn until(&self) -> Option<Tick>; }}
{method}
fn main() {{
    for (a, b, expected) in [(Some(Tick(3)), Some(Tick(9)), Some(Tick(9))),
        (Some(Tick(9)), Some(Tick(3)), Some(Tick(9))), (None, Some(Tick(9)), None)] {{
        assert_eq!(Value {{ a: Track(a, std::marker::PhantomData), b: Track(b, std::marker::PhantomData) }}.until(), expected);
    }}
}}
"#
    );
    let dir = std::env::temp_dir().join(format!("exact-track-{}-{earliest}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("check.rs");
    let bin = dir.join("check");
    std::fs::write(&src, code).unwrap();
    let output = Command::new("rustc")
        .arg(&src)
        .arg("-o")
        .arg(&bin)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = Command::new(&bin).output().unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    output.status.success()
}
#[test]
fn the_generated_latest_end_runs_and_the_earliest_end_seed_is_refused() {
    assert!(accepts(false));
    assert!(!accepts(true));
}

#[test]
fn an_untracked_look_keeps_its_expansion() {
    let actual = expand(quote!(looks: [Still])).unwrap().to_string();
    assert_eq!(actual, include_str!("untracked.txt").trim());
}
