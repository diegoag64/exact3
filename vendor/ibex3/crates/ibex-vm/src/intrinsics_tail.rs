fn init_intrinsics_tail(vm: &mut Vm) -> Result<(), OutOfMemory> {
    // Proxy & Reflect
    vm.roots.intrinsics.proxy_ctor = alloc_native_fn(vm, BuiltinId::ProxyCtor as u32, "Proxy", 0)?;
    def_method(
        vm,
        vm.roots.intrinsics.proxy_ctor,
        "revocable",
        BuiltinId::ProxyRevocable,
    )?;

    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.reflect_obj = alloc_object_with_proto(vm, op, 16)?;
    for (n, id) in [
        ("get", BuiltinId::ReflectGet),
        ("set", BuiltinId::ReflectSet),
        ("has", BuiltinId::ReflectHas),
        ("deleteProperty", BuiltinId::ReflectDelete),
        ("apply", BuiltinId::ReflectApply),
        ("getPrototypeOf", BuiltinId::ReflectGetProto),
        ("ownKeys", BuiltinId::ReflectOwnKeys),
        ("construct", BuiltinId::ReflectConstruct),
        ("defineProperty", BuiltinId::ReflectDefineProp),
        ("getOwnPropertyDescriptor", BuiltinId::ReflectGetOwnPropDesc),
        ("isExtensible", BuiltinId::ReflectIsExtensible),
        ("preventExtensions", BuiltinId::ReflectPreventExtensions),
        ("setPrototypeOf", BuiltinId::ReflectSetProto),
    ] {
        def_method(vm, vm.roots.intrinsics.reflect_obj, n, id)?;
    }
    def_to_string_tag(vm, vm.roots.intrinsics.reflect_obj, "Reflect")?;

    // Errors
    let err_name = vm.alloc_ascii(b"Error")?;
    let ep = vm.roots.intrinsics.error_proto;
    def_val(vm, ep, "name", Value::from_string(err_name))?;
    let empty_str = vm.get_empty_str()?;
    let ep = vm.roots.intrinsics.error_proto;
    def_val(vm, ep, "message", Value::from_string(empty_str))?;
    let ep = vm.roots.intrinsics.error_proto;
    let empty_str = vm.roots.empty_str;
    def_val(vm, ep, "stack", Value::from_string(empty_str))?;
    let ep = vm.roots.intrinsics.error_proto;
    def_method(vm, ep, "toString", BuiltinId::ErrorToString)?;
    for (name, id, proto_field) in [
        ("Error", BuiltinId::ErrorCtor, 0),
        ("TypeError", BuiltinId::TypeErrorCtor, 1),
        ("RangeError", BuiltinId::RangeErrorCtor, 2),
        ("ReferenceError", BuiltinId::ReferenceErrorCtor, 3),
        ("SyntaxError", BuiltinId::SyntaxErrorCtor, 4),
    ] {
        let ctor = alloc_native_fn(vm, id as u32, name, 0)?;
        match proto_field {
            0 => {
                vm.roots.intrinsics.error_ctor = ctor;
                def_method(
                    vm,
                    vm.roots.intrinsics.error_ctor,
                    "captureStackTrace",
                    BuiltinId::ErrorCaptureStackTrace,
                )?;
                def_method(
                    vm,
                    vm.roots.intrinsics.error_ctor,
                    "isError",
                    BuiltinId::ErrorIsError,
                )?;
            }
            1 => vm.roots.intrinsics.type_error_ctor = ctor,
            2 => vm.roots.intrinsics.range_error_ctor = ctor,
            3 => vm.roots.intrinsics.reference_error_ctor = ctor,
            _ => vm.roots.intrinsics.syntax_error_ctor = ctor,
        }
        if proto_field != 0 {
            let sub_name = vm.alloc_ascii(name.as_bytes())?;
            let proto = match proto_field {
                1 => vm.roots.intrinsics.type_error_proto,
                2 => vm.roots.intrinsics.range_error_proto,
                3 => vm.roots.intrinsics.reference_error_proto,
                _ => vm.roots.intrinsics.syntax_error_proto,
            };
            def_val(vm, proto, "name", Value::from_string(sub_name))?;
            let empty = vm.alloc_ascii(b"")?;
            let proto = match proto_field {
                1 => vm.roots.intrinsics.type_error_proto,
                2 => vm.roots.intrinsics.range_error_proto,
                3 => vm.roots.intrinsics.reference_error_proto,
                _ => vm.roots.intrinsics.syntax_error_proto,
            };
            def_val(vm, proto, "message", Value::from_string(empty))?;
            let ctor_p = match proto_field {
                1 => vm.roots.intrinsics.type_error_ctor,
                2 => vm.roots.intrinsics.range_error_ctor,
                3 => vm.roots.intrinsics.reference_error_ctor,
                _ => vm.roots.intrinsics.syntax_error_ctor,
            };
            let ec = vm.roots.intrinsics.error_ctor;
            let _ = crate::object::set_prototype_of(vm, ctor_p, ec);
        }
        let (ctor_live, proto_live) = match proto_field {
            0 => (
                vm.roots.intrinsics.error_ctor,
                vm.roots.intrinsics.error_proto,
            ),
            1 => (
                vm.roots.intrinsics.type_error_ctor,
                vm.roots.intrinsics.type_error_proto,
            ),
            2 => (
                vm.roots.intrinsics.range_error_ctor,
                vm.roots.intrinsics.range_error_proto,
            ),
            3 => (
                vm.roots.intrinsics.reference_error_ctor,
                vm.roots.intrinsics.reference_error_proto,
            ),
            _ => (
                vm.roots.intrinsics.syntax_error_ctor,
                vm.roots.intrinsics.syntax_error_proto,
            ),
        };
        def_val(vm, ctor_live, "prototype", Value::from_object(proto_live))?;
    }
    // EvalError, URIError & AggregateError (subclasses of Error.prototype)
    for (name, id) in [
        ("EvalError", BuiltinId::EvalErrorCtor),
        ("URIError", BuiltinId::URIErrorCtor),
        ("AggregateError", BuiltinId::AggregateErrorCtor),
    ] {
        let ep = vm.roots.intrinsics.error_proto;
        let sub_proto = alloc_object_with_proto(vm, ep, 4)?;
        let r_sp = vm.push_root(Value::from_object(sub_proto));
        let sub_name = vm.alloc_ascii(name.as_bytes())?;
        def_val(
            vm,
            vm.root_at(r_sp).as_ptr().unwrap(),
            "name",
            Value::from_string(sub_name),
        )?;
        let empty = vm.alloc_ascii(b"")?;
        def_val(
            vm,
            vm.root_at(r_sp).as_ptr().unwrap(),
            "message",
            Value::from_string(empty),
        )?;
        let ctor = alloc_native_fn(vm, id as u32, name, 0)?;
        let r_ctor = vm.push_root(Value::from_object(ctor));
        let ec = vm.roots.intrinsics.error_ctor;
        let _ = crate::object::set_prototype_of(vm, vm.root_at(r_ctor).as_ptr().unwrap(), ec);
        let sp_val = vm.root_at(r_sp);
        def_val(
            vm,
            vm.root_at(r_ctor).as_ptr().unwrap(),
            "prototype",
            sp_val,
        )?;
        let ctor_val = vm.root_at(r_ctor);
        def_val(
            vm,
            vm.root_at(r_sp).as_ptr().unwrap(),
            "constructor",
            ctor_val,
        )?;
        let ctor_val = vm.root_at(r_ctor);
        def_val(vm, vm.roots.intrinsics.global_obj, name, ctor_val)?;
        vm.pop_roots(r_sp);
    }

    // TypedArrays & ArrayBuffer
    vm.roots.intrinsics.array_buffer_ctor =
        alloc_native_fn(vm, BuiltinId::ArrayBufferCtor as u32, "ArrayBuffer", 0)?;
    let abp = vm.roots.intrinsics.array_buffer_proto;
    def_val(
        vm,
        vm.roots.intrinsics.array_buffer_ctor,
        "prototype",
        Value::from_object(abp),
    )?;
    def_species_getter(vm, vm.roots.intrinsics.array_buffer_ctor)?;
    crate::typed_array_proto::init_typed_array_intrinsics(vm)?;

    // console (bound_cap selects ConsoleLevel: 0=Log, 1=Info, 2=Warn, 3=Error, 4=Debug)
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.console_obj = alloc_object_with_proto(vm, op, 8)?;
    for (name, level_cap) in [
        ("log", 0u32),
        ("info", 1),
        ("warn", 2),
        ("error", 3),
        ("debug", 4),
    ] {
        let f = alloc_native_fn(vm, BuiltinId::Print as u32, name, level_cap)?;
        let c = vm.roots.intrinsics.console_obj;
        def_val(vm, c, name, Value::from_object(f))?;
    }

    // Wire globalThis (capability-free: no fs, net, process, require, eval!)
    let gv = Value::from_object(vm.roots.intrinsics.global_obj);
    def_val(vm, vm.roots.intrinsics.global_obj, "globalThis", gv)?;
    def_val(
        vm,
        vm.roots.intrinsics.global_obj,
        "undefined",
        Value::UNDEFINED,
    )?;
    def_val(vm, vm.roots.intrinsics.global_obj, "NaN", Value::NAN)?;
    def_val(
        vm,
        vm.roots.intrinsics.global_obj,
        "Infinity",
        Value::from_f64(f64::INFINITY),
    )?;
    let v = Value::from_object(vm.roots.intrinsics.object_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "Object", v)?;
    let v = Value::from_object(vm.roots.intrinsics.function_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "Function", v)?;
    let v = Value::from_object(vm.roots.intrinsics.array_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "Array", v)?;
    let v = Value::from_object(vm.roots.intrinsics.string_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "String", v)?;
    let v = Value::from_object(vm.roots.intrinsics.number_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "Number", v)?;
    let v = Value::from_object(vm.roots.intrinsics.boolean_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "Boolean", v)?;
    let v = Value::from_object(vm.roots.intrinsics.math_obj);
    def_val(vm, vm.roots.intrinsics.global_obj, "Math", v)?;
    let v = Value::from_object(vm.roots.intrinsics.json_obj);
    def_val(vm, vm.roots.intrinsics.global_obj, "JSON", v)?;
    let v = Value::from_object(vm.roots.intrinsics.date_obj);
    def_val(vm, vm.roots.intrinsics.global_obj, "Date", v)?;
    let v = Value::from_object(vm.roots.intrinsics.error_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "Error", v)?;
    let v = Value::from_object(vm.roots.intrinsics.type_error_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "TypeError", v)?;
    let v = Value::from_object(vm.roots.intrinsics.range_error_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "RangeError", v)?;
    let v = Value::from_object(vm.roots.intrinsics.reference_error_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "ReferenceError", v)?;
    let v = Value::from_object(vm.roots.intrinsics.syntax_error_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "SyntaxError", v)?;
    let v = Value::from_object(vm.roots.intrinsics.array_buffer_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "ArrayBuffer", v)?;
    let v = Value::from_object(vm.roots.intrinsics.uint8_array_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "Uint8Array", v)?;
    let v = Value::from_object(vm.roots.intrinsics.int32_array_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "Int32Array", v)?;
    let v = Value::from_object(vm.roots.intrinsics.float64_array_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "Float64Array", v)?;
    let v = Value::from_object(vm.roots.intrinsics.regexp_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "RegExp", v)?;
    let v = Value::from_object(vm.roots.intrinsics.promise_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "Promise", v)?;
    let v = Value::from_object(vm.roots.intrinsics.map_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "Map", v)?;
    let v = Value::from_object(vm.roots.intrinsics.set_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "Set", v)?;
    let v = Value::from_object(vm.roots.intrinsics.weakmap_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "WeakMap", v)?;
    let v = Value::from_object(vm.roots.intrinsics.weakset_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "WeakSet", v)?;
    let v = Value::from_object(vm.roots.intrinsics.weakref_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "WeakRef", v)?;
    let v = Value::from_object(vm.roots.intrinsics.symbol_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "Symbol", v)?;
    let v = Value::from_object(vm.roots.intrinsics.bigint_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "BigInt", v)?;
    let v = Value::from_object(vm.roots.intrinsics.proxy_ctor);
    def_val(vm, vm.roots.intrinsics.global_obj, "Proxy", v)?;
    let v = Value::from_object(vm.roots.intrinsics.reflect_obj);
    def_val(vm, vm.roots.intrinsics.global_obj, "Reflect", v)?;
    def_method(
        vm,
        vm.roots.intrinsics.array_buffer_ctor,
        "isView",
        BuiltinId::ArrayBufferIsView,
    )?;
    for (n, id) in [
        ("queueMicrotask", BuiltinId::QueueMicrotask),
        ("encodeURI", BuiltinId::EncodeURI),
        ("decodeURI", BuiltinId::DecodeURI),
        ("encodeURIComponent", BuiltinId::EncodeURIComponent),
        ("decodeURIComponent", BuiltinId::DecodeURIComponent),
        ("structuredClone", BuiltinId::StructuredClone),
    ] {
        def_method(vm, vm.roots.intrinsics.global_obj, n, id)?;
    }
    def_method(vm, vm.roots.intrinsics.global_obj, "eval", BuiltinId::Eval)?;
    let v = Value::from_object(vm.roots.intrinsics.console_obj);
    def_val(vm, vm.roots.intrinsics.global_obj, "console", v)?;
    def_method(
        vm,
        vm.roots.intrinsics.global_obj,
        "print",
        BuiltinId::Print,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.global_obj,
        "__ibex_now_ms",
        BuiltinId::NowMs,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.global_obj,
        "parseInt",
        BuiltinId::ParseInt,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.global_obj,
        "parseFloat",
        BuiltinId::ParseFloat,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.global_obj,
        "isNaN",
        BuiltinId::GlobalIsNaN,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.global_obj,
        "isFinite",
        BuiltinId::GlobalIsFinite,
    )?;

    crate::dataview::init_dataview_intrinsics(vm)?;
    crate::web_apis::init_web_api_intrinsics(vm)?;
    crate::iterator_helpers::init_iterator_intrinsics(vm)?;
    crate::gen_proto::init_generator_intrinsics(vm)?;
    crate::regexp_proto::init_regexp_proto_extras(vm)?;
    crate::es_extras::init_es_extras(vm)?;

    // Wire non-enumerable `*.prototype.constructor` links per ES2024.
    for i in 0..25usize {
        let (p, c) = match i {
            0 => (
                vm.roots.intrinsics.object_proto,
                vm.roots.intrinsics.object_ctor,
            ),
            1 => (
                vm.roots.intrinsics.function_proto,
                vm.roots.intrinsics.function_ctor,
            ),
            2 => (
                vm.roots.intrinsics.array_proto,
                vm.roots.intrinsics.array_ctor,
            ),
            3 => (
                vm.roots.intrinsics.string_proto,
                vm.roots.intrinsics.string_ctor,
            ),
            4 => (
                vm.roots.intrinsics.number_proto,
                vm.roots.intrinsics.number_ctor,
            ),
            5 => (
                vm.roots.intrinsics.boolean_proto,
                vm.roots.intrinsics.boolean_ctor,
            ),
            6 => (vm.roots.intrinsics.date_proto, vm.roots.intrinsics.date_obj),
            7 => (
                vm.roots.intrinsics.regexp_proto,
                vm.roots.intrinsics.regexp_ctor,
            ),
            8 => (
                vm.roots.intrinsics.promise_proto,
                vm.roots.intrinsics.promise_ctor,
            ),
            9 => (vm.roots.intrinsics.map_proto, vm.roots.intrinsics.map_ctor),
            10 => (vm.roots.intrinsics.set_proto, vm.roots.intrinsics.set_ctor),
            11 => (
                vm.roots.intrinsics.weakmap_proto,
                vm.roots.intrinsics.weakmap_ctor,
            ),
            12 => (
                vm.roots.intrinsics.weakset_proto,
                vm.roots.intrinsics.weakset_ctor,
            ),
            13 => (
                vm.roots.intrinsics.weakref_proto,
                vm.roots.intrinsics.weakref_ctor,
            ),
            14 => (
                vm.roots.intrinsics.symbol_proto,
                vm.roots.intrinsics.symbol_ctor,
            ),
            15 => (
                vm.roots.intrinsics.bigint_proto,
                vm.roots.intrinsics.bigint_ctor,
            ),
            16 => (
                vm.roots.intrinsics.error_proto,
                vm.roots.intrinsics.error_ctor,
            ),
            17 => (
                vm.roots.intrinsics.type_error_proto,
                vm.roots.intrinsics.type_error_ctor,
            ),
            18 => (
                vm.roots.intrinsics.range_error_proto,
                vm.roots.intrinsics.range_error_ctor,
            ),
            19 => (
                vm.roots.intrinsics.reference_error_proto,
                vm.roots.intrinsics.reference_error_ctor,
            ),
            20 => (
                vm.roots.intrinsics.syntax_error_proto,
                vm.roots.intrinsics.syntax_error_ctor,
            ),
            21 => (
                vm.roots.intrinsics.array_buffer_proto,
                vm.roots.intrinsics.array_buffer_ctor,
            ),
            22 => (
                vm.roots.intrinsics.uint8_array_proto,
                vm.roots.intrinsics.uint8_array_ctor,
            ),
            23 => (
                vm.roots.intrinsics.int32_array_proto,
                vm.roots.intrinsics.int32_array_ctor,
            ),
            _ => (
                vm.roots.intrinsics.float64_array_proto,
                vm.roots.intrinsics.float64_array_ctor,
            ),
        };
        def_non_enum_val(vm, p, "constructor", Value::from_object(c))?;
    }

    #[cfg(feature = "intl")]
    crate::intl_bridge::init_intl_intrinsics(vm)?;

    // Pre-intern the 8 static `typeof` strings for zero-alloc inline `TypeOf`
    for (i, name) in [
        "undefined",
        "object",
        "boolean",
        "number",
        "string",
        "symbol",
        "bigint",
        "function",
    ]
    .into_iter()
    .enumerate()
    {
        vm.roots.intrinsics.typeof_strs[i] = vm.alloc_ascii(name.as_bytes())?;
    }
    Ok(())
}

/// Dispatch small ES2024 prototype / meta-property builtins (`Boolean.prototype.toString`,
/// `Function.prototype.toString`, and `new.target`).
pub(crate) fn dispatch_proto_misc(
    vm: &mut Vm,
    id: BuiltinId,
    this_val: Value,
    args: &[Value],
    bound_cap: u32,
) -> Result<Value, Value> {
    match id {
        BuiltinId::BooleanToString => {
            let b = this_val
                .as_bool()
                .or_else(|| crate::func_meta::unbox_primitive(vm, this_val).and_then(|v| v.as_bool()))
                .ok_or_else(|| vm.make_type_error("Boolean.prototype.toString requires a boolean"))?;
            let s = vm
                .alloc_ascii(if b { b"true" } else { b"false" })
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            Ok(Value::from_string(s))
        }
        BuiltinId::BoxedPrimValueOf => {
            if bound_cap == 7 {
                return crate::proxy_ops::builtin_symbol_description(vm, this_val);
            }
            let prim = if this_val.is_bool()
                || this_val.is_number()
                || this_val.is_string()
                || this_val.is_bigint()
                || this_val.is_symbol()
            {
                Some(this_val)
            } else {
                crate::func_meta::unbox_primitive(vm, this_val)
            };
            if let Some(u) = prim {
                let ok = match bound_cap {
                    1 => u.is_number(),
                    2 => u.is_string(),
                    3 => u.is_bool(),
                    4 | 6 => u.is_symbol(),
                    5 => u.is_bigint(),
                    _ => true,
                };
                if ok {
                    return Ok(u);
                }
            }
            Err(vm.make_type_error("valueOf requires a matching primitive or boxed wrapper"))
        }
        BuiltinId::ObjectProtoToLocaleString => {
            if this_val.is_null() || this_val.is_undefined() {
                return Err(vm.make_type_error("Cannot convert undefined or null to object"));
            }
            let mut scope = vm.root_scope();
            let h_this = scope.root(this_val);
            let a_ts = scope.vm().roots.atoms.intern("toString");
            let tv = scope.get(h_this);
            let m = crate::object::get_prop_result(scope.vm(), tv, a_ts, None)?;
            let tv = scope.get(h_this);
            scope.vm().call_value(m, tv, &[])
        }
        BuiltinId::ThrowTypeError => Err(vm.make_type_error(
            "'caller', 'callee', and 'arguments' properties may not be accessed on strict mode functions",
        )),
        BuiltinId::FunctionToString => {
            if !crate::proxy::is_callable(vm, this_val) {
                return Err(vm.make_type_error("Function.prototype.toString requires a function"));
            }
            let a_name = vm.wk.name;
            let nv = crate::object::get_prop_by_atom(vm, this_val, a_name);
            let raw_name = if nv.is_string() {
                unsafe { crate::string::heap_string_to_rust(vm.heap.cage_base(), nv.as_ptr().unwrap()) }
            } else {
                String::new()
            };
            let valid_id = !raw_name.is_empty()
                && !raw_name.starts_with('#')
                && raw_name
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
                && !raw_name.chars().next().unwrap().is_ascii_digit();
            let name = if valid_id { raw_name.as_str() } else { "" };
            let s = vm
                .alloc_str(&format!("function {name}() {{ [native code] }}"))
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            Ok(Value::from_string(s))
        }
        BuiltinId::GetNewTarget => {
            let allow_outer = args.first().copied().is_some_and(|v| v == Value::TRUE);
            let cur_fp = vm.state.fp as usize;
            let val = vm
                .construct_targets
                .last()
                .and_then(|&(fp, root_idx)| (allow_outer || fp == cur_fp).then(|| vm.root_at(root_idx)))
                .unwrap_or(Value::UNDEFINED);
            Ok(val)
        }
        BuiltinId::BigIntToString => {
            let prim = if this_val.is_bigint() {
                this_val
            } else if let Some(u) = crate::func_meta::unbox_primitive(vm, this_val)
                && u.is_bigint()
            {
                u
            } else {
                return Err(vm.make_type_error("BigInt.prototype.toString requires a BigInt"));
            };
            let arg0 = args.first().copied().unwrap_or(Value::UNDEFINED);
            let mut scope = vm.root_scope();
            let h_prim = scope.root(prim);
            let radix = if arg0.is_undefined() {
                10u32
            } else {
                let r = crate::coerce::to_number(scope.vm(), arg0)?;
                if !r.is_finite() {
                    return Err(scope.vm().make_range_error("toString() radix must be between 2 and 36"));
                }
                let ri = r.trunc();
                if !(2.0..=36.0).contains(&ri) {
                    return Err(scope.vm().make_range_error("toString() radix must be between 2 and 36"));
                }
                ri as u32
            };
            let bp = scope.get_ptr(h_prim);
            let s = crate::bigint::bigint_to_string(scope.vm_ref(), bp, radix);
            let p = scope.vm().alloc_str(&s).map_err(|_| scope.vm().make_range_error("oom"))?;
            Ok(Value::from_string(p))
        }
        BuiltinId::SymbolToString => {
            let prim = if this_val.is_symbol() {
                this_val
            } else if let Some(u) = crate::func_meta::unbox_primitive(vm, this_val)
                && u.is_symbol()
            {
                u
            } else {
                return Err(vm.make_type_error("Symbol.prototype.toString requires a Symbol"));
            };
            let s = vm.format_value(prim);
            let p = vm.alloc_str(&s).map_err(|_| vm.make_range_error("oom"))?;
            Ok(Value::from_string(p))
        }
        _ => Ok(Value::UNDEFINED),
    }
}
