//! ES2024/ES2025 `RegExp.prototype` getters (`source`, `flags`, `global`, `ignoreCase`,
//! `multiline`, `dotAll`, `unicode`, `unicodeSets`, `sticky`, `hasIndices`),
//! `RegExp.prototype[Symbol.{match, matchAll, replace, search, split}]`, and `RegExp.escape`.

use crate::builtins::BuiltinId;
use crate::collections::{
    SYM_MATCH, SYM_MATCH_ALL, SYM_REPLACE, SYM_SEARCH, SYM_SPLIT, SYM_TO_STRING_TAG, same_value,
    symbol_to_prop_key,
};
use crate::descriptor::alloc_accessor_pair;
use crate::func_meta::put_own_prop_with_attrs;
use crate::object::{alloc_array, alloc_native_fn, array_push, get_prop_result, put_prop_with_ic};
use crate::proxy::is_callable;
use crate::regexp::{FLAG_D, FLAG_G, FLAG_I, FLAG_M, FLAG_S, FLAG_U, FLAG_V, FLAG_Y};
use crate::shape::{PROP_ACCESSOR, PROP_CONFIGURABLE, PROP_WRITABLE};
use crate::string::{heap_string_to_rust, value_to_bool};
use crate::vm::Vm;
use ibex_heap::{CellHeader, CellKind, ElementsKind, OutOfMemory, RegExpCell};
use ibex_value::{HeapPtr32, Value};

pub const RE_GET_SOURCE: u32 = 1;
pub const RE_GET_FLAGS: u32 = 2;
pub const RE_GET_GLOBAL: u32 = 3;
pub const RE_GET_IGNORE_CASE: u32 = 4;
pub const RE_GET_MULTILINE: u32 = 5;
pub const RE_GET_DOT_ALL: u32 = 6;
pub const RE_GET_UNICODE: u32 = 7;
pub const RE_GET_UNICODE_SETS: u32 = 8;
pub const RE_GET_STICKY: u32 = 9;
pub const RE_GET_HAS_INDICES: u32 = 10;
pub const RE_SYM_MATCH: u32 = 20;
pub const RE_SYM_MATCH_ALL: u32 = 21;
pub const RE_SYM_REPLACE: u32 = 22;
pub const RE_SYM_SEARCH: u32 = 23;
pub const RE_SYM_SPLIT: u32 = 24;
pub const RE_ESCAPE: u32 = 30;
pub const RE_MATCH_ALL_NEXT: u32 = 31;

fn def_getter(vm: &mut Vm, target: HeapPtr32, prop: &str, op: u32) -> Result<(), OutOfMemory> {
    let saved = vm.push_root(Value::from_object(target));
    let fn_name = format!("get {prop}");
    let getter = alloc_native_fn(vm, BuiltinId::RegExpProtoOp as u32, &fn_name, op)?;
    let r_g = vm.push_root(Value::from_object(getter));
    let pair = alloc_accessor_pair(vm, vm.root_at(r_g), Value::UNDEFINED)?;
    let atom = vm.roots.atoms.intern(prop);
    let t_live = vm.root_at(saved).as_ptr().unwrap();
    vm.pop_roots(saved);
    put_own_prop_with_attrs(vm, t_live, atom, pair, PROP_ACCESSOR | PROP_CONFIGURABLE)
}

fn def_sym_method(
    vm: &mut Vm,
    target: HeapPtr32,
    sym: ibex_value::SymbolId,
    fn_name: &str,
    op: u32,
) -> Result<(), OutOfMemory> {
    let saved = vm.push_root(Value::from_object(target));
    let f = alloc_native_fn(vm, BuiltinId::RegExpProtoOp as u32, fn_name, op)?;
    let key = symbol_to_prop_key(sym);
    let atom = vm.roots.atoms.intern(&key);
    let t_live = vm.root_at(saved).as_ptr().unwrap();
    vm.pop_roots(saved);
    put_own_prop_with_attrs(
        vm,
        t_live,
        atom,
        Value::from_object(f),
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )
}

/// Wire `RegExp.prototype` getters, `[Symbol.*]` methods, and `RegExp.escape`.
pub fn init_regexp_proto_extras(vm: &mut Vm) -> Result<(), OutOfMemory> {
    for (prop, op) in [
        ("source", RE_GET_SOURCE),
        ("flags", RE_GET_FLAGS),
        ("global", RE_GET_GLOBAL),
        ("ignoreCase", RE_GET_IGNORE_CASE),
        ("multiline", RE_GET_MULTILINE),
        ("dotAll", RE_GET_DOT_ALL),
        ("unicode", RE_GET_UNICODE),
        ("unicodeSets", RE_GET_UNICODE_SETS),
        ("sticky", RE_GET_STICKY),
        ("hasIndices", RE_GET_HAS_INDICES),
    ] {
        let rp = vm.roots.intrinsics.regexp_proto;
        def_getter(vm, rp, prop, op)?;
    }
    for (sym, name, op) in [
        (SYM_MATCH, "[Symbol.match]", RE_SYM_MATCH),
        (SYM_MATCH_ALL, "[Symbol.matchAll]", RE_SYM_MATCH_ALL),
        (SYM_REPLACE, "[Symbol.replace]", RE_SYM_REPLACE),
        (SYM_SEARCH, "[Symbol.search]", RE_SYM_SEARCH),
        (SYM_SPLIT, "[Symbol.split]", RE_SYM_SPLIT),
    ] {
        let rp = vm.roots.intrinsics.regexp_proto;
        def_sym_method(vm, rp, sym, name, op)?;
    }
    let esc = alloc_native_fn(vm, BuiltinId::RegExpProtoOp as u32, "escape", RE_ESCAPE)?;
    let a_esc = vm.roots.atoms.intern("escape");
    let rc = vm.roots.intrinsics.regexp_ctor;
    put_own_prop_with_attrs(
        vm,
        rc,
        a_esc,
        Value::from_object(esc),
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )?;
    Ok(())
}

fn regexp_exec_step(vm: &mut Vm, rx: Value, s_val: Value) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_rx = scope.root(rx);
    let h_s = scope.root(s_val);
    let a_exec = scope.vm().roots.atoms.intern("exec");
    let exec_fn = get_prop_result(scope.vm(), rx, a_exec, None)?;
    if is_callable(scope.vm_ref(), exec_fn) {
        let rx_v = scope.get(h_rx);
        let sv = scope.get(h_s);
        let res = scope.vm().call_value(exec_fn, rx_v, &[sv])?;
        if !res.is_object() && !res.is_null() {
            return Err(scope.vm().make_type_error(
                "RegExp exec method returned something other than an Object or null",
            ));
        }
        return Ok(res);
    }
    let rx_v = scope.get(h_rx);
    if !crate::regexp_js::is_regexp(scope.vm_ref(), rx_v) {
        return Err(scope
            .vm()
            .make_type_error("RegExpExec called on incompatible receiver"));
    }
    let sv = scope.get(h_s);
    crate::regexp_js::builtin_regexp_exec(scope.vm(), rx_v, &[sv])
}

fn advance_string_index(s: &str, index: usize, unicode: bool) -> usize {
    if !unicode {
        return index + 1;
    }
    let units: Vec<u16> = s.encode_utf16().collect();
    if index + 1 >= units.len() {
        return index + 1;
    }
    let first = units[index];
    let second = units[index + 1];
    if (0xD800..=0xDBFF).contains(&first) && (0xDC00..=0xDFFF).contains(&second) {
        index + 2
    } else {
        index + 1
    }
}

/// ES2024 `GetSubstitution(matched, str, pos, captures, namedCaptures, replacementTemplate)`.
fn apply_get_substitution(
    vm: &mut Vm,
    matched: &str,
    full_u16: &[u16],
    pos: usize,
    captures: &[Option<String>],
    named_caps: Option<Value>,
    tmpl: &str,
) -> Result<String, Value> {
    let mut scope = vm.root_scope();
    let h_nc = named_caps.map(|v| scope.root(v));
    let bytes = tmpl.as_bytes();
    let mut out = String::with_capacity(tmpl.len());
    let mut i = 0usize;
    let m_len = matched.encode_utf16().count();
    while i < bytes.len() {
        if bytes[i] == b'$' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'$' => {
                    out.push('$');
                    i += 2;
                    continue;
                }
                b'&' => {
                    out.push_str(matched);
                    i += 2;
                    continue;
                }
                b'`' => {
                    out.push_str(&String::from_utf16_lossy(
                        &full_u16[..pos.min(full_u16.len())],
                    ));
                    i += 2;
                    continue;
                }
                b'\'' => {
                    let after = (pos + m_len).min(full_u16.len());
                    out.push_str(&String::from_utf16_lossy(&full_u16[after..]));
                    i += 2;
                    continue;
                }
                b'<' if h_nc.is_some() => {
                    if let Some(rel_end) = tmpl[i + 2..].find('>') {
                        let gname = &tmpl[i + 2..i + 2 + rel_end];
                        let atom = scope.vm().roots.atoms.intern(gname);
                        let ncv = scope.get(h_nc.unwrap());
                        let gv = get_prop_result(scope.vm(), ncv, atom, None)?;
                        if !gv.is_undefined() {
                            out.push_str(&crate::coerce::to_string_val(scope.vm(), gv)?);
                        }
                        i = i + 2 + rel_end + 1;
                        continue;
                    }
                }
                c if c.is_ascii_digit() => {
                    let d1 = (c - b'0') as usize;
                    if i + 2 < bytes.len() && bytes[i + 2].is_ascii_digit() {
                        let n2 = d1 * 10 + (bytes[i + 2] - b'0') as usize;
                        if n2 >= 1 && n2 <= captures.len() {
                            if let Some(ref s) = captures[n2 - 1] {
                                out.push_str(s);
                            }
                            i += 3;
                            continue;
                        }
                    }
                    if d1 >= 1 && d1 <= captures.len() {
                        if let Some(ref s) = captures[d1 - 1] {
                            out.push_str(s);
                        }
                        i += 2;
                        continue;
                    }
                }
                _ => {}
            }
        }
        let ch = tmpl[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    Ok(out)
}

fn regexp_escape_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for (idx, ch) in s.chars().enumerate() {
        if idx == 0 && ch.is_ascii_alphanumeric() {
            out.push_str(&format!("\\x{:02x}", ch as u32));
            continue;
        }
        match ch {
            '^' | '$' | '\\' | '.' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|'
            | '/' => {
                out.push('\\');
                out.push(ch);
            }
            '\u{0009}' => out.push_str("\\t"),
            '\u{000A}' => out.push_str("\\n"),
            '\u{000B}' => out.push_str("\\v"),
            '\u{000C}' => out.push_str("\\f"),
            '\u{000D}' => out.push_str("\\r"),
            ',' | '-' | '=' | '<' | '>' | '#' | '&' | '!' | '%' | ':' | ';' | '@' | '~' | '\''
            | '`' | '"' | ' ' => {
                out.push_str(&format!("\\x{:02x}", ch as u32));
            }
            c if (c as u32) <= 0xFF
                && (c.is_whitespace() || (c as u32) == 0xFEFF || (c as u32) < 0x20) =>
            {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c if c.is_whitespace() || matches!(c as u32, 0x2028 | 0x2029 | 0xFEFF) => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

/// Dispatch all `BuiltinId::RegExpProtoOp` operations.
pub fn dispatch_regexp_proto_op(
    vm: &mut Vm,
    op: u32,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let arg0 = args.first().copied().unwrap_or(Value::UNDEFINED);
    let arg1 = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    match op {
        RE_ESCAPE => {
            if !arg0.is_string() {
                return Err(vm.make_type_error("RegExp.escape requires a string argument"));
            }
            let raw = unsafe { heap_string_to_rust(vm.heap.cage_base(), arg0.as_ptr().unwrap()) };
            let escaped = regexp_escape_str(&raw);
            let sp = vm
                .alloc_str(&escaped)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            Ok(Value::from_string(sp))
        }
        RE_GET_FLAGS => {
            if !this_val.is_object() {
                return Err(
                    vm.make_type_error("RegExp.prototype.flags getter called on non-object")
                );
            }
            let mut scope = vm.root_scope();
            let h_t = scope.root(this_val);
            let mut out = String::new();
            for (prop, ch) in [
                ("hasIndices", 'd'),
                ("global", 'g'),
                ("ignoreCase", 'i'),
                ("multiline", 'm'),
                ("dotAll", 's'),
                ("unicode", 'u'),
                ("unicodeSets", 'v'),
                ("sticky", 'y'),
            ] {
                let atom = scope.vm().roots.atoms.intern(prop);
                let tv = scope.get(h_t);
                let v = get_prop_result(scope.vm(), tv, atom, None)?;
                if unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), v) } {
                    out.push(ch);
                }
            }
            let sp = scope
                .vm()
                .alloc_str(&out)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            Ok(Value::from_string(sp))
        }
        RE_GET_SOURCE => {
            if !this_val.is_object() {
                return Err(
                    vm.make_type_error("RegExp.prototype.source getter called on non-object")
                );
            }
            let ptr = this_val.as_ptr().unwrap();
            if ptr == vm.roots.intrinsics.regexp_proto {
                let sp = vm
                    .alloc_ascii(b"(?:)")
                    .map_err(|_| vm.make_range_error("Out of memory"))?;
                return Ok(Value::from_string(sp));
            }
            let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
            if hdr.kind() != Some(CellKind::RegExp) {
                return Err(vm.make_type_error(
                    "RegExp.prototype.source getter called on incompatible receiver",
                ));
            }
            let src = unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const RegExpCell)).source };
            Ok(Value::from_string(src))
        }
        RE_GET_GLOBAL | RE_GET_IGNORE_CASE | RE_GET_MULTILINE | RE_GET_DOT_ALL | RE_GET_UNICODE
        | RE_GET_UNICODE_SETS | RE_GET_STICKY | RE_GET_HAS_INDICES => {
            if !this_val.is_object() {
                return Err(vm.make_type_error("RegExp flag getter called on non-object"));
            }
            let ptr = this_val.as_ptr().unwrap();
            if ptr == vm.roots.intrinsics.regexp_proto {
                return Ok(Value::UNDEFINED);
            }
            let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
            if hdr.kind() != Some(CellKind::RegExp) {
                return Err(
                    vm.make_type_error("RegExp flag getter called on incompatible receiver")
                );
            }
            let flags = unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const RegExpCell)).flags };
            let bit = match op {
                RE_GET_GLOBAL => FLAG_G,
                RE_GET_IGNORE_CASE => FLAG_I,
                RE_GET_MULTILINE => FLAG_M,
                RE_GET_DOT_ALL => FLAG_S,
                RE_GET_UNICODE => FLAG_U,
                RE_GET_UNICODE_SETS => FLAG_V,
                RE_GET_STICKY => FLAG_Y,
                RE_GET_HAS_INDICES => FLAG_D,
                _ => 0,
            };
            Ok(Value::from_bool((flags & bit) != 0))
        }
        RE_SYM_MATCH => {
            if !this_val.is_object() {
                return Err(
                    vm.make_type_error("RegExp.prototype[Symbol.match] called on non-object")
                );
            }
            let mut scope = vm.root_scope();
            let h_rx = scope.root(this_val);
            let s_rust = crate::coerce::to_string_val(scope.vm(), arg0)?;
            let sp = scope
                .vm()
                .alloc_str(&s_rust)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            let h_s = scope.root(Value::from_string(sp));
            let a_flags = scope.vm().roots.atoms.intern("flags");
            let rx_v = scope.get(h_rx);
            let flags_v = get_prop_result(scope.vm(), rx_v, a_flags, None)?;
            let flags_s = crate::coerce::to_string_val(scope.vm(), flags_v)?;
            let global = flags_s.contains('g');
            if !global {
                let (rx_v, sv) = (scope.get(h_rx), scope.get(h_s));
                return regexp_exec_step(scope.vm(), rx_v, sv);
            }
            let full_unicode = flags_s.contains('u') || flags_s.contains('v');
            let a_li = scope.vm().roots.atoms.intern("lastIndex");
            let rx_v = scope.get(h_rx);
            put_prop_with_ic(scope.vm(), rx_v, a_li, Value::from_f64(0.0), None)?;
            let arr = alloc_array(scope.vm(), 4, ElementsKind::PackedValues)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            let h_arr = scope.root(Value::from_object(arr));
            let a_0 = scope.vm().roots.atoms.intern("0");
            let mut n = 0usize;
            loop {
                let (rx_v, sv) = (scope.get(h_rx), scope.get(h_s));
                let res = regexp_exec_step(scope.vm(), rx_v, sv)?;
                if res.is_null() {
                    return Ok(if n == 0 {
                        Value::NULL
                    } else {
                        scope.get(h_arr)
                    });
                }
                let m0 = get_prop_result(scope.vm(), res, a_0, None)?;
                let m_str = crate::coerce::to_string_val(scope.vm(), m0)?;
                let mp = scope
                    .vm()
                    .alloc_str(&m_str)
                    .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
                let ap = scope.get_ptr(h_arr);
                array_push(scope.vm(), ap, Value::from_string(mp))
                    .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
                if m_str.is_empty() {
                    let rx_v = scope.get(h_rx);
                    let li_v = get_prop_result(scope.vm(), rx_v, a_li, None)?;
                    let li_n = crate::coerce::to_number(scope.vm(), li_v)?;
                    let cur = if li_n.is_nan() || li_n <= 0.0 {
                        0u64
                    } else if li_n.is_infinite() {
                        crate::array_generic::MAX_SAFE_INT
                    } else {
                        (li_n.trunc() as u64).min(crate::array_generic::MAX_SAFE_INT)
                    };
                    let next_i = if cur <= usize::MAX as u64 {
                        advance_string_index(&s_rust, cur as usize, full_unicode) as f64
                    } else {
                        (cur + 1) as f64
                    };
                    let rx_v = scope.get(h_rx);
                    put_prop_with_ic(scope.vm(), rx_v, a_li, Value::from_f64(next_i), None)?;
                }
                n += 1;
            }
        }
        RE_SYM_SEARCH => {
            if !this_val.is_object() {
                return Err(
                    vm.make_type_error("RegExp.prototype[Symbol.search] called on non-object")
                );
            }
            let mut scope = vm.root_scope();
            let h_rx = scope.root(this_val);
            let s_rust = crate::coerce::to_string_val(scope.vm(), arg0)?;
            let sp = scope
                .vm()
                .alloc_str(&s_rust)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            let h_s = scope.root(Value::from_string(sp));
            let a_li = scope.vm().roots.atoms.intern("lastIndex");
            let rx_v = scope.get(h_rx);
            let prev_li = get_prop_result(scope.vm(), rx_v, a_li, None)?;
            let h_prev = scope.root(prev_li);
            if !same_value(scope.vm_ref(), prev_li, Value::from_f64(0.0)) {
                let rx_v = scope.get(h_rx);
                put_prop_with_ic(scope.vm(), rx_v, a_li, Value::from_f64(0.0), None)?;
            }
            let (rx_v, sv) = (scope.get(h_rx), scope.get(h_s));
            let res = regexp_exec_step(scope.vm(), rx_v, sv)?;
            let h_res = scope.root(res);
            let rx_v = scope.get(h_rx);
            let cur_li = get_prop_result(scope.vm(), rx_v, a_li, None)?;
            let prev_v = scope.get(h_prev);
            if !same_value(scope.vm_ref(), cur_li, prev_v) {
                let rx_v = scope.get(h_rx);
                put_prop_with_ic(scope.vm(), rx_v, a_li, prev_v, None)?;
            }
            let res_v = scope.get(h_res);
            if res_v.is_null() {
                return Ok(Value::from_f64(-1.0));
            }
            let a_index = scope.vm().roots.atoms.intern("index");
            get_prop_result(scope.vm(), res_v, a_index, None)
        }
        RE_SYM_MATCH_ALL => {
            if !this_val.is_object() {
                return Err(
                    vm.make_type_error("RegExp.prototype[Symbol.matchAll] called on non-object")
                );
            }
            let mut scope = vm.root_scope();
            let h_rx = scope.root(this_val);
            let s_rust = crate::coerce::to_string_val(scope.vm(), arg0)?;
            let sp = scope
                .vm()
                .alloc_str(&s_rust)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            let h_s = scope.root(Value::from_string(sp));
            let a_ctor = scope.vm().roots.atoms.intern("constructor");
            let rx_v = scope.get(h_rx);
            let ctor_v = get_prop_result(scope.vm(), rx_v, a_ctor, None)?;
            let species_ctor = if ctor_v.is_undefined() {
                Value::from_object(scope.vm_ref().roots.intrinsics.regexp_ctor)
            } else if !ctor_v.is_object() {
                return Err(scope.vm().make_type_error(
                    "RegExp.prototype[Symbol.matchAll]: constructor is not an object",
                ));
            } else {
                let sym_sp = symbol_to_prop_key(crate::collections::SYM_SPECIES);
                let a_sp = scope.vm().roots.atoms.intern(&sym_sp);
                let sp_v = get_prop_result(scope.vm(), ctor_v, a_sp, None)?;
                if sp_v.is_undefined() || sp_v.is_null() {
                    Value::from_object(scope.vm_ref().roots.intrinsics.regexp_ctor)
                } else {
                    sp_v
                }
            };
            let h_c = scope.root(species_ctor);
            let a_flags = scope.vm().roots.atoms.intern("flags");
            let rx_v = scope.get(h_rx);
            let flags_v = get_prop_result(scope.vm(), rx_v, a_flags, None)?;
            let flags_s = crate::coerce::to_string_val(scope.vm(), flags_v)?;
            let fp = scope
                .vm()
                .alloc_str(&flags_s)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            let h_f = scope.root(Value::from_string(fp));
            let (cv, rx_v, fv) = (scope.get(h_c), scope.get(h_rx), scope.get(h_f));
            let matcher = crate::func_meta::construct_value(scope.vm(), cv, cv, &[rx_v, fv])?;
            let h_m = scope.root(matcher);
            let a_li = scope.vm().roots.atoms.intern("lastIndex");
            let rx_v = scope.get(h_rx);
            let li_v = get_prop_result(scope.vm(), rx_v, a_li, None)?;
            let li_n = crate::coerce::to_number(scope.vm(), li_v)?;
            let li = if li_n.is_nan() || li_n <= 0.0 {
                0.0
            } else if li_n.is_infinite() {
                9_007_199_254_740_991.0
            } else {
                li_n.trunc().min(9_007_199_254_740_991.0)
            };
            let mv = scope.get(h_m);
            put_prop_with_ic(scope.vm(), mv, a_li, Value::from_f64(li), None)?;
            let global = flags_s.contains('g');
            let full_unicode = flags_s.contains('u') || flags_s.contains('v');
            let (mv, sv) = (scope.get(h_m), scope.get(h_s));
            make_regexp_match_all_iter(scope.vm(), mv, sv, global, full_unicode)
        }
        RE_MATCH_ALL_NEXT => {
            if !this_val.is_object() {
                return Err(
                    vm.make_type_error("RegExp String Iterator.prototype.next requires an object")
                );
            }
            let mut scope = vm.root_scope();
            let h_it = scope.root(this_val);
            let (a_m, a_s, a_g, a_u, a_done) = {
                let a = &mut scope.vm().roots.atoms;
                (
                    a.intern("\0#ma_m"),
                    a.intern("\0#ma_s"),
                    a.intern("\0#ma_g"),
                    a.intern("\0#ma_u"),
                    a.intern("\0#ma_d"),
                )
            };
            let it_v = scope.get(h_it);
            let Some(done_v) = crate::gen_proto::get_own_hidden(scope.vm_ref(), it_v, a_done)
            else {
                return Err(scope.vm().make_type_error(
                    "Method %RegExpStringIteratorPrototype%.next called on incompatible receiver",
                ));
            };
            if done_v == Value::TRUE {
                return make_iter_result(scope.vm(), Value::UNDEFINED, true);
            }
            let it_v = scope.get(h_it);
            let m_v = crate::object::get_prop_by_atom(scope.vm(), it_v, a_m);
            let s_v = crate::object::get_prop_by_atom(scope.vm(), it_v, a_s);
            let global = crate::object::get_prop_by_atom(scope.vm(), it_v, a_g) == Value::TRUE;
            let full_u = crate::object::get_prop_by_atom(scope.vm(), it_v, a_u) == Value::TRUE;
            let h_m = scope.root(m_v);
            let h_s = scope.root(s_v);
            let res = regexp_exec_step(scope.vm(), m_v, s_v)?;
            if res.is_null() {
                let it_p = scope.get_ptr(h_it);
                let _ =
                    crate::object::put_own_prop_unchecked(scope.vm(), it_p, a_done, Value::TRUE);
                return make_iter_result(scope.vm(), Value::UNDEFINED, true);
            }
            let h_res = scope.root(res);
            if !global {
                let it_p = scope.get_ptr(h_it);
                let _ =
                    crate::object::put_own_prop_unchecked(scope.vm(), it_p, a_done, Value::TRUE);
                let rv = scope.get(h_res);
                return make_iter_result(scope.vm(), rv, false);
            }
            let a_0 = scope.vm().roots.atoms.intern("0");
            let rv = scope.get(h_res);
            let m0 = get_prop_result(scope.vm(), rv, a_0, None)?;
            let m0_s = crate::coerce::to_string_val(scope.vm(), m0)?;
            if m0_s.is_empty() {
                let a_li = scope.vm().roots.atoms.intern("lastIndex");
                let mv = scope.get(h_m);
                let li_v = get_prop_result(scope.vm(), mv, a_li, None)?;
                let li_n = crate::coerce::to_number(scope.vm(), li_v)?;
                let cur = if li_n.is_nan() || li_n <= 0.0 {
                    0usize
                } else {
                    li_n.trunc() as usize
                };
                let s_rust = unsafe {
                    heap_string_to_rust(scope.vm_ref().heap.cage_base(), scope.get_ptr(h_s))
                };
                let next_i = advance_string_index(&s_rust, cur, full_u);
                let mv = scope.get(h_m);
                put_prop_with_ic(scope.vm(), mv, a_li, Value::from_f64(next_i as f64), None)?;
            }
            let rv = scope.get(h_res);
            make_iter_result(scope.vm(), rv, false)
        }
        RE_SYM_REPLACE => {
            if !this_val.is_object() {
                return Err(
                    vm.make_type_error("RegExp.prototype[Symbol.replace] called on non-object")
                );
            }
            if crate::regexp_js::is_regexp(vm, this_val)
                && arg0.is_string()
                && (arg1.is_string() || is_callable(vm, arg1))
                && crate::object::aux_props_of(vm, this_val.as_ptr().unwrap()).is_null()
                && vm.shapes.proto_epoch <= 4
            {
                let rp = vm.roots.intrinsics.regexp_proto;
                let re_proto = unsafe {
                    (*(vm.heap.ptr_to_raw(this_val.as_ptr().unwrap()) as *const RegExpCell)).proto
                };
                let a_exec = vm.roots.atoms.intern("exec");
                let exec_v = crate::object::get_prop_by_atom(vm, this_val, a_exec);
                let is_builtin_exec = re_proto == rp && exec_v.is_object() && {
                    let p = exec_v.as_ptr().unwrap();
                    let h = unsafe { *(vm.heap.ptr_to_raw(p) as *const CellHeader) };
                    h.kind() == Some(CellKind::NativeFn) && h.extra == BuiltinId::RegExpExec as u32
                };
                if is_builtin_exec {
                    return crate::regexp_js::string_replace_regexp(
                        vm, arg0, this_val, arg1, false,
                    );
                }
            }
            let mut scope = vm.root_scope();
            let h_rx = scope.root(this_val);
            let h_rep = scope.root(arg1);
            let s_rust = crate::coerce::to_string_val(scope.vm(), arg0)?;
            let sp = scope
                .vm()
                .alloc_str(&s_rust)
                .map_err(|_| scope.vm().make_range_error("oom"))?;
            let h_s = scope.root(Value::from_string(sp));
            let rep_v = scope.get(h_rep);
            let functional = is_callable(scope.vm_ref(), rep_v);
            let rep_str = if functional {
                String::new()
            } else {
                crate::coerce::to_string_val(scope.vm(), rep_v)?
            };
            let a_flags = scope.vm().roots.atoms.intern("flags");
            let rx_v = scope.get(h_rx);
            let flags_v = get_prop_result(scope.vm(), rx_v, a_flags, None)?;
            let flags_s = crate::coerce::to_string_val(scope.vm(), flags_v)?;
            let global = flags_s.contains('g');
            let full_unicode = flags_s.contains('u') || flags_s.contains('v');
            let a_li = scope.vm().roots.atoms.intern("lastIndex");
            if global {
                let rx_v = scope.get(h_rx);
                put_prop_with_ic(scope.vm(), rx_v, a_li, Value::from_f64(0.0), None)?;
            }
            let a_0 = scope.vm().roots.atoms.intern("0");
            let a_index = scope.vm().roots.atoms.intern("index");
            let a_groups = scope.vm().roots.atoms.intern("groups");
            let mut matches = Vec::new();
            loop {
                let (rx_v, sv) = (scope.get(h_rx), scope.get(h_s));
                let res = regexp_exec_step(scope.vm(), rx_v, sv)?;
                if res.is_null() {
                    break;
                }
                let h_res = scope.root(res);
                matches.push(h_res);
                if !global {
                    break;
                }
                let m0 = get_prop_result(scope.vm(), res, a_0, None)?;
                let m_str = crate::coerce::to_string_val(scope.vm(), m0)?;
                if m_str.is_empty() {
                    let rx_v = scope.get(h_rx);
                    let li_v = get_prop_result(scope.vm(), rx_v, a_li, None)?;
                    let li_n = crate::coerce::to_number(scope.vm(), li_v)?;
                    let cur = if li_n.is_nan() || li_n <= 0.0 {
                        0u64
                    } else if li_n.is_infinite() {
                        crate::array_generic::MAX_SAFE_INT
                    } else {
                        (li_n.trunc() as u64).min(crate::array_generic::MAX_SAFE_INT)
                    };
                    let next_i = if cur <= usize::MAX as u64 {
                        advance_string_index(&s_rust, cur as usize, full_unicode) as f64
                    } else {
                        (cur + 1) as f64
                    };
                    let rx_v = scope.get(h_rx);
                    put_prop_with_ic(scope.vm(), rx_v, a_li, Value::from_f64(next_i), None)?;
                }
            }
            let units: Vec<u16> = s_rust.encode_utf16().collect();
            let mut out = String::new();
            let mut next_src = 0usize;
            for h_res in matches {
                let rv = scope.get(h_res);
                let len = crate::array_generic::to_length(scope.vm(), rv)? as usize;
                let n_caps = len.saturating_sub(1);
                let rv = scope.get(h_res);
                let m0_v = get_prop_result(scope.vm(), rv, a_0, None)?;
                let matched = crate::coerce::to_string_val(scope.vm(), m0_v)?;
                let matched_len = matched.encode_utf16().count();
                let rv = scope.get(h_res);
                let pos_v = get_prop_result(scope.vm(), rv, a_index, None)?;
                let pos_f = crate::coerce::to_number(scope.vm(), pos_v)?;
                let pos = if pos_f.is_nan() || pos_f <= 0.0 {
                    0
                } else {
                    (pos_f.trunc() as usize).min(units.len())
                };
                let mut cap_hs = Vec::with_capacity(n_caps);
                let mut cap_strs: Vec<Option<String>> = Vec::with_capacity(n_caps);
                for ci in 1..=n_caps {
                    let rv = scope.get(h_res);
                    let cv = crate::array_generic::elem_get(scope.vm(), rv, ci as u64)?;
                    if cv.is_undefined() {
                        cap_hs.push(scope.root(Value::UNDEFINED));
                        cap_strs.push(None);
                    } else {
                        let cs = crate::coerce::to_string_val(scope.vm(), cv)?;
                        let csp = scope
                            .vm()
                            .alloc_str(&cs)
                            .map_err(|_| scope.vm().make_range_error("oom"))?;
                        cap_hs.push(scope.root(Value::from_string(csp)));
                        cap_strs.push(Some(cs));
                    }
                }
                let rv = scope.get(h_res);
                let named_caps = get_prop_result(scope.vm(), rv, a_groups, None)?;
                let h_nc = scope.root(named_caps);
                let repl = if functional {
                    let m_sp = scope
                        .vm()
                        .alloc_str(&matched)
                        .map_err(|_| scope.vm().make_range_error("oom"))?;
                    let mut cargs = Vec::with_capacity(cap_hs.len() + 4);
                    cargs.push(Value::from_string(m_sp));
                    for h in &cap_hs {
                        cargs.push(scope.get(*h));
                    }
                    cargs.push(Value::from_f64(pos as f64));
                    cargs.push(scope.get(h_s));
                    let ncv = scope.get(h_nc);
                    if !ncv.is_undefined() {
                        cargs.push(ncv);
                    }
                    let cb = scope.get(h_rep);
                    let r = scope.vm().call_value(cb, Value::UNDEFINED, &cargs)?;
                    crate::coerce::to_string_val(scope.vm(), r)?
                } else {
                    let ncv = scope.get(h_nc);
                    let nc_obj = if !ncv.is_undefined() {
                        if ncv.is_null() {
                            return Err(scope
                                .vm()
                                .make_type_error("Cannot convert null to object"));
                        }
                        if ncv.is_object() {
                            Some(ncv)
                        } else {
                            Some(crate::func_meta::box_primitive(scope.vm(), ncv, None)?)
                        }
                    } else {
                        None
                    };
                    apply_get_substitution(
                        scope.vm(),
                        &matched,
                        &units,
                        pos,
                        &cap_strs,
                        nc_obj,
                        &rep_str,
                    )?
                };
                if pos >= next_src {
                    out.push_str(&String::from_utf16_lossy(&units[next_src..pos]));
                    out.push_str(&repl);
                    next_src = (pos + matched_len).min(units.len());
                }
            }
            if next_src < units.len() {
                out.push_str(&String::from_utf16_lossy(&units[next_src..]));
            }
            let out_p = scope
                .vm()
                .alloc_str(&out)
                .map_err(|_| scope.vm().make_range_error("oom"))?;
            Ok(Value::from_string(out_p))
        }
        RE_SYM_SPLIT => {
            if !this_val.is_object() {
                return Err(
                    vm.make_type_error("RegExp.prototype[Symbol.split] called on non-object")
                );
            }
            if crate::regexp_js::is_regexp(vm, this_val)
                && arg0.is_string()
                && (arg1.is_undefined() || arg1.is_number())
                && crate::object::aux_props_of(vm, this_val.as_ptr().unwrap()).is_null()
                && vm.shapes.proto_epoch <= 4
            {
                let rp = vm.roots.intrinsics.regexp_proto;
                let re_proto = unsafe {
                    (*(vm.heap.ptr_to_raw(this_val.as_ptr().unwrap()) as *const RegExpCell)).proto
                };
                if re_proto == rp {
                    return crate::regexp_js::string_split_regexp(vm, arg0, this_val, arg1);
                }
            }
            let mut scope = vm.root_scope();
            let h_rx = scope.root(this_val);
            let h_lim = scope.root(arg1);
            let s_rust = crate::coerce::to_string_val(scope.vm(), arg0)?;
            let sp = scope
                .vm()
                .alloc_str(&s_rust)
                .map_err(|_| scope.vm().make_range_error("oom"))?;
            let h_s = scope.root(Value::from_string(sp));
            // SpeciesConstructor(rx, %RegExp%)
            let a_ctor = scope.vm().roots.atoms.intern("constructor");
            let rx_v = scope.get(h_rx);
            let ctor_v = get_prop_result(scope.vm(), rx_v, a_ctor, None)?;
            let species_ctor = if ctor_v.is_undefined() {
                Value::from_object(scope.vm_ref().roots.intrinsics.regexp_ctor)
            } else if !ctor_v.is_object() {
                return Err(scope
                    .vm()
                    .make_type_error("RegExp constructor is not an object"));
            } else {
                let a_sp = scope
                    .vm()
                    .roots
                    .atoms
                    .intern(&symbol_to_prop_key(crate::collections::SYM_SPECIES));
                let sp_v = get_prop_result(scope.vm(), ctor_v, a_sp, None)?;
                if sp_v.is_undefined() || sp_v.is_null() {
                    Value::from_object(scope.vm_ref().roots.intrinsics.regexp_ctor)
                } else if crate::func_meta::is_constructor_value(scope.vm_ref(), sp_v) {
                    sp_v
                } else {
                    return Err(scope.vm().make_type_error("Species is not a constructor"));
                }
            };
            let h_sc = scope.root(species_ctor);
            let a_flags = scope.vm().roots.atoms.intern("flags");
            let rx_v = scope.get(h_rx);
            let flags_v = get_prop_result(scope.vm(), rx_v, a_flags, None)?;
            let flags_s = crate::coerce::to_string_val(scope.vm(), flags_v)?;
            let unicode = flags_s.contains('u') || flags_s.contains('v');
            let new_flags = if flags_s.contains('y') {
                flags_s
            } else {
                format!("{flags_s}y")
            };
            let nf_p = scope
                .vm()
                .alloc_str(&new_flags)
                .map_err(|_| scope.vm().make_range_error("oom"))?;
            let h_nf = scope.root(Value::from_string(nf_p));
            let (sc_v, rx_v, nf_v) = (scope.get(h_sc), scope.get(h_rx), scope.get(h_nf));
            let splitter =
                crate::func_meta::construct_value(scope.vm(), sc_v, sc_v, &[rx_v, nf_v])?;
            let h_spl = scope.root(splitter);
            let lim_v = scope.get(h_lim);
            let lim: u32 = if lim_v.is_undefined() {
                u32::MAX
            } else {
                let n = crate::coerce::to_number(scope.vm(), lim_v)?;
                crate::object::to_int32(n) as u32
            };
            let arr = alloc_array(scope.vm(), 4, ElementsKind::PackedValues)
                .map_err(|_| scope.vm().make_range_error("oom"))?;
            let h_arr = scope.root(Value::from_object(arr));
            if lim == 0 {
                return Ok(scope.get(h_arr));
            }
            let units: Vec<u16> = s_rust.encode_utf16().collect();
            let size = units.len();
            if size == 0 {
                let (spl, sv) = (scope.get(h_spl), scope.get(h_s));
                let z = regexp_exec_step(scope.vm(), spl, sv)?;
                if z.is_null() {
                    let ep = scope
                        .vm()
                        .get_empty_str()
                        .map_err(|_| scope.vm().make_range_error("oom"))?;
                    let ap = scope.get_ptr(h_arr);
                    array_push(scope.vm(), ap, Value::from_string(ep))
                        .map_err(|_| scope.vm().make_range_error("oom"))?;
                }
                return Ok(scope.get(h_arr));
            }
            let a_li = scope.vm().roots.atoms.intern("lastIndex");
            let mut p = 0usize;
            let mut q = 0usize;
            let mut len_a = 0u32;
            while q < size {
                let spl = scope.get(h_spl);
                put_prop_with_ic(scope.vm(), spl, a_li, Value::from_f64(q as f64), None)?;
                let (spl, sv) = (scope.get(h_spl), scope.get(h_s));
                let z = regexp_exec_step(scope.vm(), spl, sv)?;
                if z.is_null() {
                    q = advance_string_index(&s_rust, q, unicode);
                    continue;
                }
                let h_z = scope.root(z);
                let spl = scope.get(h_spl);
                let e_v = get_prop_result(scope.vm(), spl, a_li, None)?;
                let e_f = crate::coerce::to_number(scope.vm(), e_v)?;
                let e = if e_f.is_nan() || e_f <= 0.0 {
                    0
                } else {
                    (e_f.trunc() as usize).min(size)
                };
                if e == p {
                    q = advance_string_index(&s_rust, q, unicode);
                    continue;
                }
                let seg = String::from_utf16_lossy(&units[p..q]);
                let seg_p = scope
                    .vm()
                    .alloc_str(&seg)
                    .map_err(|_| scope.vm().make_range_error("oom"))?;
                let ap = scope.get_ptr(h_arr);
                array_push(scope.vm(), ap, Value::from_string(seg_p))
                    .map_err(|_| scope.vm().make_range_error("oom"))?;
                len_a += 1;
                if len_a == lim {
                    return Ok(scope.get(h_arr));
                }
                p = e;
                let zv = scope.get(h_z);
                let cap_len = crate::array_generic::to_length(scope.vm(), zv)? as usize;
                for ci in 1..cap_len {
                    let zv = scope.get(h_z);
                    let cv = crate::array_generic::elem_get(scope.vm(), zv, ci as u64)?;
                    let ap = scope.get_ptr(h_arr);
                    array_push(scope.vm(), ap, cv)
                        .map_err(|_| scope.vm().make_range_error("oom"))?;
                    len_a += 1;
                    if len_a == lim {
                        return Ok(scope.get(h_arr));
                    }
                }
                q = p;
            }
            let tail = String::from_utf16_lossy(&units[p..size]);
            let tail_p = scope
                .vm()
                .alloc_str(&tail)
                .map_err(|_| scope.vm().make_range_error("oom"))?;
            let ap = scope.get_ptr(h_arr);
            array_push(scope.vm(), ap, Value::from_string(tail_p))
                .map_err(|_| scope.vm().make_range_error("oom"))?;
            Ok(scope.get(h_arr))
        }
        _ => Ok(Value::UNDEFINED),
    }
}

fn make_iter_result(vm: &mut Vm, val: Value, done: bool) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_v = scope.root(val);
    let op = scope.vm_ref().roots.intrinsics.object_proto;
    let obj = crate::object::alloc_object_with_proto(scope.vm(), op, 2)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_o = scope.root(Value::from_object(obj));
    let a_val = scope.vm().roots.atoms.intern("value");
    let a_done = scope.vm().roots.atoms.intern("done");
    let (op, vv) = (scope.get_ptr(h_o), scope.get(h_v));
    let _ = crate::object::put_own_prop_unchecked(scope.vm(), op, a_val, vv);
    let op = scope.get_ptr(h_o);
    let _ = crate::object::put_own_prop_unchecked(scope.vm(), op, a_done, Value::from_bool(done));
    Ok(scope.get(h_o))
}

fn get_regexp_str_iter_proto(vm: &mut Vm) -> Result<HeapPtr32, Value> {
    let a_key = vm.roots.atoms.intern("\0#re_str_iter_proto");
    let g = Value::from_object(vm.roots.intrinsics.global_obj);
    if let Some(v) = crate::gen_proto::get_own_hidden(vm, g, a_key)
        && let Some(p) = v.as_ptr().filter(|_| v.is_object())
    {
        return Ok(p);
    }
    let mut scope = vm.root_scope();
    let iter_proto = crate::iterator_helpers::get_iterator_proto(scope.vm());
    let proto = crate::object::alloc_object_with_proto(scope.vm(), iter_proto, 4)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_proto = scope.root(Value::from_object(proto));
    let next_fn = alloc_native_fn(
        scope.vm(),
        BuiltinId::RegExpProtoOp as u32,
        "next",
        RE_MATCH_ALL_NEXT,
    )
    .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_next = scope.root(Value::from_object(next_fn));
    let a_next = scope.vm().roots.atoms.intern("next");
    let pp = scope.get_ptr(h_proto);
    let nv = scope.get(h_next);
    put_own_prop_with_attrs(
        scope.vm(),
        pp,
        a_next,
        nv,
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )
    .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let tag_s = scope
        .vm()
        .alloc_str("RegExp String Iterator")
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_tag = scope.root(Value::from_string(tag_s));
    let a_tag = scope
        .vm()
        .roots
        .atoms
        .intern(&symbol_to_prop_key(SYM_TO_STRING_TAG));
    let pp = scope.get_ptr(h_proto);
    let tv = scope.get(h_tag);
    put_own_prop_with_attrs(scope.vm(), pp, a_tag, tv, PROP_CONFIGURABLE)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let gp = scope.vm_ref().roots.intrinsics.global_obj;
    let pv = scope.get(h_proto);
    let _ = crate::object::put_own_prop_unchecked(scope.vm(), gp, a_key, pv);
    Ok(scope.get_ptr(h_proto))
}

fn make_regexp_match_all_iter(
    vm: &mut Vm,
    matcher: Value,
    s_val: Value,
    global: bool,
    full_unicode: bool,
) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_m = scope.root(matcher);
    let h_s = scope.root(s_val);
    let proto = get_regexp_str_iter_proto(scope.vm())?;
    let obj = crate::object::alloc_object_with_proto(scope.vm(), proto, 6)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_o = scope.root(Value::from_object(obj));
    let (a_m, a_s, a_g, a_u, a_done) = {
        let a = &mut scope.vm().roots.atoms;
        (
            a.intern("\0#ma_m"),
            a.intern("\0#ma_s"),
            a.intern("\0#ma_g"),
            a.intern("\0#ma_u"),
            a.intern("\0#ma_d"),
        )
    };
    let (op, mv) = (scope.get_ptr(h_o), scope.get(h_m));
    let _ = crate::object::put_own_prop_unchecked(scope.vm(), op, a_m, mv);
    let (op, sv) = (scope.get_ptr(h_o), scope.get(h_s));
    let _ = crate::object::put_own_prop_unchecked(scope.vm(), op, a_s, sv);
    let op = scope.get_ptr(h_o);
    let _ = crate::object::put_own_prop_unchecked(scope.vm(), op, a_g, Value::from_bool(global));
    let op = scope.get_ptr(h_o);
    let _ =
        crate::object::put_own_prop_unchecked(scope.vm(), op, a_u, Value::from_bool(full_unicode));
    let op = scope.get_ptr(h_o);
    let _ = crate::object::put_own_prop_unchecked(scope.vm(), op, a_done, Value::FALSE);
    Ok(scope.get(h_o))
}

/// Full ES2024 `RegExp(pattern, flags)` slow path (`IsRegExp`, identity when called without `new`, `ToString`).
pub fn builtin_regexp_ctor_slow(vm: &mut Vm, p: Value, f: Value) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_p = scope.root(p);
    let h_f = scope.root(f);
    let pv = scope.get(h_p);
    let is_re_like = if pv.is_object() {
        let sym_m = symbol_to_prop_key(SYM_MATCH);
        let a_m = scope.vm().roots.atoms.intern(&sym_m);
        let mv = get_prop_result(scope.vm(), pv, a_m, None)?;
        if !mv.is_undefined() {
            unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), mv) }
        } else {
            crate::regexp_js::is_regexp(scope.vm_ref(), scope.get(h_p))
        }
    } else {
        false
    };
    let cur_fp = scope.vm_ref().state.fp as usize;
    let nt = scope
        .vm_ref()
        .construct_targets
        .last()
        .and_then(|&(fp, root_idx)| (fp == cur_fp).then(|| scope.vm_ref().root_at(root_idx)));
    let re_ctor = Value::from_object(scope.vm_ref().roots.intrinsics.regexp_ctor);
    if nt.is_none() && is_re_like && scope.get(h_f).is_undefined() {
        let a_ctor = scope.vm().roots.atoms.intern("constructor");
        let pv = scope.get(h_p);
        let p_ctor = get_prop_result(scope.vm(), pv, a_ctor, None)?;
        if p_ctor == re_ctor {
            return Ok(scope.get(h_p));
        }
    }
    let pv = scope.get(h_p);
    let (source, flags_str) = if crate::regexp_js::is_regexp(scope.vm_ref(), pv) {
        let ptr = pv.as_ptr().unwrap();
        let (src_ptr, flags) = unsafe {
            let c = &*(scope.vm_ref().heap.ptr_to_raw(ptr) as *const RegExpCell);
            (c.source, c.flags)
        };
        let s = unsafe { heap_string_to_rust(scope.vm_ref().heap.cage_base(), src_ptr) };
        let fv = scope.get(h_f);
        let fl = if fv.is_undefined() {
            crate::regexp::flags_to_string(flags)
        } else {
            crate::coerce::to_string_val(scope.vm(), fv)?
        };
        (s, fl)
    } else if is_re_like {
        let a_src = scope.vm().roots.atoms.intern("source");
        let sv = get_prop_result(scope.vm(), pv, a_src, None)?;
        let s = if sv.is_undefined() {
            String::new()
        } else {
            crate::coerce::to_string_val(scope.vm(), sv)?
        };
        let fv = scope.get(h_f);
        let fl = if fv.is_undefined() {
            let a_fl = scope.vm().roots.atoms.intern("flags");
            let pv = scope.get(h_p);
            let pfv = get_prop_result(scope.vm(), pv, a_fl, None)?;
            if pfv.is_undefined() {
                String::new()
            } else {
                crate::coerce::to_string_val(scope.vm(), pfv)?
            }
        } else {
            crate::coerce::to_string_val(scope.vm(), fv)?
        };
        (s, fl)
    } else {
        let s = if pv.is_undefined() {
            String::new()
        } else {
            crate::coerce::to_string_val(scope.vm(), pv)?
        };
        let fv = scope.get(h_f);
        let fl = if fv.is_undefined() {
            String::new()
        } else {
            crate::coerce::to_string_val(scope.vm(), fv)?
        };
        (s, fl)
    };
    crate::regexp_js::alloc_regexp(scope.vm(), &source, &flags_str)
}

#[inline]
fn push_ascii_as_utf16_le(out: &mut Vec<u8>, bytes: &[u8]) {
    let base = out.len();
    out.reserve(bytes.len() * 2);
    unsafe {
        let dst = out.as_mut_ptr().add(base);
        for (k, &b) in bytes.iter().enumerate() {
            *dst.add(k * 2) = b;
            *dst.add(k * 2 + 1) = 0;
        }
        out.set_len(base + bytes.len() * 2);
    }
}

pub(crate) fn expand_replacement_utf16_flat(
    template: &[u8],
    full_le: &[u8],
    compiled: &crate::regexp::CompiledRegExp,
    flat: &crate::regexp_exec::FlatMatches,
    mi: usize,
    out: &mut Vec<u8>,
) {
    let (ms, me) = flat.match_span(mi);
    let ncaps = flat.num_captures;
    let mut i = 0;
    while i < template.len() {
        if template[i] != b'$' || i + 1 >= template.len() {
            let start = i;
            i += 1;
            while i < template.len() && template[i] != b'$' {
                i += 1;
            }
            push_ascii_as_utf16_le(out, &template[start..i]);
            continue;
        }
        match template[i + 1] {
            b'$' => {
                out.extend_from_slice(&[b'$', 0]);
                i += 2;
            }
            b'&' => {
                out.extend_from_slice(&full_le[ms * 2..me * 2]);
                i += 2;
            }
            b'`' => {
                out.extend_from_slice(&full_le[..ms * 2]);
                i += 2;
            }
            b'\'' => {
                out.extend_from_slice(&full_le[me * 2..]);
                i += 2;
            }
            b'<' => {
                if !compiled.named_groups.is_empty()
                    && let Some(rel) = template[i + 2..].iter().position(|&b| b == b'>')
                {
                    if let Ok(gname) = core::str::from_utf8(&template[i + 2..i + 2 + rel])
                        && let Some(&(_, gidx)) =
                            compiled.named_groups.iter().find(|(n, _)| n == gname)
                        && let Some((s, e)) = flat.capture(mi, gidx)
                    {
                        out.extend_from_slice(&full_le[s * 2..e * 2]);
                    }
                    i += 2 + rel + 1;
                } else {
                    out.extend_from_slice(&[b'$', 0]);
                    i += 1;
                }
            }
            b'0'..=b'9' => {
                let d1 = (template[i + 1] - b'0') as usize;
                let (idx, adv) = if i + 2 < template.len() && template[i + 2].is_ascii_digit() {
                    let d2 = d1 * 10 + (template[i + 2] - b'0') as usize;
                    if d2 >= 1 && d2 < ncaps {
                        (d2, 3)
                    } else if d1 >= 1 && d1 < ncaps {
                        (d1, 2)
                    } else {
                        (0, 2)
                    }
                } else if d1 >= 1 && d1 < ncaps {
                    (d1, 2)
                } else {
                    (0, 2)
                };
                if idx > 0 {
                    if let Some((s, e)) = flat.capture(mi, idx) {
                        out.extend_from_slice(&full_le[s * 2..e * 2]);
                    }
                } else {
                    push_ascii_as_utf16_le(out, &template[i..i + adv]);
                }
                i += adv;
            }
            _ => {
                out.extend_from_slice(&[b'$', 0]);
                i += 1;
            }
        }
    }
}
