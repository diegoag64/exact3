use std::{fs, path::Path};

// The executor uses generated SDK bindings. Raw Objective-C lookup and KVC
// would let a private selector, class or undocumented property escape that boundary.
fn forbidden(src: &str, ffi: bool) -> Option<&'static str> {
    let mut compact: String = src.chars().filter(|c| !c.is_whitespace()).collect();
    if ffi {
        for sdk_call in [
            "$ty::class(),new]",
            "NSString::alloc(),initWithBytes:bytes.as_ptr().cast::<std::ffi::c_void>(),length:bytes.len(),encoding:objc2_foundation::NSUTF8StringEncoding]",
            "error,localizedDescription]",
            "device,name]",
            "drawable,texture]",
            "drawable,layer]",
            "texture,device]",
            "buffer,contents]",
            "d,colorAttachments]",
            "&*colors.ok_or(\"Metalcolorattachmentarrayunavailable\")?,objectAtIndexedSubscript:i]",
            "d,depthAttachment]",
            "super(delegate),init]",
            "super(layer),init]",
            "super(self),setOpaque:value]",
            "super(self),setContentsGravity:value]",
            "super(self),setMaximumDrawableCount:value]",
            "super(self),setColorspace:value]",
            "super(self),setFramebufferOnly:value]",
            "super(self),setPixelFormat:value]",
            "super(self),setAllowsNextDrawableTimeout:value]",
            "super(self),setDevice:value]",
            "super(self),setDrawableSize:value]",
            "super(self),pixelFormat]",
            "super(self),colorspace]",
            "super(self),framebufferOnly]",
            "super(self),allowsNextDrawableTimeout]",
            "super(self),maximumDrawableCount]",
            "super(self),superlayer]",
            "super(self),isOpaque]",
            "super(self),removeFromSuperlayer]",
            "super(self),device]",
            "super(self),drawableSize]",
            "super(self),layoutSublayers]",
            "super(self),nextDrawable]",
            "super(self),release]",
        ] {
            compact = compact.replace(&format!("msg_send![{sdk_call}"), "");
        }
    }
    [
        "_MTL",
        "_CAMetal",
        "CAMetalLayerPrivate",
        "NSClassFromString",
        "NSSelectorFromString",
        "objc_getClass",
        "sel_registerName",
        "sel!(_",
        "sel!{_",
        "sel![_",
        "class!(_",
        "class!{_",
        "class![_",
        "msg_send!",
        "objc_msgSend",
        "objc_lookUpClass",
        "class_getInstanceMethod",
        "\"_",
        "AnyClass::get(",
        "Sel::register(",
        "valueForKey",
        "setValue_forKey",
    ]
    .into_iter()
    .find(|token| compact.contains(token))
}
fn scan(dir: &Path) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            scan(&path);
        } else if path.extension().is_some_and(|x| x == "rs") {
            assert_eq!(
                forbidden(
                    &fs::read_to_string(&path).unwrap(),
                    path.ends_with("ffi.rs") || path.parent().is_some_and(|p| p.ends_with("ffi"))
                ),
                None,
                "{}",
                path.display()
            );
        }
    }
}
#[test]
fn executor_uses_public_sdk_bindings() {
    scan(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
}
#[test]
fn seeded_private_class_or_selector_is_caught() {
    for src in [
        "_MTLBinaryArchive",
        "sel! ( _secret )",
        "msg_send![layer, _secret]",
        "NSClassFromString(name)",
        "CAMetalLayerPrivate",
        "msg_send![drawable, frame]",
        "layer.valueForKey(ns_string!(\"contentsScale\"))",
        "unsafe { layer.setValue_forKey(Some(&value), claim_key()) }",
    ] {
        assert!(forbidden(src, true).is_some(), "{src}");
    }
}

/// Every string the executor's source names a system key or constant by (one
/// that looks like `kCG…`, `CGS…` or `kCA…`) must be one the SDK's own headers
/// declare: a `CFSTR("…")` value or an exported name in CoreGraphics,
/// QuartzCore or CoreFoundation. A dictionary key the headers do not declare
/// is undocumented, however public the dictionary.
#[cfg(target_os = "macos")]
fn undeclared(src: &str, headers: &str) -> Vec<String> {
    let mut names = vec![];
    let mut rest = src;
    while let Some(at) = rest.find('"') {
        let after = &rest[at + 1..];
        let Some(end) = after.find('"') else { break };
        let literal = &after[..end];
        rest = &after[end + 1..];
        let system = ["kCG", "CGS", "kCA", "kCF"]
            .iter()
            .any(|p| literal.starts_with(p));
        if system
            && literal
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            let declared = headers.contains(&format!("CFSTR(\"{literal}\")"))
                || headers.contains(&format!(" {literal} "))
                || headers.contains(&format!(" {literal};"));
            if !declared {
                names.push(literal.to_string());
            }
        }
    }
    names
}

/// The headers of the frameworks the executor reads keys of, from the SDK the
/// toolchain builds against.
#[cfg(target_os = "macos")]
fn sdk_headers() -> String {
    let sdk = std::process::Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .output()
        .expect("xcrun");
    assert!(
        sdk.status.success(),
        "no macOS SDK; fix: install Xcode's command line tools"
    );
    let sdk =
        Path::new(String::from_utf8(sdk.stdout).unwrap().trim()).join("System/Library/Frameworks");
    let mut text = String::new();
    for framework in ["CoreGraphics", "QuartzCore", "CoreFoundation"] {
        let dir = sdk.join(format!("{framework}.framework/Headers"));
        for entry in fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|x| x == "h") {
                text.push_str(&fs::read_to_string(&path).unwrap_or_default());
            }
        }
    }
    assert!(
        text.contains("CFSTR(\"kCGSSessionOnConsoleKey\")"),
        "the SDK's CGSession.h was not read"
    );
    text
}

#[cfg(target_os = "macos")]
fn undeclared_in(dir: &Path, headers: &str, found: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            undeclared_in(&path, headers, found);
        } else if path.extension().is_some_and(|x| x == "rs") {
            for name in undeclared(&fs::read_to_string(&path).unwrap(), headers) {
                found.push(format!("{}: {name}", path.display()));
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn executor_names_only_keys_the_sdk_declares() {
    let headers = sdk_headers();
    let mut found = vec![];
    undeclared_in(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &headers,
        &mut found,
    );
    assert!(found.is_empty(), "keys no SDK header declares: {found:?}");
}

#[cfg(target_os = "macos")]
#[test]
fn seeded_an_undocumented_session_key_is_caught() {
    let headers = sdk_headers();
    let read = r#"let locked = flag("CGSSessionScreenIsLocked");"#;
    assert_eq!(undeclared(read, &headers), ["CGSSessionScreenIsLocked"]);
    let documented = r#"let key = CFString::from_static_str("kCGSSessionOnConsoleKey");"#;
    assert!(undeclared(documented, &headers).is_empty());
}

#[test]
fn host_layer_documents_its_monitor() {
    let source = include_str!("../src/host.rs");
    let docs = source
        .split("pub struct HostLayer")
        .next()
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix("/// "))
        .collect::<Vec<_>>()
        .join(" ");
    for warning in [
        "never hold the layer's Objective-C monitor while waiting for the frame thread",
        "Resizing needs no lock",
    ] {
        assert!(docs.contains(warning), "missing host guidance: {warning}");
    }
}
