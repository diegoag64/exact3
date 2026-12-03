//! Wrap an admitted bundle as a script and emit bytecode with the paired compiler.

use exact_hermes_sys::{exact_hermes_bytecode_sanity_check, HERMESC_PATH};
use exact_js_api::RuntimeFault;
use exact_js_prelude::check_forbidden_globals;
use std::fmt::Write as _;
use std::ops::Range;
use std::process::{Command, Output};

pub(crate) type CompilerOutput<'a> = dyn Fn(&mut Command) -> std::io::Result<Output> + 'a;

fn invalid_bytecode(detail: impl Into<String>) -> RuntimeFault {
    RuntimeFault::InvalidBytecode {
        detail: detail.into(),
    }
}

/// Hermes v99 execution header, alignment, and section bounds.
pub(crate) fn validate_hbc(bytes: &[u8]) -> Result<(), RuntimeFault> {
    const MAGIC: u64 = 0x1f1903c103bc1fc6;
    const VERSION: u32 = 99;
    if bytes.len() < 128 + 20 {
        return Err(invalid_bytecode(
            "truncated Hermes bytecode; rebuild the module",
        ));
    }
    if (bytes.as_ptr() as usize) % 4 != 0 {
        return Err(invalid_bytecode(
            "misaligned Hermes bytecode; load from an aligned buffer",
        ));
    }
    if bytes[..8] != MAGIC.to_le_bytes() {
        return Err(invalid_bytecode(
            "wrong Hermes bytecode magic; rebuild the module",
        ));
    }
    if bytes[8..12] != VERSION.to_le_bytes() {
        return Err(invalid_bytecode(
            "wrong Hermes bytecode version; rebuild with the paired hermesc",
        ));
    }
    let file_length = word(bytes, 32);
    if bytes.len() != file_length {
        return Err(invalid_bytecode(
            "truncated or extended Hermes bytecode; rebuild the module",
        ));
    }
    if !unsafe { exact_hermes_bytecode_sanity_check(bytes.as_ptr(), bytes.len()) }
        || !sections_fit(bytes)
    {
        return Err(invalid_bytecode(
            "invalid Hermes bytecode section bounds; rebuild with the paired hermesc",
        ));
    }
    Ok(())
}

fn word(bytes: &[u8], offset: usize) -> usize {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize
}

fn sections_fit(bytes: &[u8]) -> bool {
    // The paired validator checks the header. Check extents in the order of
    // visitBytecodeSegmentsInOrder, before the VM reads those tables.
    const TABLES: [(usize, usize); 15] = [
        (40, 12), // function headers
        (44, 4),  // string kinds
        (48, 4),  // identifier hashes
        (52, 4),  // small strings
        (56, 8),  // overflow strings
        (60, 1),  // string storage
        (80, 1),  // literal values
        (84, 1),  // object keys
        (88, 8),  // object shapes
        (64, 8),  // bigints
        (68, 1),  // bigint storage
        (72, 8),  // regexps
        (76, 1),  // regexp storage
        (100, 8), // module table
        (104, 8), // function sources
    ];
    let Some(end) = TABLES.iter().try_fold(128usize, |end, &(field, width)| {
        end.next_multiple_of(4)
            .checked_add(word(bytes, field).checked_mul(width)?)
            .filter(|&end| end <= bytes.len() - 20)
    }) else {
        return false;
    };
    let debug_start = word(bytes, 108);
    let Some(debug) = bytes[..bytes.len() - 20].get(debug_start..) else {
        return false;
    };
    if debug_start < end || debug_start % 4 != 0 || debug.len() < 16 {
        return false;
    }
    let debug_len = 16
        + 8 * word(debug, 0) as u64
        + word(debug, 4) as u64
        + 12 * word(debug, 8) as u64
        + word(debug, 12) as u64;
    word(bytes, 36) < word(bytes, 40) && debug_len <= debug.len() as u64
}

pub(crate) fn compile_script_to_hbc(
    name: &str,
    js: &str,
    output: &CompilerOutput<'_>,
) -> Result<Vec<u8>, RuntimeFault> {
    let dir = tempfile::tempdir()
        .map_err(|e| invalid_bytecode(format!("create temp dir for {name}: {e}")))?;
    let in_path = dir.path().join("input.js");
    let out_path = dir.path().join("output.hbc");
    std::fs::write(&in_path, js)
        .map_err(|e| invalid_bytecode(format!("write {name} source: {e}")))?;
    let out = output(
        Command::new(HERMESC_PATH)
            .args([
                "-O",
                "-emit-binary",
                "-Xes6-block-scoping",
                "-emit-async-break-check",
                "-out",
            ])
            .arg(&out_path)
            .arg(&in_path),
    )
    .map_err(|e| invalid_bytecode(format!("spawn hermesc for {name}: {e}")))?;
    if !out.status.success() {
        return Err(invalid_bytecode(format!(
            "hermesc failed for {name}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    let bytes = std::fs::read(out_path)
        .map_err(|e| invalid_bytecode(format!("read compiled {name}.hbc: {e}")))?;
    validate_hbc(&bytes)?;
    Ok(bytes)
}

/// A formatted module that has passed native admission, with its export metadata.
///
/// ```compile_fail
/// use exact_js_hermes::BundleInput;
/// let _ = BundleInput { source: "", range: 0..0, bindings: &[] };
/// ```
pub struct BundleInput<'a> {
    source: &'a str,
    range: Range<usize>,
    bindings: &'a [(String, String)],
}

impl<'a> BundleInput<'a> {
    pub fn admit(
        source: &'a str,
        range: Range<usize>,
        bindings: &'a [(String, String)],
    ) -> Result<Self, RuntimeFault> {
        check_forbidden_globals(source)?;
        if !source
            .get(range.clone())
            .is_some_and(|clause| clause.starts_with("export {") && clause.ends_with("};"))
        {
            return Err(invalid_export_range());
        }
        for (_, local) in bindings {
            check_forbidden_globals(local)?;
        }
        Ok(Self {
            source,
            range,
            bindings,
        })
    }

    pub(crate) fn wrap(&self, range: Option<Range<usize>>) -> Result<String, RuntimeFault> {
        let range = range.ok_or_else(missing_export_range)?;
        if range != self.range {
            return Err(invalid_export_range());
        }
        let mut wrapped = String::with_capacity(self.source.len() + 256);
        wrapped.push_str(
            "globalThis.__exact_exports = Object.freeze((function() {\n\"use strict\";\n",
        );
        wrapped.push_str(&self.source[..range.start]);
        wrapped.push_str(&self.source[range.end..]);
        wrapped.push_str("\nreturn { __proto__: null");
        for (exported, local) in self.bindings {
            let name = serde_json::Value::String(exported.clone());
            write!(wrapped, ", [{name}]: ").unwrap();
            for ch in local.chars() {
                if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '$') {
                    wrapped.push(ch);
                } else {
                    write!(wrapped, "\\u{{{:x}}}", ch as u32).unwrap();
                }
            }
        }
        wrapped.push_str(" };\n})());\n");
        Ok(wrapped)
    }
}

fn invalid_export_range() -> RuntimeFault {
    invalid_bytecode("export range must name the parsed export clause; rebuild app.ts")
}

pub(crate) fn missing_export_range() -> RuntimeFault {
    invalid_bytecode("missing export range; compile the verified TypeScript bundle")
}
