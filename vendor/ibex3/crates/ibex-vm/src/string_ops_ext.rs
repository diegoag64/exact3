/// Direct heap-to-heap string concatenation for any combination of 1-byte and 2-byte strings
/// (zero intermediate Rust `String` / UTF-8 roundtrip!).
pub fn string_concat_values(vm: &mut Vm, a: Value, b: Value) -> Result<Value, OutOfMemory> {
    let base = vm.heap.cage_base();
    let (_, tb_a, len_a, _) = unsafe { string_parts(base, a.as_ptr().unwrap()) };
    let (_, tb_b, len_b, _) = unsafe { string_parts(base, b.as_ptr().unwrap()) };
    if len_a == 0 {
        return Ok(b);
    }
    if len_b == 0 {
        return Ok(a);
    }
    let total_units = (len_a as usize).saturating_add(len_b as usize);
    let out_two_byte = tb_a || tb_b;
    let total_bytes = if out_two_byte {
        total_units.saturating_mul(2)
    } else {
        total_units
    };

    let saved = vm.push_root(a);
    vm.push_root(b);
    if total_bytes <= LARGE_PAYLOAD_THRESHOLD.saturating_sub(32) {
        let dst_ptr = match vm.alloc_gc(string_inline_size(total_bytes)) {
            Ok(p) => p,
            Err(e) => {
                vm.pop_roots(saved);
                return Err(e);
            }
        };
        let a_ptr = vm.root_at(saved).as_ptr().unwrap();
        let b_ptr = vm.root_at(saved + 1).as_ptr().unwrap();
        vm.pop_roots(saved);
        let base = vm.heap.cage_base();
        let (ra, tb_a, _, _) = unsafe { string_parts(base, a_ptr) };
        let (rb, tb_b, _, _) = unsafe { string_parts(base, b_ptr) };
        unsafe {
            let dst_raw = vm.heap.ptr_to_raw(dst_ptr);
            let cell = dst_raw as *mut StringInlineCell;
            (*cell).header = CellHeader::new(
                CellKind::StringInline,
                if out_two_byte { FLAG_TWO_BYTE } else { 0 },
                0,
                total_units as u32,
            );
            (*cell).hash = 0;
            (*cell).byte_len = total_bytes as u32;
            let out = dst_raw.add(core::mem::size_of::<StringInlineCell>());
            write_concat_bytes(out, ra, tb_a, rb, tb_b, out_two_byte);
        }
        return Ok(Value::from_string(dst_ptr));
    }

    let mut owned = vec![0u8; total_bytes];
    {
        let a_ptr = vm.root_at(saved).as_ptr().unwrap();
        let b_ptr = vm.root_at(saved + 1).as_ptr().unwrap();
        let base = vm.heap.cage_base();
        let (ra, tb_a, _, _) = unsafe { string_parts(base, a_ptr) };
        let (rb, tb_b, _, _) = unsafe { string_parts(base, b_ptr) };
        unsafe {
            write_concat_bytes(owned.as_mut_ptr(), ra, tb_a, rb, tb_b, out_two_byte);
        }
    }
    vm.pop_roots(saved);
    let (ext_id, data_ptr) = vm.alloc_external_gc(owned.into_boxed_slice())?;
    let ptr = vm.alloc_gc(core::mem::size_of::<StringExternalCell>())?;
    unsafe {
        let cell = vm.heap.ptr_to_raw(ptr) as *mut StringExternalCell;
        let flags = if out_two_byte {
            FLAG_TWO_BYTE | FLAG_EXTERNAL
        } else {
            FLAG_EXTERNAL
        };
        (*cell).header = CellHeader::new(CellKind::StringExternal, flags, 0, total_units as u32);
        (*cell).hash = 0;
        (*cell).ext_id = ext_id;
        (*cell).data_ptr = data_ptr;
        (*cell).byte_len = total_bytes as u32;
        (*cell).pad = 0;
    }
    Ok(Value::from_string(ptr))
}

#[inline]
unsafe fn write_concat_bytes(
    out: *mut u8,
    ra: &[u8],
    tb_a: bool,
    rb: &[u8],
    tb_b: bool,
    out_two_byte: bool,
) {
    if !out_two_byte {
        unsafe {
            core::ptr::copy_nonoverlapping(ra.as_ptr(), out, ra.len());
            core::ptr::copy_nonoverlapping(rb.as_ptr(), out.add(ra.len()), rb.len());
        }
        return;
    }
    let off_b = if tb_a {
        unsafe {
            core::ptr::copy_nonoverlapping(ra.as_ptr(), out, ra.len());
        }
        ra.len()
    } else {
        for (i, &b) in ra.iter().enumerate() {
            unsafe {
                *out.add(i * 2) = b;
                *out.add(i * 2 + 1) = 0;
            }
        }
        ra.len() * 2
    };
    let out_b = unsafe { out.add(off_b) };
    if tb_b {
        unsafe {
            core::ptr::copy_nonoverlapping(rb.as_ptr(), out_b, rb.len());
        }
    } else {
        for (i, &b) in rb.iter().enumerate() {
            unsafe {
                *out_b.add(i * 2) = b;
                *out_b.add(i * 2 + 1) = 0;
            }
        }
    }
}

/// ES2024 §7.2.8 `IsRegExp(argument)`.
pub(crate) fn is_regexp_es(vm: &mut Vm, arg: Value) -> Result<bool, Value> {
    if !arg.is_object() {
        return Ok(false);
    }
    let mut scope = vm.root_scope();
    let h_arg = scope.root(arg);
    let k = crate::collections::symbol_to_prop_key(crate::collections::SYM_MATCH);
    let a = scope.vm().roots.atoms.intern(&k);
    let m = crate::object::get_prop_result(scope.vm(), arg, a, None)?;
    if !m.is_undefined() {
        return Ok(unsafe { crate::string::value_to_bool(scope.vm_ref().heap.cage_base(), m) });
    }
    let av = scope.get(h_arg);
    Ok(crate::regexp_js::is_regexp(scope.vm_ref(), av))
}

/// ES2024 §7.3.10 `GetMethod(V, P)` for well-known symbol.
pub(crate) fn get_symbol_method(
    vm: &mut Vm,
    v: Value,
    sym: ibex_value::SymbolId,
) -> Result<Option<Value>, Value> {
    if v.is_null() || v.is_undefined() {
        return Ok(None);
    }
    let k = crate::collections::symbol_to_prop_key(sym);
    let a = vm.roots.atoms.intern(&k);
    let f = crate::object::get_prop_result(vm, v, a, None)?;
    if f.is_undefined() || f.is_null() {
        return Ok(None);
    }
    if !crate::proxy::is_callable(vm, f) {
        return Err(vm.make_type_error("Symbol property is not a function"));
    }
    Ok(Some(f))
}

/// ES2024 `GetSubstitution(matched, str, pos_u16, replacementTemplate)` for string `replaceAll`.
fn get_substitution_simple(matched: &[u16], full: &[u16], pos: usize, tmpl: &[u16]) -> Vec<u16> {
    let mut out = Vec::with_capacity(tmpl.len());
    let mut i = 0;
    while i < tmpl.len() {
        if tmpl[i] == b'$' as u16 && i + 1 < tmpl.len() {
            match tmpl[i + 1] as u32 {
                0x24 => {
                    out.push(b'$' as u16);
                    i += 2;
                }
                0x26 => {
                    out.extend_from_slice(matched);
                    i += 2;
                }
                0x60 => {
                    out.extend_from_slice(&full[..pos]);
                    i += 2;
                }
                0x27 => {
                    let after = (pos + matched.len()).min(full.len());
                    out.extend_from_slice(&full[after..]);
                    i += 2;
                }
                _ => {
                    out.push(tmpl[i]);
                    i += 1;
                }
            }
        } else {
            out.push(tmpl[i]);
            i += 1;
        }
    }
    out
}

/// ES2024 `String.prototype.replaceAll(searchValue, replaceValue)`.
pub fn builtin_string_replace_all(
    vm: &mut Vm,
    this: Value,
    args: &[Value],
) -> Result<Value, Value> {
    if this.is_null() || this.is_undefined() {
        return Err(vm.make_type_error("String.prototype.replaceAll called on null or undefined"));
    }
    let search = args.first().copied().unwrap_or(Value::UNDEFINED);
    let repl = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let mut scope = vm.root_scope();
    let h_this = scope.root(this);
    let h_s = scope.root(search);
    let h_r = scope.root(repl);

    if search.is_object() {
        let sv = scope.get(h_s);
        if is_regexp_es(scope.vm(), sv)? {
            let sv = scope.get(h_s);
            let a_flags = scope.vm().roots.atoms.intern("flags");
            let flags_v = crate::object::get_prop_result(scope.vm(), sv, a_flags, None)?;
            if flags_v.is_null() || flags_v.is_undefined() {
                return Err(scope
                    .vm()
                    .make_type_error("String.prototype.replaceAll called with non-global RegExp"));
            }
            let flags_s = crate::coerce::to_string_val(scope.vm(), flags_v)?;
            if !flags_s.contains('g') {
                return Err(scope
                    .vm()
                    .make_type_error("String.prototype.replaceAll called with non-global RegExp"));
            }
        }
        let sv = scope.get(h_s);
        if let Some(replacer) = get_symbol_method(scope.vm(), sv, crate::collections::SYM_REPLACE)?
        {
            let sv = scope.get(h_s);
            let tv = scope.get(h_this);
            let rv = scope.get(h_r);
            return scope.vm().call_value(replacer, sv, &[tv, rv]);
        }
    }

    let tv = scope.get(h_this);
    let s_str = crate::coerce::to_string_val(scope.vm(), tv)?;
    let s_val = scope
        .vm()
        .alloc_str(&s_str)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_sval = scope.root(Value::from_string(s_val));
    let sv = scope.get(h_s);
    let pat_str = crate::coerce::to_string_val(scope.vm(), sv)?;
    let rv = scope.get(h_r);
    let is_fn = crate::proxy::is_callable(scope.vm_ref(), rv);
    let repl_u16: Vec<u16> = if is_fn {
        Vec::new()
    } else {
        crate::coerce::to_string_val(scope.vm(), rv)?
            .encode_utf16()
            .collect()
    };

    let s_u16: Vec<u16> = s_str.encode_utf16().collect();
    let pat_u16: Vec<u16> = pat_str.encode_utf16().collect();
    let s_len = s_u16.len();
    let pat_len = pat_u16.len();

    let mut positions: Vec<usize> = Vec::new();
    if pat_len == 0 {
        for p in 0..=s_len {
            positions.push(p);
        }
    } else {
        let mut cur = 0usize;
        while cur + pat_len <= s_len {
            if s_u16[cur..cur + pat_len] == pat_u16[..] {
                positions.push(cur);
                cur += pat_len;
            } else {
                cur += 1;
            }
        }
    }

    let pat_val = scope
        .vm()
        .alloc_str(&pat_str)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_pval = scope.root(Value::from_string(pat_val));

    let mut out_u16: Vec<u16> = Vec::with_capacity(s_len);
    let mut end_of_last = 0usize;
    for pos in positions {
        out_u16.extend_from_slice(&s_u16[end_of_last..pos]);
        if is_fn {
            let fn_v = scope.get(h_r);
            let pv = scope.get(h_pval);
            let sv_full = scope.get(h_sval);
            let r = scope.vm().call_value(
                fn_v,
                Value::UNDEFINED,
                &[pv, Value::from_f64(pos as f64), sv_full],
            )?;
            let rs = crate::coerce::to_string_val(scope.vm(), r)?;
            out_u16.extend(rs.encode_utf16());
        } else {
            let sub = get_substitution_simple(&pat_u16, &s_u16, pos, &repl_u16);
            out_u16.extend_from_slice(&sub);
        }
        end_of_last = pos + pat_len;
    }
    out_u16.extend_from_slice(&s_u16[end_of_last..]);
    let out_s = String::from_utf16_lossy(&out_u16);
    let p = scope
        .vm()
        .alloc_str(&out_s)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    Ok(Value::from_string(p))
}

/// ES2024 `String.prototype.match(regexp)`.
pub fn builtin_string_match(vm: &mut Vm, this: Value, arg: Value) -> Result<Value, Value> {
    if this.is_null() || this.is_undefined() {
        return Err(vm.make_type_error("String.prototype.match called on null or undefined"));
    }
    let mut scope = vm.root_scope();
    let h_this = scope.root(this);
    let h_arg = scope.root(arg);
    if arg.is_object()
        && let Some(matcher) = get_symbol_method(scope.vm(), arg, crate::collections::SYM_MATCH)?
    {
        let av = scope.get(h_arg);
        let tv = scope.get(h_this);
        return scope.vm().call_value(matcher, av, &[tv]);
    }
    let tv = scope.get(h_this);
    let s = crate::coerce::to_string_val(scope.vm(), tv)?;
    let sp = scope
        .vm()
        .alloc_str(&s)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_sp = scope.root(Value::from_string(sp));
    let av = scope.get(h_arg);
    let re = crate::regexp_js::builtin_regexp_ctor(scope.vm(), &[av])?;
    let h_re = scope.root(re);
    let k = crate::collections::symbol_to_prop_key(crate::collections::SYM_MATCH);
    let a = scope.vm().roots.atoms.intern(&k);
    let rev = scope.get(h_re);
    let mfn = crate::object::get_prop_result(scope.vm(), rev, a, None)?;
    let rev = scope.get(h_re);
    let sv = scope.get(h_sp);
    scope.vm().call_value(mfn, rev, &[sv])
}

/// ES2024 `String.prototype.search(regexp)`.
pub fn builtin_string_search(vm: &mut Vm, this: Value, arg: Value) -> Result<Value, Value> {
    if this.is_null() || this.is_undefined() {
        return Err(vm.make_type_error("String.prototype.search called on null or undefined"));
    }
    let mut scope = vm.root_scope();
    let h_this = scope.root(this);
    let h_arg = scope.root(arg);
    if arg.is_object()
        && let Some(searcher) = get_symbol_method(scope.vm(), arg, crate::collections::SYM_SEARCH)?
    {
        let av = scope.get(h_arg);
        let tv = scope.get(h_this);
        return scope.vm().call_value(searcher, av, &[tv]);
    }
    let tv = scope.get(h_this);
    let s = crate::coerce::to_string_val(scope.vm(), tv)?;
    let sp = scope
        .vm()
        .alloc_str(&s)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_sp = scope.root(Value::from_string(sp));
    let av = scope.get(h_arg);
    let re = crate::regexp_js::builtin_regexp_ctor(scope.vm(), &[av])?;
    let h_re = scope.root(re);
    let k = crate::collections::symbol_to_prop_key(crate::collections::SYM_SEARCH);
    let a = scope.vm().roots.atoms.intern(&k);
    let rev = scope.get(h_re);
    let sfn = crate::object::get_prop_result(scope.vm(), rev, a, None)?;
    let rev = scope.get(h_re);
    let sv = scope.get(h_sp);
    scope.vm().call_value(sfn, rev, &[sv])
}

/// ES2024 `String.prototype.matchAll(regexp)`.
pub fn builtin_string_match_all(vm: &mut Vm, this: Value, arg: Value) -> Result<Value, Value> {
    if this.is_null() || this.is_undefined() {
        return Err(vm.make_type_error("String.prototype.matchAll called on null or undefined"));
    }
    let mut scope = vm.root_scope();
    let h_this = scope.root(this);
    let h_arg = scope.root(arg);
    if arg.is_object() {
        let av = scope.get(h_arg);
        if is_regexp_es(scope.vm(), av)? {
            let av = scope.get(h_arg);
            let a_flags = scope.vm().roots.atoms.intern("flags");
            let flags_v = crate::object::get_prop_result(scope.vm(), av, a_flags, None)?;
            if flags_v.is_null() || flags_v.is_undefined() {
                return Err(scope
                    .vm()
                    .make_type_error("String.prototype.matchAll called with non-global RegExp"));
            }
            let flags_s = crate::coerce::to_string_val(scope.vm(), flags_v)?;
            if !flags_s.contains('g') {
                return Err(scope
                    .vm()
                    .make_type_error("String.prototype.matchAll called with non-global RegExp"));
            }
        }
        let av = scope.get(h_arg);
        if let Some(ma_fn) = get_symbol_method(scope.vm(), av, crate::collections::SYM_MATCH_ALL)? {
            let av = scope.get(h_arg);
            let tv = scope.get(h_this);
            return scope.vm().call_value(ma_fn, av, &[tv]);
        }
    }
    let tv = scope.get(h_this);
    let s = crate::coerce::to_string_val(scope.vm(), tv)?;
    let sp = scope
        .vm()
        .alloc_str(&s)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_sp = scope.root(Value::from_string(sp));
    let g_str = scope
        .vm()
        .alloc_ascii(b"g")
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let av = scope.get(h_arg);
    let re = crate::regexp_js::builtin_regexp_ctor(scope.vm(), &[av, Value::from_string(g_str)])?;
    let h_re = scope.root(re);
    let k = crate::collections::symbol_to_prop_key(crate::collections::SYM_MATCH_ALL);
    let a = scope.vm().roots.atoms.intern(&k);
    let rev = scope.get(h_re);
    let mafn = crate::object::get_prop_result(scope.vm(), rev, a, None)?;
    let rev = scope.get(h_re);
    let sv = scope.get(h_sp);
    scope.vm().call_value(mafn, rev, &[sv])
}

#[allow(dead_code)]
fn _keep_import(_: unsafe fn(*const u8, HeapPtr32) -> String) {
    let _ = heap_string_to_rust;
}
