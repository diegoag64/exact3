use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const ACTION: &str = include_str!("product/action.rs");
const BUTTON: &str = include_str!("product/button.rs");
const FORM: &str = include_str!("product/installed.rs");
const FOCUS: &str = include_str!("../src/lib.rs");
const NO_READER: &str = "
    use exact_scene_focus::{Query, ReadError, Snapshot, Target};

    pub fn focus(
        _: &impl Snapshot, _: Query, _: impl FnMut(Target) -> bool
    ) -> Result<Option<Target>, ReadError> {
        Ok(None)
    }
";
const INSTALL_READER: &str = "pub use exact_scene_focus::find as focus;";
const ACCIDENTAL_INSTALL: &str = "
    #[path = \"installed.rs\"]
    mod installed;

    pub fn register() {
        std::hint::black_box(installed::focus(std::hint::black_box(\"first\")));
    }
";
const CEILING: usize = 32 * 1024;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
        fs::create_dir_all(&root).unwrap();
        let count = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = root.join(format!("focus-product-{}-{count}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, source: &str) {
        fs::write(self.0.join(name), source).unwrap();
    }

    fn rustc(&self, args: &[&str]) {
        let output = Command::new("rustc")
            .current_dir(&self.0)
            .args(["--edition=2021", "-Copt-level=3", "-Ccodegen-units=1"])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }

    fn product(&self, source: &str, linked: bool) -> Vec<u8> {
        let mut args = vec![
            source,
            "--crate-name=focus_fixture",
            "-Cstrip=symbols",
            "-Clto=thin",
            "-Cpanic=abort",
            "-o",
            "product",
        ];
        if linked {
            args.extend(["--extern", "exact_scene_focus=libexact_scene_focus.rlib"]);
        }
        self.rustc(&args);
        fs::read(self.0.join("product")).unwrap()
    }

    fn answer(&self, query: &str) -> String {
        let output = Command::new(self.0.join("product")).arg(query).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn macos_text_bytes(&self) -> Option<usize> {
        if std::env::consts::OS != "macos" {
            return None;
        }
        let output =
            Command::new("size").args(["-m", "product"]).current_dir(&self.0).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let output = String::from_utf8(output.stdout).unwrap();
        Some(
            output
                .lines()
                .find_map(|line| {
                    line.trim()
                        .strip_prefix("Section __text: ")?
                        .split_whitespace()
                        .next()?
                        .parse()
                        .ok()
                })
                .expect("the stripped product has a __text section"),
        )
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn equal_button_bytes(before: &[u8], after: &[u8]) -> Result<(), &'static str> {
    if before == after {
        Ok(())
    } else {
        Err("button-only publication bytes changed")
    }
}

#[test]
#[ignore = "builds five stripped products in the hourly check"]
fn stripped_products_prove_focus_is_linked_only_when_installed() {
    let dir = Scratch::new();
    dir.write("action.rs", ACTION);
    dir.write("button.rs", BUTTON);
    dir.write("button_slot.rs", "pub fn register() {}");
    let absent = dir.product("button.rs", false);
    assert_eq!(dir.answer("press"), "21");

    dir.write("focus.rs", FOCUS);
    dir.rustc(&["focus.rs", "--crate-name=exact_scene_focus", "--crate-type=rlib"]);
    dir.write("button_slot.rs", "use exact_scene_focus as _; pub fn register() {}");
    let uninstalled = dir.product("button.rs", true);
    assert_eq!(equal_button_bytes(&absent, &uninstalled), Ok(()));
    assert_eq!(dir.answer("press"), "21");

    dir.write("installed.rs", FORM);
    dir.write("form_slot.rs", NO_READER);
    let control = dir.product("installed.rs", true);
    let control_text = dir.macos_text_bytes();
    assert_eq!(dir.answer("first"), "21");

    dir.write("form_slot.rs", INSTALL_READER);
    let installed = dir.product("installed.rs", true);
    let growth = installed.len() as isize - control.len() as isize;
    eprintln!("stripped hostless bytes: button absent {}, button uninstalled {}, form control {}, form installed {}, installed delta {growth}",
        absent.len(), uninstalled.len(), control.len(), installed.len());
    if let Some((control, installed)) = control_text.zip(dir.macos_text_bytes()) {
        eprintln!(
            "stripped __text: form control {control}, form installed {installed}, delta {}",
            installed as isize - control as isize
        );
        assert!(installed <= control + CEILING, "installed focus text exceeds {CEILING} B");
    }
    assert!(installed.len() <= control.len() + CEILING, "installed focus exceeds {CEILING} B");
    for (query, answer) in [
        ("first", "24"),
        ("next", "21"),
        ("previous", "24"),
        ("field", "24"),
        ("last", "23"),
        ("disable", "23"),
        ("refuse", "23"),
    ] {
        assert_eq!(dir.answer(query), answer, "stripped {query}");
    }

    dir.write("button_slot.rs", ACCIDENTAL_INSTALL);
    let leaked = dir.product("button.rs", true);
    assert_eq!(dir.answer("press"), "21");
    let result = equal_button_bytes(&absent, &leaked);
    eprintln!("seeded accidental installation: {result:?}");
    assert_eq!(result, Err("button-only publication bytes changed"));
}
