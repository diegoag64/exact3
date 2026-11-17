//! Session material contains only the assigned app, guide and prebuilt tools.
use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn guide(defaults: crate::Arm) -> String {
    format!(
        "{}{}{}",
        include_str!("../guides/before.md"),
        match defaults {
            crate::Arm::C => include_str!("../guides/defaults-c.md"),
            crate::Arm::D => include_str!("../guides/defaults-d.md"),
        },
        include_str!("../guides/after.md")
    )
}

pub fn directory(root: &Path, arm: crate::Arm, tools: &[PathBuf]) -> Result<(), String> {
    fs::create_dir(root).map_err(|e| e.to_string())?;
    fs::create_dir(root.join("app")).map_err(|e| e.to_string())?;
    fs::create_dir(root.join("tools")).map_err(|e| e.to_string())?;
    fs::write(root.join("GUIDE.md"), guide(arm)).map_err(|e| e.to_string())?;
    let defaults = match arm {
        crate::Arm::C => "C",
        crate::Arm::D => "D",
    };
    fs::write(root.join("app/app.json"),format!(r#"{{"name":"Screen","app":{{"id":"dev.exact.screen","name":"Screen"}},"layoutDefaults":"{defaults}"}}"#)).map_err(|e|e.to_string())?;
    fs::write(
        root.join("app/app.contract"),
        "component App\n  view\n    column\n      text \"Screen\"\n",
    )
    .map_err(|e| e.to_string())?;
    for tool in tools {
        if !tool.is_file()
            || fs::symlink_metadata(tool)
                .map_err(|e| e.to_string())?
                .file_type()
                .is_symlink()
        {
            return Err(
                "provide a prebuilt regular executable, never a link into the source tree".into(),
            );
        }
        let name = tool.file_name().ok_or("tool has no filename")?;
        fs::copy(tool, root.join("tools").join(name)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn confine(root: &Path) -> Result<(), String> {
    use std::os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    };
    #[repr(C)]
    struct Rules {
        access: u64,
    }
    #[repr(C, packed)]
    struct Beneath {
        allowed: u64,
        fd: i32,
    }
    let path = std::ffi::CString::new(root.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    // ABI 1 suffices for reads, directory enumeration and execution. Writes
    // and filesystem mutations are also confined; newer rights are queried.
    let abi = unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            std::ptr::null::<u8>(),
            0,
            1,
        )
    };
    if abi < 1 {
        return Err(format!(
            "filesystem isolation unavailable: {}",
            std::io::Error::last_os_error()
        ));
    }
    let mut access = (1u64 << 13) - 1;
    if abi >= 2 {
        access |= 1 << 13;
    }
    if abi >= 3 {
        access |= 1 << 14;
    }
    let rules = Rules { access };
    let fd = unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            &rules,
            std::mem::size_of::<Rules>(),
            0,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let rules_fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
    let dir = unsafe { libc::open(path.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
    if dir < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let directory = unsafe { OwnedFd::from_raw_fd(dir) };
    let beneath = Beneath {
        allowed: (1 << 0) | (1 << 2) | (1 << 3),
        fd: directory.as_raw_fd(),
    };
    if unsafe {
        libc::syscall(
            libc::SYS_landlock_add_rule,
            rules_fd.as_raw_fd(),
            1,
            &beneath,
            0,
        )
    } < 0
    {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let app = std::ffi::CString::new(root.join("app").as_os_str().as_bytes())
        .map_err(|e| e.to_string())?;
    let app_fd = unsafe { libc::open(app.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
    if app_fd < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let app_fd = unsafe { OwnedFd::from_raw_fd(app_fd) };
    let writable = Beneath {
        allowed: access,
        fd: app_fd.as_raw_fd(),
    };
    if unsafe {
        libc::syscall(
            libc::SYS_landlock_add_rule,
            rules_fd.as_raw_fd(),
            1,
            &writable,
            0,
        )
    } < 0
    {
        return Err(std::io::Error::last_os_error().to_string());
    }
    if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } < 0
        || unsafe { libc::syscall(libc::SYS_landlock_restrict_self, rules_fd.as_raw_fd(), 0) } < 0
    {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn confine(_: &Path) -> Result<(), String> {
    Err("filesystem isolation needs a platform adapter and its planted-file probe".into())
}

/// Add only the assigned task's public material; the definition, conditions,
/// held-out data and reference sources never enter the session directory.
pub fn material(root: &Path, task: &Path, arm: crate::Arm) -> Result<(), String> {
    let definition: serde_json::Value =
        serde_json::from_slice(&fs::read(task.join("task.json")).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    if definition["status"] != "web-ready" {
        return Err("finish the task's references and graders before packaging it".into());
    }
    fn copy(from: &Path, to: &Path) -> Result<(), String> {
        let meta = fs::symlink_metadata(from).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            return Err("public material must not link outside its task".into());
        }
        if meta.is_dir() {
            fs::create_dir(to).map_err(|e| e.to_string())?;
            for entry in fs::read_dir(from).map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                copy(&entry.path(), &to.join(entry.file_name()))?;
            }
        } else {
            fs::copy(from, to).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    copy(&task.join("BRIEF.md"), &root.join("BRIEF.md"))?;
    fs::create_dir(root.join("screenshots")).map_err(|e| e.to_string())?;
    for (index, width) in [320, 390, 768, 1280].iter().enumerate() {
        copy(
            &task.join(format!("screenshots/{width}.png")),
            &root.join(format!("screenshots/reference-{}.png", index + 1)),
        )?;
    }
    for name in ["assets", "app.forma"] {
        let from = task.join("references").join(name);
        if from.exists() {
            copy(&from, &root.join("app").join(name))?;
        }
    }
    if definition.get("broken").is_some() {
        let name = match arm {
            crate::Arm::C => "C",
            crate::Arm::D => "D",
        };
        let relative = definition["broken"][name]
            .as_str()
            .ok_or("broken source is missing")?;
        if Path::new(relative)
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err("broken source must stay inside the task".into());
        }
        copy(&task.join(relative), &root.join("app/app.contract"))?;
        copy(
            &task.join(format!("screenshots/broken-{name}.png")),
            &root.join("screenshots/initial.png"),
        )?;
    }
    Ok(())
}
