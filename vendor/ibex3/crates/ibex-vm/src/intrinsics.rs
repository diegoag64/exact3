//! Realm intrinsic graph bootstrap (GC-stress-safe: always reads live roots from `vm.roots.intrinsics`).
//!

use crate::builtins::BuiltinId;
use crate::collections::{SYM_SPECIES, SYM_TO_PRIMITIVE, SYM_TO_STRING_TAG, symbol_to_prop_key};
use crate::descriptor::alloc_accessor_pair;
use crate::func_meta::put_own_prop_with_attrs;
use crate::object::{alloc_native_fn, alloc_object_with_proto};
use crate::shape::{PROP_ACCESSOR, PROP_CONFIGURABLE, PROP_WRITABLE};
use crate::vm::Vm;
use ibex_heap::OutOfMemory;
use ibex_value::{HeapPtr32, Value};

fn def_method(
    vm: &mut Vm,
    target: HeapPtr32,
    name: &str,
    id: BuiltinId,
) -> Result<(), OutOfMemory> {
    def_method_cap(vm, target, name, id, 0)
}

fn def_method_cap(
    vm: &mut Vm,
    target: HeapPtr32,
    name: &str,
    id: BuiltinId,
    cap: u32,
) -> Result<(), OutOfMemory> {
    let saved = vm.push_root(Value::from_object(target));
    let fn_ptr = alloc_native_fn(vm, id as u32, name, cap)?;
    let atom = vm.roots.atoms.intern(name);
    let t_live = vm.root_at(saved).as_ptr().unwrap();
    vm.pop_roots(saved);
    put_own_prop_with_attrs(
        vm,
        t_live,
        atom,
        Value::from_object(fn_ptr),
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )
}

fn def_const(vm: &mut Vm, target: HeapPtr32, name: &str, val: Value) -> Result<(), OutOfMemory> {
    let atom = vm.roots.atoms.intern(name);
    put_own_prop_with_attrs(vm, target, atom, val, 0)
}

fn def_species_getter(vm: &mut Vm, target: HeapPtr32) -> Result<(), OutOfMemory> {
    let saved = vm.push_root(Value::from_object(target));
    let getter = alloc_native_fn(
        vm,
        BuiltinId::TypedArrayProtoOp as u32,
        "get [Symbol.species]",
        crate::typed_array_proto::TA_GET_SPECIES,
    )?;
    let r_g = vm.push_root(Value::from_object(getter));
    let pair = alloc_accessor_pair(vm, vm.root_at(r_g), Value::UNDEFINED)?;
    let key = symbol_to_prop_key(SYM_SPECIES);
    let atom = vm.roots.atoms.intern(&key);
    let t_live = vm.root_at(saved).as_ptr().unwrap();
    vm.pop_roots(saved);
    put_own_prop_with_attrs(vm, t_live, atom, pair, PROP_ACCESSOR | PROP_CONFIGURABLE)
}

fn def_to_string_tag(vm: &mut Vm, target: HeapPtr32, tag: &str) -> Result<(), OutOfMemory> {
    let saved = vm.push_root(Value::from_object(target));
    let s = vm.alloc_ascii(tag.as_bytes())?;
    let key = symbol_to_prop_key(SYM_TO_STRING_TAG);
    let atom = vm.roots.atoms.intern(&key);
    let t_live = vm.root_at(saved).as_ptr().unwrap();
    vm.pop_roots(saved);
    put_own_prop_with_attrs(vm, t_live, atom, Value::from_string(s), PROP_CONFIGURABLE)
}

fn def_val(vm: &mut Vm, target: HeapPtr32, name: &str, val: Value) -> Result<(), OutOfMemory> {
    let atom = vm.roots.atoms.intern(name);
    let attrs = match name {
        "prototype" | "undefined" | "NaN" | "Infinity" => 0,
        _ => PROP_WRITABLE | PROP_CONFIGURABLE,
    };
    put_own_prop_with_attrs(vm, target, atom, val, attrs)
}

fn def_non_enum_val(
    vm: &mut Vm,
    target: HeapPtr32,
    name: &str,
    val: Value,
) -> Result<(), OutOfMemory> {
    let atom = vm.roots.atoms.intern(name);
    put_own_prop_with_attrs(vm, target, atom, val, PROP_WRITABLE | PROP_CONFIGURABLE)
}

/// Bootstrap all realm prototypes, constructors, and capability-free `globalThis`.
pub fn init_intrinsics(vm: &mut Vm) -> Result<(), OutOfMemory> {
    vm.roots.intrinsics.object_proto = alloc_object_with_proto(vm, HeapPtr32::NULL, 8)?;

    let fp_cell = alloc_native_fn(vm, BuiltinId::Noop as u32, "", 0)?;
    let op = vm.roots.intrinsics.object_proto;
    unsafe {
        let nf = vm.heap.ptr_to_raw(fp_cell) as *mut ibex_heap::NativeFnCell;
        (*nf).proto = op;
    }
    vm.heap.write_barrier_ptr(fp_cell, op);
    vm.roots.intrinsics.function_proto = fp_cell;
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.array_proto = alloc_object_with_proto(vm, op, 24)?;
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.string_proto = alloc_object_with_proto(vm, op, 16)?;
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.number_proto = alloc_object_with_proto(vm, op, 4)?;
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.boolean_proto = alloc_object_with_proto(vm, op, 4)?;

    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.error_proto = alloc_object_with_proto(vm, op, 4)?;
    let ep = vm.roots.intrinsics.error_proto;
    vm.roots.intrinsics.type_error_proto = alloc_object_with_proto(vm, ep, 4)?;
    let ep = vm.roots.intrinsics.error_proto;
    vm.roots.intrinsics.range_error_proto = alloc_object_with_proto(vm, ep, 4)?;
    let ep = vm.roots.intrinsics.error_proto;
    vm.roots.intrinsics.reference_error_proto = alloc_object_with_proto(vm, ep, 4)?;
    let ep = vm.roots.intrinsics.error_proto;
    vm.roots.intrinsics.syntax_error_proto = alloc_object_with_proto(vm, ep, 4)?;

    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.array_buffer_proto = alloc_object_with_proto(vm, op, 4)?;
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.uint8_array_proto = alloc_object_with_proto(vm, op, 4)?;
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.int32_array_proto = alloc_object_with_proto(vm, op, 4)?;
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.float64_array_proto = alloc_object_with_proto(vm, op, 4)?;
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.regexp_proto = alloc_object_with_proto(vm, op, 8)?;
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.promise_proto = alloc_object_with_proto(vm, op, 4)?;
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.map_proto = alloc_object_with_proto(vm, op, 12)?;
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.set_proto = alloc_object_with_proto(vm, op, 12)?;
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.weakmap_proto = alloc_object_with_proto(vm, op, 8)?;
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.weakset_proto = alloc_object_with_proto(vm, op, 8)?;
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.weakref_proto = alloc_object_with_proto(vm, op, 4)?;
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.symbol_proto = alloc_object_with_proto(vm, op, 4)?;
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.bigint_proto = alloc_object_with_proto(vm, op, 4)?;
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.date_proto = alloc_object_with_proto(vm, op, 8)?;

    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.global_obj = alloc_object_with_proto(vm, op, 64)?;

    // Object.prototype & Object
    def_method(
        vm,
        vm.roots.intrinsics.object_proto,
        "hasOwnProperty",
        BuiltinId::ObjectProtoHasOwn,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.object_proto,
        "propertyIsEnumerable",
        BuiltinId::ObjectProtoPropIsEnumerable,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.object_proto,
        "isPrototypeOf",
        BuiltinId::ObjectProtoIsPrototypeOf,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.object_proto,
        "toString",
        BuiltinId::ObjectProtoToString,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.object_proto,
        "toLocaleString",
        BuiltinId::ObjectProtoToLocaleString,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.object_proto,
        "valueOf",
        BuiltinId::ReturnThis,
    )?;
    vm.roots.intrinsics.object_ctor =
        alloc_native_fn(vm, BuiltinId::ObjectCtor as u32, "Object", 0)?;
    let op = vm.roots.intrinsics.object_proto;
    def_val(
        vm,
        vm.roots.intrinsics.object_ctor,
        "prototype",
        Value::from_object(op),
    )?;
    for (n, id) in [
        ("keys", BuiltinId::ObjectKeys),
        ("values", BuiltinId::ObjectValues),
        ("entries", BuiltinId::ObjectEntries),
        ("assign", BuiltinId::ObjectAssign),
        ("create", BuiltinId::ObjectCreate),
        ("freeze", BuiltinId::ObjectFreeze),
        ("isFrozen", BuiltinId::ObjectIsFrozen),
        ("getPrototypeOf", BuiltinId::ObjectGetProto),
        ("setPrototypeOf", BuiltinId::ObjectSetProto),
        ("hasOwn", BuiltinId::ObjectHasOwn),
        ("is", BuiltinId::ObjectIs),
        ("defineProperty", BuiltinId::ObjectDefineProp),
        ("defineProperties", BuiltinId::ObjectDefineProps),
        ("getOwnPropertyDescriptor", BuiltinId::ObjectGetOwnPropDesc),
        (
            "getOwnPropertyDescriptors",
            BuiltinId::ObjectGetOwnPropDescs,
        ),
        ("getOwnPropertyNames", BuiltinId::ObjectGetOwnPropNames),
        ("getOwnPropertySymbols", BuiltinId::ObjectGetOwnPropSymbols),
        ("fromEntries", BuiltinId::ObjectFromEntries),
        ("seal", BuiltinId::ObjectSeal),
        ("isSealed", BuiltinId::ObjectIsSealed),
        ("preventExtensions", BuiltinId::ObjectPreventExtensions),
        ("isExtensible", BuiltinId::ObjectIsExtensible),
        ("groupBy", BuiltinId::ObjectGroupBy),
    ] {
        def_method(vm, vm.roots.intrinsics.object_ctor, n, id)?;
    }

    // Function.prototype & Function
    def_method(
        vm,
        vm.roots.intrinsics.function_proto,
        "call",
        BuiltinId::FunctionCall,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.function_proto,
        "apply",
        BuiltinId::FunctionApply,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.function_proto,
        "bind",
        BuiltinId::FunctionBind,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.function_proto,
        "toString",
        BuiltinId::FunctionToString,
    )?;
    {
        let hi_fn = alloc_native_fn(
            vm,
            BuiltinId::ObjectProtoIsPrototypeOf as u32,
            "[Symbol.hasInstance]",
            1,
        )?;
        let hi_key = symbol_to_prop_key(crate::collections::SYM_HAS_INSTANCE);
        let a_hi = vm.roots.atoms.intern(&hi_key);
        put_own_prop_with_attrs(
            vm,
            vm.roots.intrinsics.function_proto,
            a_hi,
            Value::from_object(hi_fn),
            0,
        )?;
    }
    {
        let thrower = alloc_native_fn(vm, BuiltinId::ThrowTypeError as u32, "", 0)?;
        let tv = Value::from_object(thrower);
        let r_t = vm.push_root(tv);
        let pair = crate::descriptor::alloc_accessor_pair(vm, vm.root_at(r_t), vm.root_at(r_t))?;
        let r_p = vm.push_root(pair);
        for k in ["caller", "arguments"] {
            let a = vm.roots.atoms.intern(k);
            put_own_prop_with_attrs(
                vm,
                vm.roots.intrinsics.function_proto,
                a,
                vm.root_at(r_p),
                PROP_ACCESSOR | PROP_CONFIGURABLE,
            )?;
        }
        vm.pop_roots(r_t);
    }
    vm.roots.intrinsics.function_ctor =
        alloc_native_fn(vm, BuiltinId::FunctionCtor as u32, "Function", 0)?;
    let fp = vm.roots.intrinsics.function_proto;
    def_val(
        vm,
        vm.roots.intrinsics.function_ctor,
        "prototype",
        Value::from_object(fp),
    )?;

    // Array.prototype & Array
    {
        let a_len = vm.wk.length;
        put_own_prop_with_attrs(
            vm,
            vm.roots.intrinsics.array_proto,
            a_len,
            Value::from_f64(0.0),
            PROP_WRITABLE,
        )?;
    }
    for (n, id) in [
        ("push", BuiltinId::ArrayPush),
        ("pop", BuiltinId::ArrayPop),
        ("shift", BuiltinId::ArrayShift),
        ("slice", BuiltinId::ArraySlice),
        ("join", BuiltinId::ArrayJoin),
        ("indexOf", BuiltinId::ArrayIndexOf),
        ("includes", BuiltinId::ArrayIncludes),
        ("map", BuiltinId::ArrayMap),
        ("filter", BuiltinId::ArrayFilter),
        ("reduce", BuiltinId::ArrayReduce),
        ("forEach", BuiltinId::ArrayForEach),
        ("some", BuiltinId::ArraySome),
        ("every", BuiltinId::ArrayEvery),
        ("find", BuiltinId::ArrayFind),
        ("concat", BuiltinId::ArrayConcat),
        ("reverse", BuiltinId::ArrayReverse),
        ("fill", BuiltinId::ArrayFill),
        ("sort", BuiltinId::ArraySort),
        ("unshift", BuiltinId::ArrayUnshift),
        ("splice", BuiltinId::ArraySplice),
        ("flat", BuiltinId::ArrayFlat),
        ("flatMap", BuiltinId::ArrayFlatMap),
        ("findIndex", BuiltinId::ArrayFindIndex),
        ("findLast", BuiltinId::ArrayFindLast),
        ("findLastIndex", BuiltinId::ArrayFindLastIndex),
        ("at", BuiltinId::ArrayAt),
        ("toReversed", BuiltinId::ArrayToReversed),
        ("toSorted", BuiltinId::ArrayToSorted),
        ("toSpliced", BuiltinId::ArrayToSpliced),
        ("with", BuiltinId::ArrayWith),
        ("reduceRight", BuiltinId::ArrayReduceRight),
        ("values", BuiltinId::ArrayValues),
        ("keys", BuiltinId::ArrayKeys),
        ("entries", BuiltinId::ArrayEntries),
        ("copyWithin", BuiltinId::ArrayCopyWithin),
        ("lastIndexOf", BuiltinId::ArrayLastIndexOf),
        ("toString", BuiltinId::ArrayToString),
        ("toLocaleString", BuiltinId::ArrayToLocaleString),
    ] {
        def_method(vm, vm.roots.intrinsics.array_proto, n, id)?;
    }
    let iter_sym_key = crate::collections::symbol_to_prop_key(crate::collections::SYM_ITERATOR);
    {
        let a_vals = vm.roots.atoms.intern("values");
        let vals_fn = crate::object::get_prop_by_atom(
            vm,
            Value::from_object(vm.roots.intrinsics.array_proto),
            a_vals,
        );
        def_non_enum_val(vm, vm.roots.intrinsics.array_proto, &iter_sym_key, vals_fn)?;
    }
    {
        let unscop = alloc_object_with_proto(vm, HeapPtr32::NULL, 16)?;
        let r_un = vm.push_root(Value::from_object(unscop));
        for k in [
            "at",
            "copyWithin",
            "entries",
            "fill",
            "find",
            "findIndex",
            "findLast",
            "findLastIndex",
            "flat",
            "flatMap",
            "includes",
            "keys",
            "toReversed",
            "toSorted",
            "toSpliced",
            "values",
        ] {
            let a = vm.roots.atoms.intern(k);
            crate::object::put_own_prop_unchecked(
                vm,
                vm.root_at(r_un).as_ptr().unwrap(),
                a,
                Value::TRUE,
            )?;
        }
        let un_val = vm.root_at(r_un);
        vm.pop_roots(r_un);
        let un_key = crate::collections::symbol_to_prop_key(crate::collections::SYM_UNSCOPABLES);
        let un_atom = vm.roots.atoms.intern(&un_key);
        put_own_prop_with_attrs(
            vm,
            vm.roots.intrinsics.array_proto,
            un_atom,
            un_val,
            PROP_CONFIGURABLE,
        )?;
    }
    vm.roots.intrinsics.array_ctor = alloc_native_fn(vm, BuiltinId::ArrayCtor as u32, "Array", 0)?;
    let ap = vm.roots.intrinsics.array_proto;
    def_val(
        vm,
        vm.roots.intrinsics.array_ctor,
        "prototype",
        Value::from_object(ap),
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.array_ctor,
        "isArray",
        BuiltinId::ArrayIsArray,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.array_ctor,
        "from",
        BuiltinId::ArrayFrom,
    )?;
    def_method(vm, vm.roots.intrinsics.array_ctor, "of", BuiltinId::ArrayOf)?;
    def_species_getter(vm, vm.roots.intrinsics.array_ctor)?;

    // String.prototype & String
    for (n, id) in [
        ("slice", BuiltinId::StringSlice),
        ("substring", BuiltinId::StringSubstring),
        ("indexOf", BuiltinId::StringIndexOf),
        ("lastIndexOf", BuiltinId::StringLastIndexOf),
        ("includes", BuiltinId::StringIncludes),
        ("startsWith", BuiltinId::StringStartsWith),
        ("endsWith", BuiltinId::StringEndsWith),
        ("split", BuiltinId::StringSplit),
        ("trim", BuiltinId::StringTrim),
        ("trimStart", BuiltinId::StringTrimStart),
        ("trimEnd", BuiltinId::StringTrimEnd),
        ("padStart", BuiltinId::StringPadStart),
        ("padEnd", BuiltinId::StringPadEnd),
        ("toLowerCase", BuiltinId::StringToLower),
        ("toUpperCase", BuiltinId::StringToUpper),
        ("toLocaleLowerCase", BuiltinId::StringToLower),
        ("toLocaleUpperCase", BuiltinId::StringToUpper),
        ("charAt", BuiltinId::StringCharAt),
        ("charCodeAt", BuiltinId::StringCharCodeAt),
        ("codePointAt", BuiltinId::StringCodePointAt),
        ("at", BuiltinId::StringAt),
        ("repeat", BuiltinId::StringRepeat),
        ("replace", BuiltinId::StringReplace),
        ("replaceAll", BuiltinId::StringReplaceAll),
        ("concat", BuiltinId::StringConcat),
        ("match", BuiltinId::StringMatch),
        ("matchAll", BuiltinId::StringMatchAll),
        ("search", BuiltinId::StringSearch),
        ("localeCompare", BuiltinId::StringLocaleCompare),
        ("isWellFormed", BuiltinId::StringIsWellFormed),
        ("toWellFormed", BuiltinId::StringToWellFormed),
        ("substr", BuiltinId::StringSubstr),
    ] {
        def_method(vm, vm.roots.intrinsics.string_proto, n, id)?;
    }
    def_method_cap(
        vm,
        vm.roots.intrinsics.string_proto,
        "toString",
        BuiltinId::BoxedPrimValueOf,
        2,
    )?;
    def_method_cap(
        vm,
        vm.roots.intrinsics.string_proto,
        "valueOf",
        BuiltinId::BoxedPrimValueOf,
        2,
    )?;
    // Annex B aliases: trimLeft === trimStart, trimRight === trimEnd
    {
        let a_ts = vm.roots.atoms.intern("trimStart");
        let a_te = vm.roots.atoms.intern("trimEnd");
        let ts_v = crate::object::get_prop_by_atom(
            vm,
            Value::from_object(vm.roots.intrinsics.string_proto),
            a_ts,
        );
        def_non_enum_val(vm, vm.roots.intrinsics.string_proto, "trimLeft", ts_v)?;
        let te_v = crate::object::get_prop_by_atom(
            vm,
            Value::from_object(vm.roots.intrinsics.string_proto),
            a_te,
        );
        def_non_enum_val(vm, vm.roots.intrinsics.string_proto, "trimRight", te_v)?;
    }
    {
        let f = alloc_native_fn(vm, BuiltinId::StringIterator as u32, "[Symbol.iterator]", 0)?;
        let a = vm.roots.atoms.intern(&iter_sym_key);
        put_own_prop_with_attrs(
            vm,
            vm.roots.intrinsics.string_proto,
            a,
            Value::from_object(f),
            PROP_WRITABLE | PROP_CONFIGURABLE,
        )?;
    }
    {
        let empty = vm.alloc_str("")?;
        let box_atom = vm.roots.atoms.intern(crate::func_meta::PRIM_BOX_KEY);
        put_own_prop_with_attrs(
            vm,
            vm.roots.intrinsics.string_proto,
            box_atom,
            Value::from_string(empty),
            0,
        )?;
        let len_atom = vm.wk.length;
        put_own_prop_with_attrs(
            vm,
            vm.roots.intrinsics.string_proto,
            len_atom,
            Value::from_f64(0.0),
            0,
        )?;
    }
    vm.roots.intrinsics.string_ctor =
        alloc_native_fn(vm, BuiltinId::StringCtor as u32, "String", 0)?;
    let sp = vm.roots.intrinsics.string_proto;
    def_val(
        vm,
        vm.roots.intrinsics.string_ctor,
        "prototype",
        Value::from_object(sp),
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.string_ctor,
        "fromCharCode",
        BuiltinId::StringFromCharCode,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.string_ctor,
        "fromCodePoint",
        BuiltinId::StringFromCodePoint,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.string_ctor,
        "raw",
        BuiltinId::StringRaw,
    )?;

    // Number & Boolean
    def_method(
        vm,
        vm.roots.intrinsics.number_proto,
        "toFixed",
        BuiltinId::NumberToFixed,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.number_proto,
        "toString",
        BuiltinId::NumberToString,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.number_proto,
        "toLocaleString",
        BuiltinId::NumberToLocaleString,
    )?;
    def_method_cap(
        vm,
        vm.roots.intrinsics.number_proto,
        "valueOf",
        BuiltinId::BoxedPrimValueOf,
        1,
    )?;
    {
        let box_atom = vm.roots.atoms.intern(crate::func_meta::PRIM_BOX_KEY);
        put_own_prop_with_attrs(
            vm,
            vm.roots.intrinsics.number_proto,
            box_atom,
            Value::from_f64(0.0),
            0,
        )?;
    }
    vm.roots.intrinsics.number_ctor =
        alloc_native_fn(vm, BuiltinId::NumberCtor as u32, "Number", 0)?;
    let np = vm.roots.intrinsics.number_proto;
    def_val(
        vm,
        vm.roots.intrinsics.number_ctor,
        "prototype",
        Value::from_object(np),
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.number_ctor,
        "isNaN",
        BuiltinId::NumberIsNaN,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.number_ctor,
        "isFinite",
        BuiltinId::NumberIsFinite,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.number_ctor,
        "isInteger",
        BuiltinId::NumberIsInteger,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.number_ctor,
        "isSafeInteger",
        BuiltinId::NumberIsSafeInteger,
    )?;
    def_const(
        vm,
        vm.roots.intrinsics.number_ctor,
        "MAX_SAFE_INTEGER",
        Value::from_f64(9_007_199_254_740_991.0),
    )?;
    def_const(
        vm,
        vm.roots.intrinsics.number_ctor,
        "MIN_SAFE_INTEGER",
        Value::from_f64(-9_007_199_254_740_991.0),
    )?;
    def_const(
        vm,
        vm.roots.intrinsics.number_ctor,
        "MAX_VALUE",
        Value::from_f64(f64::MAX),
    )?;
    def_const(
        vm,
        vm.roots.intrinsics.number_ctor,
        "MIN_VALUE",
        Value::from_f64(5e-324),
    )?;
    def_const(
        vm,
        vm.roots.intrinsics.number_ctor,
        "EPSILON",
        Value::from_f64(f64::EPSILON),
    )?;
    def_const(vm, vm.roots.intrinsics.number_ctor, "NaN", Value::NAN)?;
    def_const(
        vm,
        vm.roots.intrinsics.number_ctor,
        "POSITIVE_INFINITY",
        Value::from_f64(f64::INFINITY),
    )?;
    def_const(
        vm,
        vm.roots.intrinsics.number_ctor,
        "NEGATIVE_INFINITY",
        Value::from_f64(f64::NEG_INFINITY),
    )?;

    def_method(
        vm,
        vm.roots.intrinsics.boolean_proto,
        "toString",
        BuiltinId::BooleanToString,
    )?;
    def_method_cap(
        vm,
        vm.roots.intrinsics.boolean_proto,
        "valueOf",
        BuiltinId::BoxedPrimValueOf,
        3,
    )?;
    {
        let box_atom = vm.roots.atoms.intern(crate::func_meta::PRIM_BOX_KEY);
        put_own_prop_with_attrs(
            vm,
            vm.roots.intrinsics.boolean_proto,
            box_atom,
            Value::FALSE,
            0,
        )?;
    }
    vm.roots.intrinsics.boolean_ctor =
        alloc_native_fn(vm, BuiltinId::BooleanCtor as u32, "Boolean", 0)?;
    let bp = vm.roots.intrinsics.boolean_proto;
    def_val(
        vm,
        vm.roots.intrinsics.boolean_ctor,
        "prototype",
        Value::from_object(bp),
    )?;

    // Math
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.math_obj = alloc_object_with_proto(vm, op, 20)?;
    for (n, id) in [
        ("abs", BuiltinId::MathAbs),
        ("floor", BuiltinId::MathFloor),
        ("ceil", BuiltinId::MathCeil),
        ("round", BuiltinId::MathRound),
        ("trunc", BuiltinId::MathTrunc),
        ("min", BuiltinId::MathMin),
        ("max", BuiltinId::MathMax),
        ("sqrt", BuiltinId::MathSqrt),
        ("pow", BuiltinId::MathPow),
        ("sin", BuiltinId::MathSin),
        ("cos", BuiltinId::MathCos),
        ("log", BuiltinId::MathLog),
        ("exp", BuiltinId::MathExp),
        ("imul", BuiltinId::MathImul),
        ("clz32", BuiltinId::MathClz32),
        ("random", BuiltinId::MathRandom),
        ("tan", BuiltinId::MathTan),
        ("asin", BuiltinId::MathAsin),
        ("acos", BuiltinId::MathAcos),
        ("atan", BuiltinId::MathAtan),
        ("atan2", BuiltinId::MathAtan2),
        ("log2", BuiltinId::MathLog2),
        ("log10", BuiltinId::MathLog10),
        ("cbrt", BuiltinId::MathCbrt),
        ("sign", BuiltinId::MathSign),
        ("hypot", BuiltinId::MathHypot),
    ] {
        def_method(vm, vm.roots.intrinsics.math_obj, n, id)?;
    }
    for (n, cap) in [
        ("expm1", 0u32),
        ("log1p", 1),
        ("sinh", 2),
        ("cosh", 3),
        ("tanh", 4),
        ("asinh", 5),
        ("acosh", 6),
        ("atanh", 7),
        ("fround", 8),
    ] {
        def_method_cap(
            vm,
            vm.roots.intrinsics.math_obj,
            n,
            BuiltinId::MathExtra,
            cap,
        )?;
    }
    def_const(
        vm,
        vm.roots.intrinsics.math_obj,
        "PI",
        Value::from_f64(core::f64::consts::PI),
    )?;
    def_const(
        vm,
        vm.roots.intrinsics.math_obj,
        "E",
        Value::from_f64(core::f64::consts::E),
    )?;
    def_const(
        vm,
        vm.roots.intrinsics.math_obj,
        "LN2",
        Value::from_f64(core::f64::consts::LN_2),
    )?;
    def_const(
        vm,
        vm.roots.intrinsics.math_obj,
        "LN10",
        Value::from_f64(core::f64::consts::LN_10),
    )?;
    def_const(
        vm,
        vm.roots.intrinsics.math_obj,
        "LOG2E",
        Value::from_f64(core::f64::consts::LOG2_E),
    )?;
    def_const(
        vm,
        vm.roots.intrinsics.math_obj,
        "LOG10E",
        Value::from_f64(core::f64::consts::LOG10_E),
    )?;
    def_const(
        vm,
        vm.roots.intrinsics.math_obj,
        "SQRT1_2",
        Value::from_f64(core::f64::consts::FRAC_1_SQRT_2),
    )?;
    def_const(
        vm,
        vm.roots.intrinsics.math_obj,
        "SQRT2",
        Value::from_f64(core::f64::consts::SQRT_2),
    )?;
    def_to_string_tag(vm, vm.roots.intrinsics.math_obj, "Math")?;

    // JSON
    let op = vm.roots.intrinsics.object_proto;
    vm.roots.intrinsics.json_obj = alloc_object_with_proto(vm, op, 4)?;
    def_method(
        vm,
        vm.roots.intrinsics.json_obj,
        "parse",
        BuiltinId::JsonParse,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.json_obj,
        "stringify",
        BuiltinId::JsonStringify,
    )?;
    def_to_string_tag(vm, vm.roots.intrinsics.json_obj, "JSON")?;

    // Date constructor & prototype
    for (n, id) in [
        ("getTime", BuiltinId::DateGetTime),
        ("valueOf", BuiltinId::DateGetTime),
        ("getUTCFullYear", BuiltinId::DateGetUtcFullYear),
        ("getUTCMonth", BuiltinId::DateGetUtcMonth),
        ("getUTCDate", BuiltinId::DateGetUtcDate),
        ("getUTCDay", BuiltinId::DateGetUtcDay),
        ("getUTCHours", BuiltinId::DateGetUtcHours),
        ("getUTCMinutes", BuiltinId::DateGetUtcMinutes),
        ("getUTCSeconds", BuiltinId::DateGetUtcSeconds),
        ("getUTCMilliseconds", BuiltinId::DateGetUtcMilliseconds),
        ("getFullYear", BuiltinId::DateGetFullYear),
        ("getMonth", BuiltinId::DateGetMonth),
        ("getDate", BuiltinId::DateGetDate),
        ("getDay", BuiltinId::DateGetDay),
        ("getHours", BuiltinId::DateGetHours),
        ("getMinutes", BuiltinId::DateGetMinutes),
        ("getSeconds", BuiltinId::DateGetSeconds),
        ("getMilliseconds", BuiltinId::DateGetMilliseconds),
        ("getTimezoneOffset", BuiltinId::DateGetTimezoneOffset),
        ("setTime", BuiltinId::DateSetTime),
        ("setUTCMilliseconds", BuiltinId::DateSetUtcMilliseconds),
        ("setUTCSeconds", BuiltinId::DateSetUtcSeconds),
        ("setUTCMinutes", BuiltinId::DateSetUtcMinutes),
        ("setUTCHours", BuiltinId::DateSetUtcHours),
        ("setUTCDate", BuiltinId::DateSetUtcDate),
        ("setUTCMonth", BuiltinId::DateSetUtcMonth),
        ("setUTCFullYear", BuiltinId::DateSetUtcFullYear),
        ("setMilliseconds", BuiltinId::DateSetMilliseconds),
        ("setSeconds", BuiltinId::DateSetSeconds),
        ("setMinutes", BuiltinId::DateSetMinutes),
        ("setHours", BuiltinId::DateSetHours),
        ("setDate", BuiltinId::DateSetDate),
        ("setMonth", BuiltinId::DateSetMonth),
        ("setFullYear", BuiltinId::DateSetFullYear),
        ("toISOString", BuiltinId::DateToISOString),
        ("toUTCString", BuiltinId::DateToUtcString),
        ("toDateString", BuiltinId::DateToDateString),
        ("toTimeString", BuiltinId::DateToTimeString),
        ("toString", BuiltinId::DateToString),
        ("toJSON", BuiltinId::DateToJson),
        ("toLocaleString", BuiltinId::DateToLocaleString),
        ("toLocaleDateString", BuiltinId::DateToLocaleDateString),
        ("toLocaleTimeString", BuiltinId::DateToLocaleTimeString),
    ] {
        def_method(vm, vm.roots.intrinsics.date_proto, n, id)?;
    }
    {
        let fn_ptr = alloc_native_fn(
            vm,
            BuiltinId::DateToPrimitive as u32,
            "[Symbol.toPrimitive]",
            0,
        )?;
        let key = symbol_to_prop_key(SYM_TO_PRIMITIVE);
        let atom = vm.roots.atoms.intern(&key);
        let dp = vm.roots.intrinsics.date_proto;
        put_own_prop_with_attrs(vm, dp, atom, Value::from_object(fn_ptr), PROP_CONFIGURABLE)?;
    }
    vm.roots.intrinsics.date_obj = alloc_native_fn(vm, BuiltinId::DateCtor as u32, "Date", 0)?;
    let dp = vm.roots.intrinsics.date_proto;
    def_val(
        vm,
        vm.roots.intrinsics.date_obj,
        "prototype",
        Value::from_object(dp),
    )?;
    def_method(vm, vm.roots.intrinsics.date_obj, "now", BuiltinId::DateNow)?;
    def_method(vm, vm.roots.intrinsics.date_obj, "UTC", BuiltinId::DateUtc)?;
    def_method(
        vm,
        vm.roots.intrinsics.date_obj,
        "parse",
        BuiltinId::DateParse,
    )?;

    // RegExp
    def_method(
        vm,
        vm.roots.intrinsics.regexp_proto,
        "exec",
        BuiltinId::RegExpExec,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.regexp_proto,
        "test",
        BuiltinId::RegExpTest,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.regexp_proto,
        "toString",
        BuiltinId::RegExpToString,
    )?;
    vm.roots.intrinsics.regexp_ctor =
        alloc_native_fn(vm, BuiltinId::RegExpCtor as u32, "RegExp", 0)?;
    let rp = vm.roots.intrinsics.regexp_proto;
    def_val(
        vm,
        vm.roots.intrinsics.regexp_ctor,
        "prototype",
        Value::from_object(rp),
    )?;
    def_species_getter(vm, vm.roots.intrinsics.regexp_ctor)?;

    // Promise
    def_method(
        vm,
        vm.roots.intrinsics.promise_proto,
        "then",
        BuiltinId::PromiseThen,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.promise_proto,
        "catch",
        BuiltinId::PromiseCatch,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.promise_proto,
        "finally",
        BuiltinId::PromiseFinally,
    )?;
    def_to_string_tag(vm, vm.roots.intrinsics.promise_proto, "Promise")?;
    vm.roots.intrinsics.promise_ctor =
        alloc_native_fn(vm, BuiltinId::PromiseCtor as u32, "Promise", 0)?;
    let pp = vm.roots.intrinsics.promise_proto;
    def_val(
        vm,
        vm.roots.intrinsics.promise_ctor,
        "prototype",
        Value::from_object(pp),
    )?;
    def_species_getter(vm, vm.roots.intrinsics.promise_ctor)?;
    for (n, id) in [
        ("resolve", BuiltinId::PromiseResolve),
        ("reject", BuiltinId::PromiseReject),
        ("all", BuiltinId::PromiseAll),
        ("race", BuiltinId::PromiseRace),
        ("allSettled", BuiltinId::PromiseAllSettled),
        ("any", BuiltinId::PromiseAny),
        ("withResolvers", BuiltinId::PromiseWithResolvers),
    ] {
        def_method(vm, vm.roots.intrinsics.promise_ctor, n, id)?;
    }

    // Map / Set / WeakMap / WeakSet
    for (n, id) in [
        ("get", BuiltinId::MapGet),
        ("set", BuiltinId::MapSet),
        ("has", BuiltinId::MapHas),
        ("delete", BuiltinId::MapDelete),
        ("clear", BuiltinId::MapClear),
        ("forEach", BuiltinId::MapForEach),
        ("keys", BuiltinId::MapKeys),
        ("values", BuiltinId::MapValues),
        ("entries", BuiltinId::MapEntries),
    ] {
        def_method(vm, vm.roots.intrinsics.map_proto, n, id)?;
    }
    {
        let a_ent = vm.roots.atoms.intern("entries");
        let ent_fn = crate::object::get_prop_by_atom(
            vm,
            Value::from_object(vm.roots.intrinsics.map_proto),
            a_ent,
        );
        def_non_enum_val(vm, vm.roots.intrinsics.map_proto, &iter_sym_key, ent_fn)?;
        let sz_g = alloc_native_fn(vm, BuiltinId::MapKeys as u32, "get size", 1)?;
        let r_g = vm.push_root(Value::from_object(sz_g));
        let pair = alloc_accessor_pair(vm, vm.root_at(r_g), Value::UNDEFINED)?;
        vm.pop_roots(r_g);
        let a_sz = vm.roots.atoms.intern("size");
        put_own_prop_with_attrs(
            vm,
            vm.roots.intrinsics.map_proto,
            a_sz,
            pair,
            PROP_ACCESSOR | PROP_CONFIGURABLE,
        )?;
    }
    def_to_string_tag(vm, vm.roots.intrinsics.map_proto, "Map")?;
    vm.roots.intrinsics.map_ctor = alloc_native_fn(vm, BuiltinId::MapCtor as u32, "Map", 0)?;
    let mp = vm.roots.intrinsics.map_proto;
    def_val(
        vm,
        vm.roots.intrinsics.map_ctor,
        "prototype",
        Value::from_object(mp),
    )?;
    def_species_getter(vm, vm.roots.intrinsics.map_ctor)?;
    def_method(
        vm,
        vm.roots.intrinsics.map_ctor,
        "groupBy",
        BuiltinId::MapGroupBy,
    )?;

    for (n, id) in [
        ("add", BuiltinId::SetAdd),
        ("has", BuiltinId::SetHas),
        ("delete", BuiltinId::SetDelete),
        ("clear", BuiltinId::SetClear),
        ("forEach", BuiltinId::SetForEach),
        ("values", BuiltinId::SetValues),
        ("entries", BuiltinId::SetEntries),
        ("union", BuiltinId::SetUnion),
        ("intersection", BuiltinId::SetIntersection),
        ("difference", BuiltinId::SetDifference),
        ("symmetricDifference", BuiltinId::SetSymmetricDifference),
        ("isSubsetOf", BuiltinId::SetIsSubsetOf),
        ("isSupersetOf", BuiltinId::SetIsSupersetOf),
        ("isDisjointFrom", BuiltinId::SetIsDisjointFrom),
    ] {
        def_method(vm, vm.roots.intrinsics.set_proto, n, id)?;
    }
    {
        let a_vals = vm.roots.atoms.intern("values");
        let vals_fn = crate::object::get_prop_by_atom(
            vm,
            Value::from_object(vm.roots.intrinsics.set_proto),
            a_vals,
        );
        let r_v = vm.push_root(vals_fn);
        def_non_enum_val(vm, vm.roots.intrinsics.set_proto, "keys", vals_fn)?;
        let vals_fn = vm.root_at(r_v);
        def_non_enum_val(vm, vm.roots.intrinsics.set_proto, &iter_sym_key, vals_fn)?;
        vm.pop_roots(r_v);
        let sz_g = alloc_native_fn(vm, BuiltinId::SetValues as u32, "get size", 1)?;
        let r_g = vm.push_root(Value::from_object(sz_g));
        let pair = alloc_accessor_pair(vm, vm.root_at(r_g), Value::UNDEFINED)?;
        vm.pop_roots(r_g);
        let a_sz = vm.roots.atoms.intern("size");
        put_own_prop_with_attrs(
            vm,
            vm.roots.intrinsics.set_proto,
            a_sz,
            pair,
            PROP_ACCESSOR | PROP_CONFIGURABLE,
        )?;
    }
    def_to_string_tag(vm, vm.roots.intrinsics.set_proto, "Set")?;
    vm.roots.intrinsics.set_ctor = alloc_native_fn(vm, BuiltinId::SetCtor as u32, "Set", 0)?;
    let setp = vm.roots.intrinsics.set_proto;
    def_val(
        vm,
        vm.roots.intrinsics.set_ctor,
        "prototype",
        Value::from_object(setp),
    )?;
    def_species_getter(vm, vm.roots.intrinsics.set_ctor)?;

    for (n, id) in [
        ("get", BuiltinId::WeakMapGet),
        ("set", BuiltinId::WeakMapSet),
        ("has", BuiltinId::WeakMapHas),
        ("delete", BuiltinId::WeakMapDelete),
    ] {
        def_method(vm, vm.roots.intrinsics.weakmap_proto, n, id)?;
    }
    def_to_string_tag(vm, vm.roots.intrinsics.weakmap_proto, "WeakMap")?;
    vm.roots.intrinsics.weakmap_ctor =
        alloc_native_fn(vm, BuiltinId::WeakMapCtor as u32, "WeakMap", 0)?;
    let wmp = vm.roots.intrinsics.weakmap_proto;
    def_val(
        vm,
        vm.roots.intrinsics.weakmap_ctor,
        "prototype",
        Value::from_object(wmp),
    )?;

    for (n, id) in [
        ("add", BuiltinId::WeakSetAdd),
        ("has", BuiltinId::WeakSetHas),
        ("delete", BuiltinId::WeakSetDelete),
    ] {
        def_method(vm, vm.roots.intrinsics.weakset_proto, n, id)?;
    }
    def_to_string_tag(vm, vm.roots.intrinsics.weakset_proto, "WeakSet")?;
    vm.roots.intrinsics.weakset_ctor =
        alloc_native_fn(vm, BuiltinId::WeakSetCtor as u32, "WeakSet", 0)?;
    let wsp = vm.roots.intrinsics.weakset_proto;
    def_val(
        vm,
        vm.roots.intrinsics.weakset_ctor,
        "prototype",
        Value::from_object(wsp),
    )?;

    def_method(
        vm,
        vm.roots.intrinsics.weakref_proto,
        "deref",
        BuiltinId::WeakRefDeref,
    )?;
    def_to_string_tag(vm, vm.roots.intrinsics.weakref_proto, "WeakRef")?;
    vm.roots.intrinsics.weakref_ctor =
        alloc_native_fn(vm, BuiltinId::WeakRefCtor as u32, "WeakRef", 0)?;
    let wrp = vm.roots.intrinsics.weakref_proto;
    def_val(
        vm,
        vm.roots.intrinsics.weakref_ctor,
        "prototype",
        Value::from_object(wrp),
    )?;

    // Symbol
    def_method(
        vm,
        vm.roots.intrinsics.symbol_proto,
        "toString",
        BuiltinId::SymbolToString,
    )?;
    def_method_cap(
        vm,
        vm.roots.intrinsics.symbol_proto,
        "valueOf",
        BuiltinId::BoxedPrimValueOf,
        4,
    )?;
    {
        let tp_key = symbol_to_prop_key(SYM_TO_PRIMITIVE);
        let f = alloc_native_fn(
            vm,
            BuiltinId::BoxedPrimValueOf as u32,
            "[Symbol.toPrimitive]",
            6,
        )?;
        let a = vm.roots.atoms.intern(&tp_key);
        put_own_prop_with_attrs(
            vm,
            vm.roots.intrinsics.symbol_proto,
            a,
            Value::from_object(f),
            PROP_CONFIGURABLE,
        )?;
        let getter = alloc_native_fn(vm, BuiltinId::BoxedPrimValueOf as u32, "get description", 7)?;
        let r_g = vm.push_root(Value::from_object(getter));
        let pair = crate::descriptor::alloc_accessor_pair(vm, vm.root_at(r_g), Value::UNDEFINED)?;
        vm.pop_roots(r_g);
        let a_desc = vm.roots.atoms.intern("description");
        put_own_prop_with_attrs(
            vm,
            vm.roots.intrinsics.symbol_proto,
            a_desc,
            pair,
            PROP_ACCESSOR | PROP_CONFIGURABLE,
        )?;
    }
    def_to_string_tag(vm, vm.roots.intrinsics.symbol_proto, "Symbol")?;
    vm.roots.intrinsics.symbol_ctor =
        alloc_native_fn(vm, BuiltinId::SymbolCtor as u32, "Symbol", 0)?;
    let symp = vm.roots.intrinsics.symbol_proto;
    def_val(
        vm,
        vm.roots.intrinsics.symbol_ctor,
        "prototype",
        Value::from_object(symp),
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.symbol_ctor,
        "for",
        BuiltinId::SymbolFor,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.symbol_ctor,
        "keyFor",
        BuiltinId::SymbolKeyFor,
    )?;
    for (n, sym) in [
        ("iterator", crate::collections::SYM_ITERATOR),
        ("asyncIterator", crate::collections::SYM_ASYNC_ITERATOR),
        ("toStringTag", crate::collections::SYM_TO_STRING_TAG),
        ("toPrimitive", crate::collections::SYM_TO_PRIMITIVE),
        ("hasInstance", crate::collections::SYM_HAS_INSTANCE),
        ("species", crate::collections::SYM_SPECIES),
        (
            "isConcatSpreadable",
            crate::collections::SYM_IS_CONCAT_SPREADABLE,
        ),
        ("match", crate::collections::SYM_MATCH),
        ("replace", crate::collections::SYM_REPLACE),
        ("search", crate::collections::SYM_SEARCH),
        ("split", crate::collections::SYM_SPLIT),
        ("matchAll", crate::collections::SYM_MATCH_ALL),
        ("unscopables", crate::collections::SYM_UNSCOPABLES),
        ("dispose", crate::collections::SYM_DISPOSE),
        ("asyncDispose", crate::collections::SYM_ASYNC_DISPOSE),
    ] {
        def_const(
            vm,
            vm.roots.intrinsics.symbol_ctor,
            n,
            Value::from_symbol(sym),
        )?;
    }

    // BigInt
    def_method(
        vm,
        vm.roots.intrinsics.bigint_proto,
        "toString",
        BuiltinId::BigIntToString,
    )?;
    def_method_cap(
        vm,
        vm.roots.intrinsics.bigint_proto,
        "valueOf",
        BuiltinId::BoxedPrimValueOf,
        5,
    )?;
    def_to_string_tag(vm, vm.roots.intrinsics.bigint_proto, "BigInt")?;
    vm.roots.intrinsics.bigint_ctor =
        alloc_native_fn(vm, BuiltinId::BigIntCtor as u32, "BigInt", 0)?;
    let bip = vm.roots.intrinsics.bigint_proto;
    def_val(
        vm,
        vm.roots.intrinsics.bigint_ctor,
        "prototype",
        Value::from_object(bip),
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.bigint_ctor,
        "asIntN",
        BuiltinId::BigIntAsIntN,
    )?;
    def_method(
        vm,
        vm.roots.intrinsics.bigint_ctor,
        "asUintN",
        BuiltinId::BigIntAsUintN,
    )?;

    init_intrinsics_tail(vm)
}

include!("intrinsics_tail.rs");
