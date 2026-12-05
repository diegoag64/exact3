use std::env::{consts, home_dir, var_os};
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

pub(crate) const JDK_TOOLS: [&str; 3] = ["bin/java", "bin/javac", "bin/javap"];
pub(crate) const JNI_PLATFORM: &str = if cfg!(target_os = "macos") {
    "darwin"
} else {
    "linux"
};

pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    pub(crate) fn new(label: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("exact-surface-jvm-{}-{label}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

pub(crate) fn jni_platform_header() -> PathBuf {
    Path::new("include").join(JNI_PLATFORM).join("jni_md.h")
}

pub(crate) fn jvm_library() -> PathBuf {
    format!("lib/server/{}jvm{}", consts::DLL_PREFIX, consts::DLL_SUFFIX).into()
}

pub(crate) fn jdk_home() -> PathBuf {
    let mut candidates = Vec::new();
    if let Some(home) = var_os("JAVA_HOME") {
        candidates.push(PathBuf::from(home));
    } else if cfg!(target_os = "macos") {
        for prefix in ["/opt/homebrew", "/usr/local"] {
            candidates
                .push(Path::new(prefix).join("opt/openjdk@17/libexec/openjdk.jdk/Contents/Home"));
        }
        let registered = "Library/Java/JavaVirtualMachines";
        for directory in [
            Path::new("/").join(registered),
            home_dir().unwrap_or_default().join(registered),
        ] {
            candidates.extend(installations(&directory).map(|path| path.join("Contents/Home")));
        }
    } else {
        candidates.extend(installations(Path::new("/usr/lib/jvm")));
    }
    supported_jdk(candidates).expect("set JAVA_HOME to a JDK 17 or newer")
}

fn installations(directory: &Path) -> impl Iterator<Item = PathBuf> {
    directory
        .read_dir()
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
}

pub(crate) fn supported_jdk(candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    candidates
        .into_iter()
        .filter_map(|path| path.canonicalize().ok())
        .filter(|path| {
            JDK_TOOLS.iter().all(|tool| executable(&path.join(tool)))
                && readable_file(&path.join("include/jni.h"))
                && readable_file(&path.join(jni_platform_header()))
                && readable_file(&path.join(jvm_library()))
        })
        .find(|path| {
            fs::read_to_string(path.join("release")).is_ok_and(|release| {
                release
                    .lines()
                    .find_map(|line| line.strip_prefix("JAVA_VERSION=\""))
                    .and_then(|version| version.split(['.', '"', '-']).next()?.parse::<u32>().ok())
                    .is_some_and(|major| major >= 17)
            })
        })
}

fn readable_file(path: &Path) -> bool {
    path.is_file() && fs::File::open(path).is_ok()
}

fn executable(path: &Path) -> bool {
    path.is_file()
        && CString::new(path.as_os_str().as_bytes()).is_ok_and(|path| unsafe {
            libc::faccessat(libc::AT_FDCWD, path.as_ptr(), libc::X_OK, libc::AT_EACCESS) == 0
        })
}
