//! Zero-copy / low-allocation `String.prototype` builtins and string concatenation
//! operating directly on `ibex-vm`'s native 1-byte Latin-1 and 2-byte UTF-16 string cells.

use crate::object::to_int32;
use crate::string::{fnv1a_bytes, heap_string_to_rust, string_parts};
use crate::vm::{Vm, VmError};
use ibex_heap::{
    CellHeader, CellKind, FLAG_EXTERNAL, FLAG_TWO_BYTE, LARGE_PAYLOAD_THRESHOLD, OutOfMemory,
    StringExternalCell, StringInlineCell, string_inline_size,
};
use ibex_value::{HeapPtr32, Value};

/// What one format call enters at most when it formats an array or object, or any value for a
/// report: nested arrays and objects, their depth, array elements (holes included) and output
/// bytes. Past the node or depth limit a nested value formats as the empty string, as a cyclic
/// array does in `join`; an array stops before the element that would pass the element or byte
/// limit; and an object's text stops at the part that would pass the byte limit. A
/// self-referential, shared, sparse or wide value so bounds the host's stack, time and memory.
/// The byte limit is the longest string the VM builds, or the heap limit if that is smaller. A
/// primitive coerced by `format_value` is never bounded: its text is exact, as `ToString`
/// requires, and no longer than the heap that holds it.
const FORMAT_MAX_NODES: usize = 4_096;
const FORMAT_MAX_DEPTH: usize = 32;
const FORMAT_MAX_ELEMENTS: usize = 65_536;
const FORMAT_MAX_BYTES: usize = 64 * 1024 * 1024;

struct FormatBound {
    nodes: usize,
    depth: usize,
    elements: usize,
    bytes: usize,
}

impl FormatBound {
    fn new(max_heap_bytes: usize) -> Self {
        Self {
            nodes: FORMAT_MAX_NODES,
            depth: 0,
            elements: FORMAT_MAX_ELEMENTS,
            bytes: FORMAT_MAX_BYTES.min(max_heap_bytes),
        }
    }

    /// Append `text` to `out` if the byte budget holds it; otherwise spend the budget, so
    /// nothing more is appended, and refuse. The budget is charged exactly what is appended.
    fn push(&mut self, out: &mut String, text: &str) -> bool {
        if text.len() > self.bytes {
            self.bytes = 0;
            return false;
        }
        self.bytes -= text.len();
        out.push_str(text);
        true
    }
}

impl Vm {
    #[inline]
    pub fn get_empty_str(&mut self) -> Result<HeapPtr32, OutOfMemory> {
        if !self.roots.empty_str.is_null() {
            return Ok(self.roots.empty_str);
        }
        let p = self.alloc_ascii(b"")?;
        self.roots.empty_str = p;
        Ok(p)
    }

    #[inline]
    pub fn get_ascii_char_str(&mut self, b: u8) -> Result<HeapPtr32, OutOfMemory> {
        let idx = (b & 0x7f) as usize;
        let cached = self.roots.ascii_chars[idx];
        if !cached.is_null() {
            return Ok(cached);
        }
        let p = self.alloc_ascii(&[b & 0x7f])?;
        self.roots.ascii_chars[idx] = p;
        Ok(p)
    }

    /// Format any JS `Value` to a string, as coercion (`toString`) needs it: a primitive's text
    /// exactly, and an array's or object's within `FormatBound`.
    ///
    /// A custom `toString` or a getter runs only while guest code may still run: never once
    /// memory (`memory_exhausted`) or the turn's budget is exhausted. What such a call spends
    /// or exhausts stands: formatting never restores the dispatch status or the overdraw flag.
    pub fn format_value(&mut self, v: Value) -> String {
        if !v.is_object() {
            return self.format_primitive(v);
        }
        self.format_bounded(v, true)
    }

    /// Format a value for a report (`print`, a diagnostic): every value, a primitive included,
    /// within `FormatBound`.
    pub fn format_diagnostic(&mut self, v: Value) -> String {
        self.format_bounded(v, true)
    }

    /// The line `print` and `console` emit: each argument formatted as `format_diagnostic`
    /// does and joined by spaces, all within one `FormatBound`, so the line is no longer than
    /// one diagnostic however many arguments repeat a long string. An argument that would pass
    /// the bound ends the line before its separator.
    pub fn format_diagnostic_line(&mut self, args: &[Value]) -> String {
        let mut out = String::new();
        let mut bound = FormatBound::new(self.heap.max_heap_bytes);
        // A guest `toString` may collect: the arguments are rooted and re-read one by one.
        let r_args = self.roots.handles.len();
        self.roots.handles.extend_from_slice(args);
        for i in 0..args.len() {
            let mark = out.len();
            let v = self.root_at(r_args + i);
            if !((i == 0 || bound.push(&mut out, " "))
                && self.format_value_in(v, true, &mut bound, &mut out))
            {
                out.truncate(mark);
                break;
            }
        }
        self.pop_roots(r_args);
        out
    }

    /// Format a value for a report without running guest code: no `toString` is called, and
    /// `name` and `message` are read only where they are data properties.
    pub fn format_value_inert(&mut self, v: Value) -> String {
        self.format_bounded(v, false)
    }

    /// Format a thrown value for a report. Outside a running frame a custom `toString` runs only
    /// while fuel remains and the deadline has not passed, so a value thrown with the turn's last
    /// fuel unit is reported without running guest code and stays a guest error, while a
    /// `toString` that runs and exhausts the budget leaves it exhausted.
    pub fn format_thrown(&mut self, exc: Value) -> String {
        if self.roots.active_frames > 0 || self.available_fuel() > 0 {
            self.format_diagnostic(exc)
        } else {
            self.format_value_inert(exc)
        }
    }

    /// Give a `VmError::Thrown` from `enter_closure_inner` the text of `pending_exception`,
    /// for a caller that reports the thrown value rather than catching it.
    pub(crate) fn report_thrown(&mut self, err: VmError) -> VmError {
        match err {
            VmError::Thrown(_) => {
                let exc = self.roots.pending_exception;
                VmError::Thrown(self.format_thrown(exc))
            }
            other => other,
        }
    }

    fn format_bounded(&mut self, v: Value, guest: bool) -> String {
        let mut out = String::new();
        let mut bound = FormatBound::new(self.heap.max_heap_bytes);
        self.format_value_in(v, guest, &mut bound, &mut out);
        out
    }

    /// Append the text of `v` to `out`; `false` once the byte budget refused part of it.
    fn format_value_in(
        &mut self,
        v: Value,
        guest: bool,
        bound: &mut FormatBound,
        out: &mut String,
    ) -> bool {
        if !v.is_object() {
            // Each UTF-16 unit is at least one UTF-8 byte: a string with more units than the
            // budget has bytes is refused before it is copied.
            if let Some(p) = v.as_ptr().filter(|_| v.is_string())
                && unsafe { crate::string::string_parts(self.heap.cage_base(), p).2 } as usize
                    > bound.bytes
            {
                bound.bytes = 0;
                return false;
            }
            let text = self.format_primitive(v);
            return bound.push(out, &text);
        }
        let ptr = v.as_ptr().unwrap();
        let hdr = unsafe { *(self.heap.ptr_to_raw(ptr) as *const CellHeader) };
        let kind = hdr.kind();
        if kind == Some(CellKind::RegExp) {
            let (src_ptr, flags) = unsafe {
                let c = &*(self.heap.ptr_to_raw(ptr) as *const ibex_heap::RegExpCell);
                (c.source, c.flags)
            };
            let s = unsafe { heap_string_to_rust(self.heap.cage_base(), src_ptr) };
            let text = format!("/{}/{}", s, crate::regexp::flags_to_string(flags));
            return bound.push(out, &text);
        }
        if kind != Some(CellKind::Object) && kind != Some(CellKind::Array) {
            return bound.push(out, "[object Object]");
        }
        if bound.nodes == 0 || bound.depth == FORMAT_MAX_DEPTH {
            return true;
        }
        bound.nodes -= 1;
        bound.depth += 1;
        let fits = if kind == Some(CellKind::Array) {
            self.format_array(v, hdr.extra as usize, guest, bound, out)
        } else {
            self.format_object(v, guest, bound, out)
        };
        bound.depth -= 1;
        fits
    }

    /// The exact text of a primitive.
    pub(crate) fn format_primitive(&mut self, v: Value) -> String {
        if let Some(n) = v.as_f64() {
            return crate::string::js_f64_to_string(n);
        }
        if v.is_undefined() {
            return "undefined".into();
        }
        if v.is_null() {
            return "null".into();
        }
        if let Some(b) = v.as_bool() {
            return if b { "true" } else { "false" }.into();
        }
        if v.is_string() {
            return unsafe { heap_string_to_rust(self.heap.cage_base(), v.as_ptr().unwrap()) };
        }
        if v.is_bigint() {
            return crate::bigint::bigint_to_string(self, v.as_ptr().unwrap(), 10);
        }
        if let Some(sym) = v.as_symbol() {
            return self.symbols.format_symbol(sym);
        }
        if let Some(cap) = v.as_host_cap() {
            return format!("[HostCap#{}]", cap.0);
        }
        "undefined".into()
    }

    /// An array's elements joined by commas, `undefined` and `null` as empty. It stops before
    /// the element that would pass the element or byte limit.
    fn format_array(
        &mut self,
        v: Value,
        len: usize,
        guest: bool,
        bound: &mut FormatBound,
        out: &mut String,
    ) -> bool {
        // A guest `toString` may collect: the array is rooted and re-read per element.
        let r_a = self.push_root(v);
        let mut fits = true;
        for i in 0..len {
            if bound.elements == 0 {
                break;
            }
            bound.elements -= 1;
            let mark = out.len();
            let a_live = self.root_at(r_a).as_ptr().unwrap();
            let elem = crate::object::array_get(self, a_live, i);
            let empty = elem.is_undefined() || elem.is_null();
            fits = (i == 0 || bound.push(out, ","))
                && (empty || self.format_value_in(elem, guest, bound, out));
            if !fits {
                out.truncate(mark);
                break;
            }
        }
        self.pop_roots(r_a);
        fits
    }

    /// An ordinary object: the string its custom `toString` returns, else `name: message`, or
    /// either alone when the other is empty. The name is appended before the message is
    /// formatted, so in a chain of messages the outer names are kept.
    fn format_object(
        &mut self,
        v: Value,
        guest: bool,
        bound: &mut FormatBound,
        out: &mut String,
    ) -> bool {
        let r_v = self.push_root(v);
        if guest && let Some(text) = self.format_with_to_string(r_v) {
            self.pop_roots(r_v);
            return bound.push(out, &text);
        }
        let v_live = self.root_at(r_v);
        let name = self.format_prop(v_live, self.wk.name, guest);
        let r_n = self.push_root(name);
        let v_live = self.root_at(r_v);
        let msg = self.format_prop(v_live, self.wk.message, guest);
        let name_live = self.root_at(r_n);
        self.pop_roots(r_v);
        if !name_live.is_string() {
            return bound.push(out, "[object Object]");
        }
        let ns = unsafe { heap_string_to_rust(self.heap.cage_base(), name_live.as_ptr().unwrap()) };
        if msg.is_undefined() {
            let text = if ns.is_empty() {
                "[object Object]"
            } else {
                &ns
            };
            return bound.push(out, text);
        }
        let sep = if ns.is_empty() { "" } else { ": " };
        if !bound.push(out, &ns) {
            return false;
        }
        let sep_mark = out.len();
        if !bound.push(out, sep) {
            return false;
        }
        let msg_mark = out.len();
        let fits = self.format_value_in(msg, guest, bound, out);
        if out.len() == msg_mark {
            out.truncate(sep_mark);
            if fits {
                bound.bytes += sep.len();
            }
        }
        fits
    }

    /// Whether formatting may call guest code: entering a frame resets the dispatch status, so
    /// a call made after `DISPATCH_BUDGET` or any memory refusal was recorded could clear it.
    fn format_may_run_guest(&self) -> bool {
        !self.memory_exhausted() && !self.budget_exhausted()
    }

    /// The string a custom `toString` of the object rooted at `r_v` returns, if one runs and
    /// returns a string.
    fn format_with_to_string(&mut self, r_v: usize) -> Option<String> {
        if !self.format_may_run_guest() {
            return None;
        }
        let ts_atom = self.roots.atoms.intern("toString");
        let v_live = self.root_at(r_v);
        let ts_fn = crate::object::get_prop_by_atom(self, v_live, ts_atom);
        let ts_ptr = ts_fn.as_ptr().filter(|_| ts_fn.is_object())?;
        let ts_hdr = unsafe { *(self.heap.ptr_to_raw(ts_ptr) as *const CellHeader) };
        let is_custom = match ts_hdr.kind() {
            Some(CellKind::Closure) => true,
            Some(CellKind::NativeFn) => {
                let bid = unsafe {
                    (*(self.heap.ptr_to_raw(ts_ptr) as *const ibex_heap::NativeFnCell))
                        .header
                        .extra
                };
                bid != crate::builtins::BuiltinId::ObjectProtoToString as u32
            }
            _ => false,
        };
        if !is_custom || !self.format_may_run_guest() {
            return None;
        }
        let v_live = self.root_at(r_v);
        let res = self.call_value(ts_fn, v_live, &[]).ok()?;
        res.is_string()
            .then(|| unsafe { heap_string_to_rust(self.heap.cage_base(), res.as_ptr().unwrap()) })
    }

    /// `name` or `message` of an object being formatted. Without guest code, only a data
    /// property on the object or its ordinary prototypes is read; a getter, an exotic object
    /// or a chain longer than 64 links reads as `undefined`.
    fn format_prop(&mut self, obj: Value, atom: u32, guest: bool) -> Value {
        if guest && self.format_may_run_guest() {
            return crate::object::get_prop_by_atom(self, obj, atom);
        }
        let mut cur = obj.as_ptr().unwrap_or(HeapPtr32::NULL);
        for _ in 0..64 {
            if cur.is_null() {
                break;
            }
            let raw = self.heap.ptr_to_raw(cur);
            let hdr = unsafe { *(raw as *const CellHeader) };
            if hdr.kind() != Some(CellKind::Object) {
                break;
            }
            if let Some(desc) = self.shapes.lookup(hdr.extra, atom) {
                if desc.attrs & crate::shape::PROP_ACCESSOR != 0 {
                    break;
                }
                return crate::object::read_own_slot(self, cur, desc.slot);
            }
            cur = unsafe { (*(raw as *const ibex_heap::ObjectCell)).proto };
        }
        Value::UNDEFINED
    }
}

/// Read a single UTF-16 code unit from a heap string at `idx` (`None` if out of bounds).
///
/// # Safety
/// `ptr` must point to a valid string cell inside `cage_base`.
#[inline(always)]
pub unsafe fn heap_string_unit_at(cage_base: *const u8, ptr: HeapPtr32, idx: usize) -> Option<u16> {
    let (raw, is_two_byte, utf16_len, _) = unsafe { string_parts(cage_base, ptr) };
    if idx >= utf16_len as usize {
        return None;
    }
    if !is_two_byte {
        Some(raw[idx] as u16)
    } else {
        let off = idx * 2;
        Some(u16::from_le_bytes([raw[off], raw[off + 1]]))
    }
}

/// Return a single-code-unit JS string at `idx` (`None` if out of bounds), using the
/// zero-allocation 128-entry ASCII singleton cache for `u < 128`.
pub fn string_get_index(
    vm: &mut Vm,
    ptr: HeapPtr32,
    idx: usize,
) -> Result<Option<Value>, OutOfMemory> {
    let Some(cu) = (unsafe { heap_string_unit_at(vm.heap.cage_base(), ptr, idx) }) else {
        return Ok(None);
    };
    if cu < 128 {
        let p = vm.get_ascii_char_str(cu as u8)?;
        return Ok(Some(Value::from_string(p)));
    }
    if cu <= 0xFF {
        let p = vm.alloc_ascii(&[cu as u8])?;
        return Ok(Some(Value::from_string(p)));
    }
    let bytes = cu.to_le_bytes();
    let sz = string_inline_size(2);
    let p = vm.alloc_gc(sz)?;
    unsafe {
        let raw = vm.heap.ptr_to_raw(p);
        let cell = raw as *mut StringInlineCell;
        (*cell).header = CellHeader::new(CellKind::StringInline, FLAG_TWO_BYTE, 0, 1);
        (*cell).hash = fnv1a_bytes(&bytes);
        (*cell).byte_len = 2;
        core::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            raw.add(core::mem::size_of::<StringInlineCell>()),
            2,
        );
    }
    Ok(Some(Value::from_string(p)))
}

/// Fast `String.prototype.charCodeAt(index)` operating directly on heap string cells.
pub fn string_char_code_at(vm: &mut Vm, this_val: Value, arg0: Value) -> Result<Value, Value> {
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("String.prototype.charCodeAt called on null or undefined"));
    }
    if this_val.is_string() && (arg0.is_number() || arg0.is_undefined()) {
        let idx = if arg0.is_undefined() {
            0
        } else {
            to_int32(arg0.as_f64_unchecked())
        };
        if idx < 0 {
            return Ok(Value::NAN);
        }
        let ptr = this_val.as_ptr().unwrap();
        return match unsafe { heap_string_unit_at(vm.heap.cage_base(), ptr, idx as usize) } {
            Some(u) => Ok(Value::from_f64(u as f64)),
            None => Ok(Value::NAN),
        };
    }
    let mut scope = vm.root_scope();
    let h_a0 = scope.root(arg0);
    let s = crate::coerce::to_string_val(scope.vm(), this_val)?;
    let a0 = scope.get(h_a0);
    let n = if a0.is_undefined() {
        0.0
    } else {
        crate::coerce::to_number(scope.vm(), a0)?
    };
    let idx = if n.is_nan() {
        0
    } else if n < 0.0 || !n.is_finite() {
        return Ok(Value::NAN);
    } else {
        n.trunc() as usize
    };
    match s.encode_utf16().nth(idx) {
        Some(u) => Ok(Value::from_f64(u as f64)),
        None => Ok(Value::NAN),
    }
}

/// Fast `String.prototype.charAt(index)` operating directly on heap string cells.
pub fn string_char_at(vm: &mut Vm, this_val: Value, arg0: Value) -> Result<Value, Value> {
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("String.prototype.charAt called on null or undefined"));
    }
    if this_val.is_string() && (arg0.is_number() || arg0.is_undefined()) {
        let idx = if arg0.is_undefined() {
            0
        } else {
            to_int32(arg0.as_f64_unchecked())
        };
        if idx < 0 {
            let p = vm.get_empty_str().map_err(|_| vm.make_range_error("oom"))?;
            return Ok(Value::from_string(p));
        }
        let ptr = this_val.as_ptr().unwrap();
        return match string_get_index(vm, ptr, idx as usize) {
            Ok(Some(v)) => Ok(v),
            Ok(None) => {
                let p = vm.get_empty_str().map_err(|_| vm.make_range_error("oom"))?;
                Ok(Value::from_string(p))
            }
            Err(_) => Err(vm.make_range_error("oom")),
        };
    }
    let mut scope = vm.root_scope();
    let h_a0 = scope.root(arg0);
    let s = crate::coerce::to_string_val(scope.vm(), this_val)?;
    let a0 = scope.get(h_a0);
    let n = if a0.is_undefined() {
        0.0
    } else {
        crate::coerce::to_number(scope.vm(), a0)?
    };
    let ch = if !n.is_nan() && (n < 0.0 || !n.is_finite()) {
        String::new()
    } else {
        let idx = if n.is_nan() { 0 } else { n.trunc() as usize };
        s.encode_utf16()
            .nth(idx)
            .map(|u| String::from_utf16_lossy(&[u]))
            .unwrap_or_default()
    };
    let sp = scope
        .vm()
        .alloc_str(&ch)
        .map_err(|_| scope.vm().make_range_error("oom"))?;
    Ok(Value::from_string(sp))
}

/// Fast `String.prototype.slice` & `String.prototype.substring` directly on heap string cells.
pub fn string_slice(
    vm: &mut Vm,
    this_val: Value,
    arg0: Value,
    arg1: Value,
    is_slice: bool,
) -> Result<Value, Value> {
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("String.prototype.slice called on null or undefined"));
    }
    if this_val.is_string() {
        let ptr = this_val.as_ptr().unwrap();
        let (_, is_two_byte, utf16_len, _) = unsafe { string_parts(vm.heap.cage_base(), ptr) };
        let len = utf16_len as i64;
        let saved_t = vm.push_root(this_val);
        let (mut a, b) = compute_slice_bounds(vm, arg0, arg1, len, is_slice)
            .inspect_err(|_| vm.pop_roots(saved_t))?;
        let this_val = vm.root_at(saved_t);
        vm.pop_roots(saved_t);
        let ptr = this_val.as_ptr().unwrap();
        if a > b {
            a = b;
        }
        let start = a as usize;
        let end = b as usize;
        let sub_len = end - start;
        if sub_len == 0 {
            let p = vm.get_empty_str().map_err(|_| vm.make_range_error("oom"))?;
            return Ok(Value::from_string(p));
        }
        if start == 0 && end == utf16_len as usize {
            return Ok(this_val);
        }
        if sub_len == 1 {
            return match string_get_index(vm, ptr, start) {
                Ok(Some(v)) => Ok(v),
                Ok(None) => {
                    let p = vm.get_empty_str().map_err(|_| vm.make_range_error("oom"))?;
                    Ok(Value::from_string(p))
                }
                Err(_) => Err(vm.make_range_error("oom")),
            };
        }
        // If slicing a 2-byte string yields purely Latin-1 code units (<= 0xFF), store as compact
        // 1-byte string (half the bytes + matches 1-byte hashes & fast equality!).
        let out_two_byte = if is_two_byte {
            let (raw, _, _, _) = unsafe { string_parts(vm.heap.cage_base(), ptr) };
            let sub = &raw[start * 2..end * 2];
            sub.as_chunks::<2>().0.iter().any(|c| c[1] != 0)
        } else {
            false
        };
        let saved = vm.push_root(this_val);
        let byte_len = if out_two_byte { sub_len * 2 } else { sub_len };
        let res = if byte_len <= LARGE_PAYLOAD_THRESHOLD.saturating_sub(32) {
            let sz = string_inline_size(byte_len);
            let dst_ptr = vm.alloc_gc(sz).map_err(|_| {
                vm.pop_roots(saved);
                vm.make_range_error("oom")
            })?;
            let src_ptr = vm.root_at(saved).as_ptr().unwrap();
            let base = vm.heap.cage_base();
            let (src_raw, _, _, _) = unsafe { string_parts(base, src_ptr) };
            unsafe {
                let raw = vm.heap.ptr_to_raw(dst_ptr);
                let cell = raw as *mut StringInlineCell;
                (*cell).header = CellHeader::new(
                    CellKind::StringInline,
                    if out_two_byte { FLAG_TWO_BYTE } else { 0 },
                    0,
                    sub_len as u32,
                );
                (*cell).byte_len = byte_len as u32;
                let dst_slice = core::slice::from_raw_parts_mut(
                    raw.add(core::mem::size_of::<StringInlineCell>()),
                    byte_len,
                );
                if is_two_byte && !out_two_byte {
                    let src_sub = &src_raw[start * 2..end * 2];
                    for (d, c) in dst_slice.iter_mut().zip(src_sub.as_chunks::<2>().0) {
                        *d = c[0];
                    }
                } else if is_two_byte {
                    dst_slice.copy_from_slice(&src_raw[start * 2..end * 2]);
                } else {
                    dst_slice.copy_from_slice(&src_raw[start..end]);
                }
                (*cell).hash = if byte_len <= (if out_two_byte { 256 } else { 128 }) {
                    fnv1a_bytes(dst_slice)
                } else {
                    0
                };
            }
            Ok(Value::from_string(dst_ptr))
        } else {
            let src_ptr = vm.root_at(saved).as_ptr().unwrap();
            let owned = {
                let (src_raw, _, _, _) = unsafe { string_parts(vm.heap.cage_base(), src_ptr) };
                if is_two_byte {
                    src_raw[start * 2..end * 2].to_vec()
                } else {
                    src_raw[start..end].to_vec()
                }
            };
            let p = if is_two_byte {
                vm.alloc_utf16_raw(owned)
            } else {
                vm.alloc_ascii_owned(owned)
            }
            .map_err(|_| {
                vm.pop_roots(saved);
                vm.make_range_error("oom")
            })?;
            Ok(Value::from_string(p))
        };
        vm.pop_roots(saved);
        return res;
    }

    let mut scope = vm.root_scope();
    let h_a0 = scope.root(arg0);
    let h_a1 = scope.root(arg1);
    let s = crate::coerce::to_string_val(scope.vm(), this_val)?;
    let units: Vec<u16> = s.encode_utf16().collect();
    let len = units.len() as i64;
    let (a0, a1) = (scope.get(h_a0), scope.get(h_a1));
    let (mut a, b) = compute_slice_bounds(scope.vm(), a0, a1, len, is_slice)?;
    if a > b {
        a = b;
    }
    let sub = String::from_utf16_lossy(&units[a as usize..b as usize]);
    let sp = scope
        .vm()
        .alloc_str(&sub)
        .map_err(|_| scope.vm().make_range_error("oom"))?;
    Ok(Value::from_string(sp))
}

#[inline]
fn to_clamped_int(vm: &mut Vm, v: Value) -> Result<i64, Value> {
    let n = crate::coerce::to_number(vm, v)?;
    if n.is_nan() || n == 0.0 {
        Ok(0)
    } else if n == f64::INFINITY {
        Ok(i64::MAX / 2)
    } else if n == f64::NEG_INFINITY {
        Ok(i64::MIN / 2)
    } else {
        Ok(n.trunc() as i64)
    }
}

#[inline]
fn compute_slice_bounds(
    vm: &mut Vm,
    arg0: Value,
    arg1: Value,
    len: i64,
    is_slice: bool,
) -> Result<(i64, i64), Value> {
    let saved = vm.push_root(arg1);
    if is_slice {
        let s0 = if arg0.is_undefined() {
            0
        } else {
            let v = to_clamped_int(vm, arg0).inspect_err(|_| vm.pop_roots(saved))?;
            if v < 0 { (len + v).max(0) } else { v.min(len) }
        };
        let a1 = vm.root_at(saved);
        vm.pop_roots(saved);
        let e0 = if a1.is_undefined() {
            len
        } else {
            let v = to_clamped_int(vm, a1)?;
            if v < 0 { (len + v).max(0) } else { v.min(len) }
        };
        Ok((s0, e0))
    } else {
        let s0 = if arg0.is_undefined() {
            0
        } else {
            to_clamped_int(vm, arg0)
                .inspect_err(|_| vm.pop_roots(saved))?
                .clamp(0, len)
        };
        let a1 = vm.root_at(saved);
        vm.pop_roots(saved);
        let e0 = if a1.is_undefined() {
            len
        } else {
            to_clamped_int(vm, a1)?.clamp(0, len)
        };
        Ok(if s0 > e0 { (e0, s0) } else { (s0, e0) })
    }
}

/// Compare `hay[start..start+nlen]` against `needle` across any 1-byte / 2-byte combination.
#[inline]
fn match_sub_units(
    rh: &[u8],
    tb_h: bool,
    start: usize,
    rn: &[u8],
    tb_n: bool,
    nlen: usize,
) -> bool {
    match (tb_h, tb_n) {
        (false, false) => &rh[start..start + nlen] == rn,
        (true, true) => &rh[start * 2..(start + nlen) * 2] == rn,
        (true, false) => crate::simd::equal_u8_u16_le_simd(rn, &rh[start * 2..(start + nlen) * 2]),
        (false, true) => crate::simd::equal_u8_u16_le_simd(&rh[start..start + nlen], rn),
    }
}

/// Fast zero-allocation `String.prototype.startsWith(needle, position)`.
pub fn string_starts_with(
    vm: &mut Vm,
    this_val: Value,
    arg0: Value,
    arg1: Value,
) -> Result<Value, Value> {
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("String.prototype.startsWith called on null or undefined"));
    }
    if arg0.is_object() {
        let mut sc = vm.root_scope();
        let (ht, ha0, ha1) = (sc.root(this_val), sc.root(arg0), sc.root(arg1));
        if is_regexp_es(sc.vm(), arg0)? {
            return Err(sc.vm().make_type_error(
                "First argument to String.prototype.startsWith must not be a regular expression",
            ));
        }
        let (tv, a0, a1) = (sc.get(ht), sc.get(ha0), sc.get(ha1));
        let s = crate::coerce::to_string_val(sc.vm(), tv)?;
        let needle = crate::coerce::to_string_val(sc.vm(), a0)?;
        let pos = if a1.is_undefined() {
            0usize
        } else {
            let n = crate::coerce::to_number(sc.vm(), a1)?;
            if n.is_nan() || n <= 0.0 {
                0
            } else if n.is_infinite() {
                usize::MAX
            } else {
                n.trunc() as usize
            }
        };
        let su: Vec<u16> = s.encode_utf16().collect();
        let nu: Vec<u16> = needle.encode_utf16().collect();
        return Ok(Value::from_bool(su[pos.min(su.len())..].starts_with(&nu)));
    }
    if this_val.is_string() && arg0.is_string() && (arg1.is_undefined() || arg1.is_number()) {
        let pos = if arg1.is_undefined() {
            0usize
        } else {
            let n = arg1.as_f64_unchecked();
            if n.is_nan() || n <= 0.0 {
                0
            } else if n.is_infinite() {
                usize::MAX
            } else {
                n.trunc() as usize
            }
        };
        let base = vm.heap.cage_base();
        let (rh, tb_h, hlen_u32, _) = unsafe { string_parts(base, this_val.as_ptr().unwrap()) };
        let (rn, tb_n, nlen_u32, _) = unsafe { string_parts(base, arg0.as_ptr().unwrap()) };
        let hlen = hlen_u32 as usize;
        let nlen = nlen_u32 as usize;
        let start = pos.min(hlen);
        if nlen > hlen - start {
            return Ok(Value::FALSE);
        }
        return Ok(Value::from_bool(match_sub_units(
            rh, tb_h, start, rn, tb_n, nlen,
        )));
    }
    let mut scope = vm.root_scope();
    let h_a0 = scope.root(arg0);
    let h_a1 = scope.root(arg1);
    let s = crate::coerce::to_string_val(scope.vm(), this_val)?;
    let a0 = scope.get(h_a0);
    let needle = crate::coerce::to_string_val(scope.vm(), a0)?;
    let a1 = scope.get(h_a1);
    let pos = if a1.is_undefined() {
        0usize
    } else {
        let n = crate::coerce::to_number(scope.vm(), a1)?;
        if n.is_nan() || n <= 0.0 {
            0
        } else if n.is_infinite() {
            usize::MAX
        } else {
            n.trunc() as usize
        }
    };
    if s.is_ascii() && needle.is_ascii() {
        let sb = s.as_bytes();
        let nb = needle.as_bytes();
        let start = pos.min(sb.len());
        Ok(Value::from_bool(sb[start..].starts_with(nb)))
    } else {
        let su: Vec<u16> = s.encode_utf16().collect();
        let nu: Vec<u16> = needle.encode_utf16().collect();
        let start = pos.min(su.len());
        Ok(Value::from_bool(su[start..].starts_with(&nu)))
    }
}

/// Fast zero-allocation `String.prototype.endsWith(needle, endPosition)`.
pub fn string_ends_with(
    vm: &mut Vm,
    this_val: Value,
    arg0: Value,
    arg1: Value,
) -> Result<Value, Value> {
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("String.prototype.endsWith called on null or undefined"));
    }
    if arg0.is_object() {
        let mut sc = vm.root_scope();
        let (ht, ha0, ha1) = (sc.root(this_val), sc.root(arg0), sc.root(arg1));
        if is_regexp_es(sc.vm(), arg0)? {
            return Err(sc.vm().make_type_error(
                "First argument to String.prototype.endsWith must not be a regular expression",
            ));
        }
        let (tv, a0, a1) = (sc.get(ht), sc.get(ha0), sc.get(ha1));
        let s = crate::coerce::to_string_val(sc.vm(), tv)?;
        let needle = crate::coerce::to_string_val(sc.vm(), a0)?;
        let end_pos = if a1.is_undefined() {
            usize::MAX
        } else {
            let n = crate::coerce::to_number(sc.vm(), a1)?;
            if n.is_nan() || n <= 0.0 {
                0
            } else if n.is_infinite() {
                usize::MAX
            } else {
                n.trunc() as usize
            }
        };
        let su: Vec<u16> = s.encode_utf16().collect();
        let nu: Vec<u16> = needle.encode_utf16().collect();
        return Ok(Value::from_bool(su[..end_pos.min(su.len())].ends_with(&nu)));
    }
    if this_val.is_string() && arg0.is_string() && (arg1.is_undefined() || arg1.is_number()) {
        let end_pos = if arg1.is_undefined() {
            usize::MAX
        } else {
            let n = arg1.as_f64_unchecked();
            if n.is_nan() || n <= 0.0 {
                0
            } else if n.is_infinite() {
                usize::MAX
            } else {
                n.trunc() as usize
            }
        };
        let base = vm.heap.cage_base();
        let (rh, tb_h, hlen_u32, _) = unsafe { string_parts(base, this_val.as_ptr().unwrap()) };
        let (rn, tb_n, nlen_u32, _) = unsafe { string_parts(base, arg0.as_ptr().unwrap()) };
        let hlen = hlen_u32 as usize;
        let nlen = nlen_u32 as usize;
        let end = end_pos.min(hlen);
        if nlen > end {
            return Ok(Value::FALSE);
        }
        return Ok(Value::from_bool(match_sub_units(
            rh,
            tb_h,
            end - nlen,
            rn,
            tb_n,
            nlen,
        )));
    }
    let mut scope = vm.root_scope();
    let h_a0 = scope.root(arg0);
    let h_a1 = scope.root(arg1);
    let s = crate::coerce::to_string_val(scope.vm(), this_val)?;
    let a0 = scope.get(h_a0);
    let needle = crate::coerce::to_string_val(scope.vm(), a0)?;
    let a1 = scope.get(h_a1);
    let end_pos = if a1.is_undefined() {
        usize::MAX
    } else {
        let n = crate::coerce::to_number(scope.vm(), a1)?;
        if n.is_nan() || n <= 0.0 {
            0
        } else if n.is_infinite() {
            usize::MAX
        } else {
            n.trunc() as usize
        }
    };
    if s.is_ascii() && needle.is_ascii() {
        let sb = s.as_bytes();
        let nb = needle.as_bytes();
        let end = end_pos.min(sb.len());
        Ok(Value::from_bool(sb[..end].ends_with(nb)))
    } else {
        let su: Vec<u16> = s.encode_utf16().collect();
        let nu: Vec<u16> = needle.encode_utf16().collect();
        let end = end_pos.min(su.len());
        Ok(Value::from_bool(su[..end].ends_with(&nu)))
    }
}

/// True for UTF-16 code units >= 0x80 that are guaranteed case-invariant under Unicode
/// `toLowerCase()` and `toUpperCase()` (general punctuation like `—` U+2014, box drawing,
/// arrows, symbols, dingbats, emojis/surrogates).
#[inline(always)]
fn is_non_cased_u16(u: u16) -> bool {
    (0x2000..=0x20FF).contains(&u)
        || (0x2190..=0x2BFF).contains(&u)
        || (0x3000..=0x9FFF).contains(&u)
}

/// Fast `String.prototype.toLowerCase()` with zero-alloc unchanged return and direct nursery write.
pub fn string_to_lower(vm: &mut Vm, this_val: Value) -> Result<Value, Value> {
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("String.prototype.toLowerCase called on null or undefined"));
    }
    if this_val.is_string() {
        let ptr = this_val.as_ptr().unwrap();
        let (raw, is_two_byte, utf16_len, _) = unsafe { string_parts(vm.heap.cage_base(), ptr) };
        if !is_two_byte {
            let mut has_upper = false;
            let mut has_non_ascii = false;
            for &b in raw {
                if b >= 0x80 {
                    has_non_ascii = true;
                    break;
                }
                if b.is_ascii_uppercase() {
                    has_upper = true;
                }
            }
            if !has_non_ascii {
                if !has_upper {
                    return Ok(this_val);
                }
                let len = raw.len();
                if len <= LARGE_PAYLOAD_THRESHOLD.saturating_sub(32) {
                    let saved = vm.push_root(this_val);
                    let dst_ptr = vm.alloc_gc(string_inline_size(len)).map_err(|_| {
                        vm.pop_roots(saved);
                        vm.make_range_error("oom")
                    })?;
                    let src_ptr = vm.root_at(saved).as_ptr().unwrap();
                    vm.pop_roots(saved);
                    let base = vm.heap.cage_base();
                    let (src_raw, _, _, _) = unsafe { string_parts(base, src_ptr) };
                    unsafe {
                        let dst_raw = vm.heap.ptr_to_raw(dst_ptr);
                        let cell = dst_raw as *mut StringInlineCell;
                        (*cell).header = CellHeader::new(CellKind::StringInline, 0, 0, len as u32);
                        (*cell).byte_len = len as u32;
                        let out = core::slice::from_raw_parts_mut(
                            dst_raw.add(core::mem::size_of::<StringInlineCell>()),
                            len,
                        );
                        for (d, &s) in out.iter_mut().zip(src_raw.iter()) {
                            *d = s.to_ascii_lowercase();
                        }
                        (*cell).hash = if len <= 128 { fnv1a_bytes(out) } else { 0 };
                    }
                    return Ok(Value::from_string(dst_ptr));
                }
            }
        } else {
            let unit_len = utf16_len as usize;
            let mut has_upper = false;
            let mut needs_unicode = false;
            for i in 0..unit_len {
                let u = u16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]]);
                if u < 0x80 {
                    if (0x41..=0x5A).contains(&u) {
                        has_upper = true;
                    }
                } else if !is_non_cased_u16(u) {
                    needs_unicode = true;
                    break;
                }
            }
            if !needs_unicode {
                if !has_upper {
                    return Ok(this_val);
                }
                let byte_len = unit_len * 2;
                if byte_len <= LARGE_PAYLOAD_THRESHOLD.saturating_sub(32) {
                    let saved = vm.push_root(this_val);
                    let dst_ptr = vm.alloc_gc(string_inline_size(byte_len)).map_err(|_| {
                        vm.pop_roots(saved);
                        vm.make_range_error("oom")
                    })?;
                    let src_ptr = vm.root_at(saved).as_ptr().unwrap();
                    vm.pop_roots(saved);
                    let base = vm.heap.cage_base();
                    let (src_raw, _, _, _) = unsafe { string_parts(base, src_ptr) };
                    unsafe {
                        let dst_raw = vm.heap.ptr_to_raw(dst_ptr);
                        let cell = dst_raw as *mut StringInlineCell;
                        (*cell).header = CellHeader::new(
                            CellKind::StringInline,
                            FLAG_TWO_BYTE,
                            0,
                            unit_len as u32,
                        );
                        (*cell).byte_len = byte_len as u32;
                        let out = core::slice::from_raw_parts_mut(
                            dst_raw.add(core::mem::size_of::<StringInlineCell>()),
                            byte_len,
                        );
                        for i in 0..unit_len {
                            let lo = src_raw[i * 2];
                            let hi = src_raw[i * 2 + 1];
                            out[i * 2] = if hi == 0 && lo.is_ascii_uppercase() {
                                lo + 32
                            } else {
                                lo
                            };
                            out[i * 2 + 1] = hi;
                        }
                        (*cell).hash = if byte_len <= 256 { fnv1a_bytes(out) } else { 0 };
                    }
                    return Ok(Value::from_string(dst_ptr));
                }
            }
        }
    }
    let s = crate::coerce::to_string_val(vm, this_val)?.to_lowercase();
    let sp = vm.alloc_str(&s).map_err(|_| vm.make_range_error("oom"))?;
    Ok(Value::from_string(sp))
}

/// Fast `String.prototype.toUpperCase()` with zero-alloc unchanged return and direct nursery write.
pub fn string_to_upper(vm: &mut Vm, this_val: Value) -> Result<Value, Value> {
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("String.prototype.toUpperCase called on null or undefined"));
    }
    if this_val.is_string() {
        let ptr = this_val.as_ptr().unwrap();
        let (raw, is_two_byte, _, _) = unsafe { string_parts(vm.heap.cage_base(), ptr) };
        if !is_two_byte {
            let mut has_lower = false;
            let mut has_non_ascii = false;
            for &b in raw {
                if b >= 0x80 {
                    has_non_ascii = true;
                    break;
                }
                if b.is_ascii_lowercase() {
                    has_lower = true;
                }
            }
            if !has_non_ascii {
                if !has_lower {
                    return Ok(this_val);
                }
                let len = raw.len();
                if len <= LARGE_PAYLOAD_THRESHOLD.saturating_sub(32) {
                    let saved = vm.push_root(this_val);
                    let dst_ptr = vm.alloc_gc(string_inline_size(len)).map_err(|_| {
                        vm.pop_roots(saved);
                        vm.make_range_error("oom")
                    })?;
                    let src_ptr = vm.root_at(saved).as_ptr().unwrap();
                    vm.pop_roots(saved);
                    let base = vm.heap.cage_base();
                    let (src_raw, _, _, _) = unsafe { string_parts(base, src_ptr) };
                    unsafe {
                        let dst_raw = vm.heap.ptr_to_raw(dst_ptr);
                        let cell = dst_raw as *mut StringInlineCell;
                        (*cell).header = CellHeader::new(CellKind::StringInline, 0, 0, len as u32);
                        (*cell).byte_len = len as u32;
                        let out = core::slice::from_raw_parts_mut(
                            dst_raw.add(core::mem::size_of::<StringInlineCell>()),
                            len,
                        );
                        for (d, &s) in out.iter_mut().zip(src_raw.iter()) {
                            *d = s.to_ascii_uppercase();
                        }
                        (*cell).hash = if len <= 128 { fnv1a_bytes(out) } else { 0 };
                    }
                    return Ok(Value::from_string(dst_ptr));
                }
            }
        }
    }
    let s = crate::coerce::to_string_val(vm, this_val)?.to_uppercase();
    let sp = vm.alloc_str(&s).map_err(|_| vm.make_range_error("oom"))?;
    Ok(Value::from_string(sp))
}

#[inline(always)]
fn is_latin1_ws(b: u8) -> bool {
    matches!(b, 0x09..=0x0D | 0x20 | 0xA0)
}

/// Fast `String.prototype.trim()` with zero-alloc unchanged return for 1-byte strings.
pub fn string_trim(vm: &mut Vm, this_val: Value) -> Result<Value, Value> {
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("String.prototype.trim called on null or undefined"));
    }
    if this_val.is_string() {
        let ptr = this_val.as_ptr().unwrap();
        let (raw, is_two_byte, _, _) = unsafe { string_parts(vm.heap.cage_base(), ptr) };
        if !is_two_byte {
            let mut start = 0usize;
            let mut end = raw.len();
            while start < end && is_latin1_ws(raw[start]) {
                start += 1;
            }
            while end > start && is_latin1_ws(raw[end - 1]) {
                end -= 1;
            }
            if start == 0 && end == raw.len() {
                return Ok(this_val);
            }
            if start == end {
                let p = vm.get_empty_str().map_err(|_| vm.make_range_error("oom"))?;
                return Ok(Value::from_string(p));
            }
            let saved = vm.push_root(this_val);
            let sub_len = end - start;
            if sub_len <= LARGE_PAYLOAD_THRESHOLD.saturating_sub(32) {
                let dst_ptr = vm.alloc_gc(string_inline_size(sub_len)).map_err(|_| {
                    vm.pop_roots(saved);
                    vm.make_range_error("oom")
                })?;
                let src_ptr = vm.root_at(saved).as_ptr().unwrap();
                vm.pop_roots(saved);
                let (src_raw, _, _, _) = unsafe { string_parts(vm.heap.cage_base(), src_ptr) };
                let slice = &src_raw[start..end];
                let hash = if sub_len <= 128 {
                    fnv1a_bytes(slice)
                } else {
                    0
                };
                unsafe {
                    let dst_raw = vm.heap.ptr_to_raw(dst_ptr);
                    let cell = dst_raw as *mut StringInlineCell;
                    (*cell).header = CellHeader::new(CellKind::StringInline, 0, 0, sub_len as u32);
                    (*cell).hash = hash;
                    (*cell).byte_len = sub_len as u32;
                    core::ptr::copy_nonoverlapping(
                        slice.as_ptr(),
                        dst_raw.add(core::mem::size_of::<StringInlineCell>()),
                        sub_len,
                    );
                }
                return Ok(Value::from_string(dst_ptr));
            }
            vm.pop_roots(saved);
        }
    }
    let s = crate::coerce::to_string_val(vm, this_val)?;
    let sp = vm
        .alloc_str(s.trim_matches(crate::es_extras::is_es_whitespace))
        .map_err(|_| vm.make_range_error("oom"))?;
    Ok(Value::from_string(sp))
}

pub fn string_raw(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let arg0 = args.first().copied().unwrap_or(Value::UNDEFINED);
    if arg0.is_null() || arg0.is_undefined() {
        return Err(vm.make_type_error("Cannot convert undefined or null to object"));
    }
    let mut scope = vm.root_scope();
    let h_args = scope.root_slice(args);
    let a_raw = scope.vm().roots.atoms.intern("raw");
    let raw = crate::object::get_prop_result(scope.vm(), arg0, a_raw, None)?;
    if raw.is_null() || raw.is_undefined() {
        return Err(scope
            .vm()
            .make_type_error("Cannot convert undefined or null to object"));
    }
    let h_raw = scope.root(raw);
    let len = crate::array_generic::to_length(scope.vm(), raw)?;
    if len == 0 {
        let ep = scope
            .vm()
            .get_empty_str()
            .map_err(|_| scope.vm().make_range_error("oom"))?;
        return Ok(Value::from_string(ep));
    }
    let mut out = String::new();
    let sub_count = scope.slice_len(h_args).saturating_sub(1);
    for i in 0..len {
        let rv = scope.get(h_raw);
        let seg_v = crate::array_generic::elem_get(scope.vm(), rv, i)?;
        let seg = crate::coerce::to_string_val(scope.vm(), seg_v)?;
        out.push_str(&seg);
        if i + 1 < len && (i as usize) < sub_count {
            let sub_v = scope.slice_get(h_args, 1 + i as usize);
            let sub = crate::coerce::to_string_val(scope.vm(), sub_v)?;
            out.push_str(&sub);
        }
    }
    let sp = scope
        .vm()
        .alloc_str(&out)
        .map_err(|_| scope.vm().make_range_error("oom"))?;
    Ok(Value::from_string(sp))
}

pub fn string_is_well_formed(vm: &mut Vm, this_val: Value) -> Result<Value, Value> {
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("String.prototype.isWellFormed called on null or undefined"));
    }
    let s = crate::coerce::to_string_val(vm, this_val)?;
    let units: Vec<u16> = s.encode_utf16().collect();
    let mut i = 0;
    while i < units.len() {
        let u = units[i];
        if (0xD800..=0xDBFF).contains(&u) {
            if i + 1 >= units.len() || !(0xDC00..=0xDFFF).contains(&units[i + 1]) {
                return Ok(Value::FALSE);
            }
            i += 2;
        } else if (0xDC00..=0xDFFF).contains(&u) {
            return Ok(Value::FALSE);
        } else {
            i += 1;
        }
    }
    Ok(Value::TRUE)
}

pub fn string_to_well_formed(vm: &mut Vm, this_val: Value) -> Result<Value, Value> {
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("String.prototype.toWellFormed called on null or undefined"));
    }
    let s = crate::coerce::to_string_val(vm, this_val)?;
    let sp = vm.alloc_str(&s).map_err(|_| vm.make_range_error("oom"))?;
    Ok(Value::from_string(sp))
}

pub fn string_substr(
    vm: &mut Vm,
    this_val: Value,
    arg0: Value,
    arg1: Value,
) -> Result<Value, Value> {
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("String.prototype.substr called on null or undefined"));
    }
    let mut scope = vm.root_scope();
    let h_a0 = scope.root(arg0);
    let h_a1 = scope.root(arg1);
    let s = crate::coerce::to_string_val(scope.vm(), this_val)?;
    let units: Vec<u16> = s.encode_utf16().collect();
    let size = units.len() as i64;
    let a0 = scope.get(h_a0);
    let start_f = crate::coerce::to_number(scope.vm(), a0)?;
    let start_i = if start_f.is_nan() {
        0
    } else if start_f == f64::INFINITY {
        size
    } else if start_f == f64::NEG_INFINITY {
        0
    } else {
        start_f.trunc() as i64
    };
    let start = if start_i < 0 {
        (size + start_i).max(0)
    } else {
        start_i.min(size)
    } as usize;
    let a1 = scope.get(h_a1);
    let len_i = if a1.is_undefined() {
        size - start as i64
    } else {
        let lf = crate::coerce::to_number(scope.vm(), a1)?;
        if lf.is_nan() || lf <= 0.0 {
            0
        } else if lf == f64::INFINITY {
            size
        } else {
            lf.trunc() as i64
        }
    };
    let take = len_i.clamp(0, size - start as i64) as usize;
    let out = String::from_utf16_lossy(&units[start..start + take]);
    let sp = scope
        .vm()
        .alloc_str(&out)
        .map_err(|_| scope.vm().make_range_error("oom"))?;
    Ok(Value::from_string(sp))
}

pub fn string_repeat(vm: &mut Vm, this_val: Value, arg0: Value) -> Result<Value, Value> {
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("String.prototype.repeat called on null or undefined"));
    }
    let mut scope = vm.root_scope();
    let h_a0 = scope.root(arg0);
    let s = crate::coerce::to_string_val(scope.vm(), this_val)?;
    let a0 = scope.get(h_a0);
    let n = crate::coerce::to_number(scope.vm(), a0)?;
    if n < 0.0 || n.is_infinite() {
        return Err(scope.vm().make_range_error("Invalid count value"));
    }
    let count = if n.is_nan() {
        0usize
    } else {
        n.trunc() as usize
    };
    if !s.is_empty() && count.saturating_mul(s.len()) > 64 * 1024 * 1024 {
        return Err(scope.vm().make_range_error("Invalid string length"));
    }
    let repeated = s.repeat(count);
    let sp = scope
        .vm()
        .alloc_str(&repeated)
        .map_err(|_| scope.vm().make_range_error("oom"))?;
    Ok(Value::from_string(sp))
}

pub fn string_replace(
    vm: &mut Vm,
    this_val: Value,
    arg0: Value,
    arg1: Value,
) -> Result<Value, Value> {
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("String.prototype.replace called on null or undefined"));
    }
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let h_a0 = scope.root(arg0);
    let h_a1 = scope.root(arg1);
    if arg0.is_object()
        && let Some(rep_fn) = get_symbol_method(scope.vm(), arg0, crate::collections::SYM_REPLACE)?
    {
        let (a0, tv, a1) = (scope.get(h_a0), scope.get(h_this), scope.get(h_a1));
        return scope.vm().call_value(rep_fn, a0, &[tv, a1]);
    }
    let tv = scope.get(h_this);
    let s = crate::coerce::to_string_val(scope.vm(), tv)?;
    let a0 = scope.get(h_a0);
    let from = crate::coerce::to_string_val(scope.vm(), a0)?;
    let a1 = scope.get(h_a1);
    let res = if crate::proxy::is_callable(scope.vm_ref(), a1) {
        if let Some(byte_pos) = s.find(&from) {
            let utf16_pos = s[..byte_pos].encode_utf16().count() as f64;
            let m_s = scope
                .vm()
                .alloc_str(&from)
                .map_err(|_| scope.vm().make_range_error("oom"))?;
            let h_m = scope.root(Value::from_string(m_s));
            let f_s = scope
                .vm()
                .alloc_str(&s)
                .map_err(|_| scope.vm().make_range_error("oom"))?;
            let h_f = scope.root(Value::from_string(f_s));
            let (cb, mv, fv) = (scope.get(h_a1), scope.get(h_m), scope.get(h_f));
            let rep_v = scope.vm().call_value(
                cb,
                Value::UNDEFINED,
                &[mv, Value::from_f64(utf16_pos), fv],
            )?;
            let rep = crate::coerce::to_string_val(scope.vm(), rep_v)?;
            format!("{}{}{}", &s[..byte_pos], rep, &s[byte_pos + from.len()..])
        } else {
            s
        }
    } else {
        let to = crate::coerce::to_string_val(scope.vm(), a1)?;
        if let Some(bp) = s.find(&from) {
            let u_pos = s[..bp].encode_utf16().count();
            let sub = get_substitution_simple(
                &from.encode_utf16().collect::<Vec<_>>(),
                &s.encode_utf16().collect::<Vec<_>>(),
                u_pos,
                &to.encode_utf16().collect::<Vec<_>>(),
            );
            format!(
                "{}{}{}",
                &s[..bp],
                String::from_utf16_lossy(&sub),
                &s[bp + from.len()..]
            )
        } else {
            s
        }
    };
    let sp = scope
        .vm()
        .alloc_str(&res)
        .map_err(|_| scope.vm().make_range_error("oom"))?;
    Ok(Value::from_string(sp))
}

include!("string_ops_ext.rs");
