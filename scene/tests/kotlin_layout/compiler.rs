use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{SystemTime, UNIX_EPOCH},
};

const PIN: &str = include_str!("../../kotlin-compiler.pin");

pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn in_directory(parent: &Path, purpose: &str) -> Self {
        fs::create_dir_all(parent).unwrap();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = parent.join(format!("scene-kotlin-{purpose}-{}-{now}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn output(command: &mut Command) -> Output {
    command.output().unwrap_or_else(|error| panic!("run {command:?}: {error}"))
}

pub fn checked(command: &mut Command) -> Vec<u8> {
    let output = output(command);
    assert!(
        output.status.success(),
        "{command:?}: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    output.stdout
}

pub struct Jdk(Option<PathBuf>);

impl Jdk {
    pub fn resolve() -> Self {
        let home = std::env::var_os("JAVA_HOME").map(PathBuf::from).or_else(|| {
            let works =
                Command::new("javap").arg("-version").output().is_ok_and(|o| o.status.success());
            if works {
                return None;
            }
            let prefix = Command::new("brew").args(["--prefix", "openjdk@17"]).output().ok()?;
            let path = String::from_utf8(prefix.stdout).ok()?;
            prefix
                .status
                .success()
                .then(|| PathBuf::from(path.trim()).join("libexec/openjdk.jdk/Contents/Home"))
        });
        let jdk = Self(home);
        assert!(
            jdk.command("javap").arg("-version").output().is_ok_and(|o| o.status.success()),
            "the Kotlin round trip needs a JDK; put javap on PATH or set JAVA_HOME",
        );
        jdk
    }

    pub fn command(&self, tool: &str) -> Command {
        match &self.0 {
            Some(home) => Command::new(home.join("bin").join(tool)),
            None => Command::new(tool),
        }
    }

    pub fn compile(
        &self,
        compiler: &Compiler,
        directory: &Path,
        name: &str,
        source: &str,
        harness: &str,
    ) -> PathBuf {
        let kotlin = directory.join("SceneGenerated.kt");
        let test = directory.join("RoundTrip.kt");
        fs::write(&kotlin, source).unwrap();
        fs::write(&test, harness).unwrap();
        let jar = directory.join(format!("{name}.jar"));
        let mut command = Command::new(&compiler.0);
        if let Some(home) = &self.0 {
            command.env("JAVA_HOME", home);
        }
        checked(command.args([&kotlin, &test]).arg("-include-runtime").arg("-d").arg(&jar));
        jar
    }
}

pub struct Compiler(PathBuf);

impl Compiler {
    pub fn resolve() -> Self {
        let home = std::env::var_os("HOME").expect("set HOME for the Kotlin compiler cache");
        Self::at_home(Path::new(&home)).unwrap_or_else(|error| panic!("{error}"))
    }

    fn at_home(home: &Path) -> Result<Self, &'static str> {
        let (version, digest) = PIN.trim().split_once(' ').unwrap();
        let installation = home.join(".cache/exact3/kotlin").join(version).join("kotlinc");
        let marker = fs::read_to_string(installation.join(".verified-sha256"));
        let compiler = installation.join("bin/kotlinc");
        if marker.is_ok_and(|marker| marker.trim() == digest) && compiler.is_file() {
            return Ok(Self(compiler));
        }
        Err("The verified Kotlin compiler is missing. Run scene/setup-kotlin-compiler.")
    }
}

#[test]
fn missing_or_unverified_compiler_names_the_setup_command() {
    let root = Scratch::in_directory(Path::new(env!("OUT_DIR")), "compiler-check");
    let (version, _) = PIN.trim().split_once(' ').unwrap();
    let bin = root.0.join(".cache/exact3/kotlin").join(version).join("kotlinc/bin");
    let refused = || Compiler::at_home(&root.0).err().unwrap();
    assert_eq!(
        refused(),
        "The verified Kotlin compiler is missing. Run scene/setup-kotlin-compiler."
    );
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("kotlinc"), "").unwrap();
    assert!(refused().ends_with("Run scene/setup-kotlin-compiler."));
}
