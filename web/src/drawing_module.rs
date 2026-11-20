//! Verify a drawer's build-only signature and the worker's Wasm ABI.
use crate::drawing_layout::{Layout, SECTION};
use std::collections::BTreeMap;
use wasmparser::{
    Export, ExternalKind, FuncType, FuncValidatorAllocations, Operator, OperatorsReader, Parser,
    Payload, TypeRef, ValType, ValidPayload, Validator,
};

fn parse_error(error: wasmparser::BinaryReaderError) -> String {
    format!("cannot read drawer module: {error}")
}

pub(super) fn check(bytes: &[u8], pages: u64, layout: &Layout) -> Result<Vec<u8>, String> {
    if !bytes.starts_with(b"\0asm\x01\0\0\0") {
        return Err("needs a WebAssembly module".into());
    }
    let fixed = || format!("use one fixed memory of {pages} pages as declared in memory_pages");
    let constant = "export draw_layout as a constant function () -> i32";
    let mut memory_found = false;
    let mut types = Vec::new();
    let mut functions = Vec::new();
    let mut globals = Vec::new();
    let mut exports = BTreeMap::<&str, Export<'_>>::new();
    let mut function = 0;
    let mut id = None;
    let mut signature = None;
    let mut validator = Validator::new();
    let mut allocations = FuncValidatorAllocations::default();
    let mut custom_sections = Vec::new();
    let mut end = 8;
    for section in Parser::new(0).parse_all(bytes) {
        let section = section.map_err(parse_error)?;
        let start = end;
        if let Some((_, range)) = section.as_section() {
            end = range.end;
        }
        if let ValidPayload::Func(check, body) = validator.payload(&section).map_err(parse_error)? {
            let mut check = check.into_validator(allocations);
            check.validate(&body).map_err(parse_error)?;
            allocations = check.into_allocations();
        }
        match section {
            Payload::TypeSection(reader) => {
                types = reader
                    .into_iter_err_on_gc_types()
                    .collect::<wasmparser::Result<_>>()
                    .map_err(parse_error)?;
            }
            Payload::ImportSection(imports) => {
                if let Some(import) = imports.into_iter().next() {
                    let import = import.map_err(parse_error)?;
                    if matches!(import.ty, TypeRef::Memory(_)) {
                        return Err(fixed());
                    }
                    return Err(format!(
                        "remove import `{}::{}`; the drawer uses no imports",
                        import.module, import.name
                    ));
                }
            }
            Payload::FunctionSection(reader) => {
                functions = reader
                    .into_iter()
                    .collect::<wasmparser::Result<_>>()
                    .map_err(parse_error)?;
            }
            Payload::MemorySection(memories) if !memory_found && memories.count() == 1 => {
                let memory = memories.into_iter().next().unwrap().map_err(parse_error)?;
                if memory.memory64
                    || memory.shared
                    || memory.page_size_log2.is_some()
                    || memory.initial != pages
                    || memory.maximum != Some(pages)
                {
                    return Err(fixed());
                }
                memory_found = true;
            }
            Payload::MemorySection(_) => return Err(fixed()),
            Payload::GlobalSection(reader) => {
                globals = reader
                    .into_iter()
                    .collect::<wasmparser::Result<_>>()
                    .map_err(parse_error)?;
            }
            Payload::ExportSection(reader) => {
                for item in reader {
                    let item = item.map_err(parse_error)?;
                    exports.insert(item.name, item);
                }
            }
            Payload::CodeSectionEntry(body) => {
                if exports
                    .get("draw_layout")
                    .is_some_and(|item| item.kind == ExternalKind::Func && item.index == function)
                {
                    id = constant_i32(body.get_operators_reader().map_err(parse_error)?)
                        .map_err(parse_error)?;
                }
                function += 1;
            }
            Payload::CustomSection(section) => {
                custom_sections.push(start..end);
                if section.name() == SECTION && signature.replace(section.data()).is_some() {
                    return Err("module has more than one layout signature".into());
                }
            }
            _ => {}
        }
    }
    if !memory_found {
        return Err(fixed());
    }
    let signature = signature.ok_or(
        "layout signature: call has a checked signature, module has none; rebuild the drawer",
    )?;
    let function_type = |name, params: &[ValType]| {
        let ty: Option<&FuncType> = exports
            .get(name)
            .filter(|item| item.kind == ExternalKind::Func)
            .and_then(|item| functions.get(item.index as usize))
            .and_then(|index| types.get(*index as usize));
        ty.is_some_and(|ty| ty.params() == params && ty.results() == [ValType::I32])
    };
    if !function_type("draw_layout", &[]) {
        return Err(constant.into());
    }
    if !function_type("draw_run", &[ValType::I32; 3]) {
        return Err("export draw_run as (i32, i32, i32) -> i32".into());
    }
    if !exports
        .get("memory")
        .is_some_and(|item| item.kind == ExternalKind::Memory && item.index == 0)
    {
        return Err("export the fixed memory as memory".into());
    }
    let heap = "export __heap_base as an immutable i32 global aligned to 8 bytes with room for the drawing output";
    let base = exports
        .get("__heap_base")
        .filter(|item| item.kind == ExternalKind::Global)
        .and_then(|item| globals.get(item.index as usize))
        .filter(|global| {
            global.ty.content_type == ValType::I32 && !global.ty.mutable && !global.ty.shared
        })
        .ok_or(heap)?;
    constant_i32(base.init_expr.get_operators_reader())
        .map_err(parse_error)?
        .filter(|base| *base >= 8 && base % 8 == 0 && *base as u64 + 120 <= pages * 65536)
        .ok_or(heap)?;
    layout.verify(signature, id.ok_or(constant)? as u32)?;
    let custom_bytes: usize = custom_sections.iter().map(|section| section.len()).sum();
    let mut served = Vec::with_capacity(bytes.len() - custom_bytes);
    let mut start = 0;
    for section in custom_sections {
        served.extend_from_slice(&bytes[start..section.start]);
        start = section.end;
    }
    served.extend_from_slice(&bytes[start..]);
    Ok(served)
}

fn constant_i32(mut ops: OperatorsReader<'_>) -> wasmparser::Result<Option<i32>> {
    if let Operator::I32Const { value } = ops.read()? {
        if matches!(ops.read()?, Operator::End) && ops.eof() {
            return Ok(Some(value));
        }
    }
    Ok(None)
}
