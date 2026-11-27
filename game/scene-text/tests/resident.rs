//! The resident checker (LLP 1183.012 V6): one process answers check, bake,
//! rewrite and describe requests, byte-counted input and JSON output, in the order asked,
//! and each answer is the one-shot command's or the library's own. Its answer
//! times are read in `resident_times`, ignored: run it with `--release --
//! --ignored --nocapture`.

mod common;

use exact_game_core::authoring::describe;
use exact_game_scene_text::{bake, check, rewrite, Seed};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

const FIELD: &str = include_str!("../../fixtures/lantern-field/content/field.scene");

/// A file of this test's own in the temporary directory.
fn scratch(name: &str, bytes: &[u8]) -> String {
    let path = std::env::temp_dir().join(format!("resident-{}-{name}", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    path.display().to_string()
}

fn lantern_bytes() -> Vec<u8> {
    use exact_game_lantern_field::{authored::Authored, LanternField};
    describe::<LanternField, Authored>().unwrap().export()
}

fn request(
    op: &str,
    description: &str,
    files: &[(&str, &str)],
    edit: Option<(&str, Option<&str>)>,
) -> String {
    let (path, value) = edit.unwrap_or(("", None));
    let mut chunks = vec![description, path, value.unwrap_or("")];
    for (name, text) in files {
        chunks.extend([*name, *text]);
    }
    let counts = chunks
        .iter()
        .enumerate()
        .map(|(i, s)| {
            if i == 2 && value.is_none() {
                "-".into()
            } else {
                s.len().to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    format!("{op} {counts}\n{}\n.\n", chunks.concat())
}

/// The library's loop over `input`, with a seed in a development build.
fn looped(input: impl BufRead, out: &mut Vec<u8>, seed: Option<Seed>) -> u8 {
    #[cfg(debug_assertions)]
    if let Some(seed) = seed {
        return exact_game_scene_text::resident_seeded(input, out, seed);
    }
    assert!(
        seed.is_none(),
        "a seed is planted only in a development build"
    );
    exact_game_scene_text::resident(input, out)
}

/// The answers the library's loop gives to `requests`, with a seed or not.
fn answers(requests: &[String], seed: Option<Seed>) -> Vec<String> {
    let input = requests.concat();
    let mut out = Vec::new();
    assert_eq!(looped(input.as_bytes(), &mut out, seed), 0);
    String::from_utf8(out)
        .unwrap()
        .lines()
        .map(String::from)
        .collect()
}

/// A JSON string as an answer writes it, unquoted.
fn unq(s: &str) -> String {
    let mut out = String::new();
    let mut cs = s.chars();
    while let Some(c) = cs.next() {
        match c {
            '\\' => match cs.next().unwrap() {
                'u' => {
                    let hex: String = cs.by_ref().take(4).collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).unwrap()).unwrap());
                }
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
    out
}

/// The text of a string field in an answer.
fn field(answer: &str, name: &str) -> String {
    let at = answer
        .find(&format!("\"{name}\":\""))
        .unwrap_or_else(|| panic!("no {name} in {answer}"));
    let rest = &answer[at + name.len() + 4..];
    let mut end = 0;
    let b = rest.as_bytes();
    while b[end] != b'"' {
        end += if b[end] == b'\\' { 2 } else { 1 };
    }
    unq(&rest[..end])
}

#[test]
fn each_answer_is_the_one_shot_answer() {
    let path = scratch("lantern.description", &lantern_bytes());
    let desc = common::lantern_field();
    let files = [("field.scene", FIELD)];
    let owned = vec![("field.scene".to_string(), FIELD.to_string())];
    let broken = FIELD.replace("bell_radius: 8", "bell_radius: true");
    let asked = [
        request("check", &path, &files, None),
        request("check", &path, &[("field.scene", &broken)], None),
        request("bake", &path, &files, None),
        request(
            "rewrite",
            &path,
            &files,
            Some(("Tuning/default/bell_radius", Some("9.5"))),
        ),
        request(
            "rewrite",
            &path,
            &files,
            Some(("Tuning/default/bell_radius", None)),
        ),
        request(
            "rewrite",
            &path,
            &files,
            Some(("Tuning/default/bell_radius", Some("true"))),
        ),
        request(
            "rewrite",
            &path,
            &files,
            Some(("Tuning/noon/bell_radius", Some("1"))),
        ),
        request("describe", &path, &files, None),
        "not a request\n".into(),
        request("fly", &path, &files, None),
        request("check", &path, &files, None),
    ];
    let got = answers(&asked, None);
    assert_eq!(got.len(), asked.len(), "{got:#?}");
    assert!(
        got[0].starts_with("{\"ok\":true,\"description\":"),
        "{}",
        got[0]
    );
    let refused = check(&desc, &[("field.scene".into(), broken.clone())]);
    assert!(got[1].starts_with("{\"ok\":false"), "{}", got[1]);
    assert_eq!(field(&got[1], "text"), refused.diagnostics[0].to_string());
    let bundle = exact_game_core::data::encode(&bake(&desc, &check(&desc, &owned)).unwrap());
    let hex: String = bundle.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(field(&got[2], "part"), hex);
    let made = rewrite(&desc, &owned, "Tuning/default/bell_radius", "9.5").unwrap();
    assert_eq!(field(&got[3], "text"), made.text);
    assert_eq!(field(&got[3], "was"), "8");
    assert!(got[3].contains(&format!("\"span\":[{},{}]", made.span.0, made.span.1)));
    assert_eq!(
        got[4],
        "{\"ok\":true,\"path\":\"Tuning/default/bell_radius\",\"file\":\"field.scene\",\"was\":\"8\"}"
    );
    assert!(
        got[5].starts_with("{\"ok\":false,\"refused\":\"refused\""),
        "{}",
        got[5]
    );
    assert!(
        field(&got[5], "text").contains("K-value-kind"),
        "{}",
        got[5]
    );
    assert!(
        got[6].starts_with("{\"ok\":false,\"refused\":\"missing\""),
        "{}",
        got[6]
    );
    assert!(
        got[7].contains("\"type\":\"Tuning\",\"key\":\"default\",\"file\":\"field.scene\""),
        "{}",
        got[7]
    );
    assert!(got[7].contains("{\"name\":\"round\",\"type\":\"u32\",\"unit\":\"ticks\",\"variants\":[],\"value\":\"180s\""), "{}", got[7]);
    assert!(
        got[8].starts_with("{\"ok\":false,\"refused\":\"request\""),
        "{}",
        got[8]
    );
    assert!(
        got[9].starts_with("{\"ok\":false,\"refused\":\"request\""),
        "{}",
        got[9]
    );
    assert_eq!(got[10], got[0]);
}

#[test]
fn a_text_with_quotes_escapes_and_wide_characters_comes_back_as_it_went() {
    let path = scratch("escapes.description", &lantern_bytes());
    let text = FIELD.replace(
        "// Lantern",
        "// \"quoted\" \\ tab\t and wide: \u{1F319} é\n// Lantern",
    );
    let files = [("field.scene", text.as_str())];
    let rest = Some(("Tuning/default/round", Some("200s")));
    let got = answers(&[request("rewrite", &path, &files, rest)], None);
    assert_eq!(
        field(&got[0], "text"),
        text.replace("round: 180s", "round: 200s")
    );
}

fn reread(seed: Option<Seed>) {
    let path = scratch(&format!("reread-{seed:?}.description"), &lantern_bytes());
    let line = request("check", &path, &[("field.scene", FIELD)], None);
    let then = describe::<common::ProbeGame, common::Listed>()
        .unwrap()
        .export();
    let reader = Swap {
        lines: vec![line.clone(), line],
        at: 0,
        offset: 0,
        path,
        then,
    };
    let mut out = Vec::new();
    assert_eq!(looped(reader, &mut out, seed), 0);
    let got: Vec<String> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(String::from)
        .collect();
    assert_ne!(
        field(&got[0], "description"),
        field(&got[1], "description"),
        "{got:#?}"
    );
    assert!(got[1].starts_with("{\"ok\":false"), "{}", got[1]);
}

/// Requests read one frame at a time, the description's file replaced by
/// `then` once the first has been answered.
struct Swap {
    lines: Vec<String>,
    at: usize,
    offset: usize,
    path: String,
    then: Vec<u8>,
}

impl std::io::Read for Swap {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let bytes = self.fill_buf()?;
        let n = bytes.len().min(out.len());
        out[..n].copy_from_slice(&bytes[..n]);
        self.consume(n);
        Ok(n)
    }
}
impl BufRead for Swap {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if self.at == 1 {
            std::fs::write(&self.path, &self.then)?;
        }
        Ok(self
            .lines
            .get(self.at)
            .map_or(&[], |l| &l.as_bytes()[self.offset..]))
    }
    fn consume(&mut self, n: usize) {
        self.offset += n;
        if self
            .lines
            .get(self.at)
            .is_some_and(|l| l.len() == self.offset)
        {
            self.at += 1;
            self.offset = 0;
        }
    }
}

#[test]
fn a_description_is_read_again_when_its_bytes_change() {
    reread(None);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_description_kept_after_its_bytes_change_is_refused() {
    let seeded = std::panic::catch_unwind(|| reread(Some(Seed::DescriptionHeld)));
    assert!(seeded.is_err(), "a description kept across a change passes");
}

#[test]
fn the_binary_answers_on_its_standard_input_until_it_ends() {
    let path = scratch("binary.description", &lantern_bytes());
    let mut child = Command::new(env!("CARGO_BIN_EXE_scene-check"))
        .arg("--resident")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let one = request("check", &path, &[("field.scene", FIELD)], None);
    for _ in 0..3 {
        write!(input, "{one}").unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        assert!(line.starts_with("{\"ok\":true"), "{line}");
    }
    drop(input);
    assert!(child.wait().unwrap().success());
}

/// Forty rows of Lantern Field's tuning, after its scene.
fn forty() -> String {
    let mut text = FIELD.to_string();
    for i in 1..40 {
        text.push_str(&format!(
            "  k{i} {{ round: {}s, relight: 0.5s, bell_cooldown: 4s, bell_radius: {i}.5, sense_radius: 13 }}\n",
            100 + i
        ));
    }
    text
}

#[test]
#[ignore]
fn resident_times() {
    use std::time::Instant;
    let path = scratch("times.description", &lantern_bytes());
    let text = forty();
    let files = [("looks.scene", text.as_str())];
    for op in ["check", "bake"] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_scene-check"))
            .arg("--resident")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut times = Vec::new();
        for n in 0..101 {
            let value = format!("{}.25", n % 7);
            let changed = files[0]
                .1
                .replace("bell_radius: 8,", &format!("bell_radius: {value},"));
            let one = request(op, &path, &[(files[0].0, &changed)], None);
            let start = Instant::now();
            write!(input, "{one}").unwrap();
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            times.push(start.elapsed());
            assert!(line.starts_with("{\"ok\":true"), "{line}");
        }
        let cold = times.remove(0);
        times.sort();
        println!(
            "{op} of {} bytes, 40 rows: cold {cold:?}, warm median {:?}, warm 95th {:?}",
            text.len(),
            times[times.len() / 2],
            times[times.len() * 95 / 100]
        );
        drop(input);
        child.wait().unwrap();
    }
}
