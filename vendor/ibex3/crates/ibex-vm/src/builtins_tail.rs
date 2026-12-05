fn dispatch_builtin_tail(
    vm: &mut Vm,
    id: BuiltinId,
    this_val: Value,
    args: &[Value],
    bound_cap: u32,
    arg0: Value,
    arg1: Value,
) -> Result<Value, Value> {
    match id {
        BuiltinId::StringRaw => crate::string_ops::string_raw(vm, args),
        BuiltinId::StringIsWellFormed => crate::string_ops::string_is_well_formed(vm, this_val),
        BuiltinId::StringToWellFormed => crate::string_ops::string_to_well_formed(vm, this_val),
        BuiltinId::StringSubstr => crate::string_ops::string_substr(vm, this_val, arg0, arg1),
        BuiltinId::RegExpProtoOp => {
            crate::regexp_proto::dispatch_regexp_proto_op(vm, bound_cap, this_val, args)
        }
        BuiltinId::DisposableOp => {
            crate::es_extras::dispatch_disposable_op(vm, bound_cap, this_val, args)
        }
        BuiltinId::NumberToExponential => {
            crate::es_extras::builtin_number_format_extra(vm, this_val, arg0, false)
        }
        BuiltinId::NumberToPrecision => {
            crate::es_extras::builtin_number_format_extra(vm, this_val, arg0, true)
        }
        BuiltinId::ArrayFromAsync => crate::es_extras::builtin_array_from_async(vm, this_val, args),
        BuiltinId::PromiseTry => crate::es_extras::builtin_promise_try(vm, this_val, args),
        BuiltinId::MapGetOrInsert
        | BuiltinId::MapGetOrInsertComputed
        | BuiltinId::WeakMapGetOrInsert
        | BuiltinId::WeakMapGetOrInsertComputed => {
            crate::es_extras::builtin_map_get_or_insert(vm, id, this_val, args)
        }
        BuiltinId::ObjectDefineGetter
        | BuiltinId::ObjectDefineSetter
        | BuiltinId::ObjectLookupGetter
        | BuiltinId::ObjectLookupSetter => {
            crate::es_extras::builtin_legacy_accessor_proto(vm, id, this_val, args)
        }
        BuiltinId::PrivateBrandNew => crate::modules_rt::builtin_private_brand_new(vm),
        BuiltinId::PrivateBrandInit => crate::modules_rt::builtin_private_brand_init(vm, args),
        BuiltinId::PrivateBrandGet => crate::modules_rt::builtin_private_brand_get(vm, args),
        BuiltinId::PrivateBrandHas => crate::modules_rt::builtin_private_brand_has(vm, args),
        BuiltinId::InternalThrowTypeError => {
            crate::modules_rt::builtin_internal_throw_type_error(vm, args)
        }
        BuiltinId::HostCapResolve => crate::modules_rt::builtin_host_cap_resolve(vm, args),
        BuiltinId::InternalBytesFromHex => {
            crate::modules_rt::builtin_internal_bytes_from_hex(vm, args)
        }
        BuiltinId::InternalStepNumeric => {
            crate::es_extras::builtin_internal_step_numeric(vm, arg0, arg1)
        }
        BuiltinId::InternalSuperForward => {
            crate::iter_ops::builtin_internal_super_forward(vm, args)
        }
        BuiltinId::InternalFrameArgs => {
            crate::gen_proto::builtin_make_arguments(vm, args.first().copied())
        }
        BuiltinId::InternalToPropertyKey => {
            crate::iter_ops::builtin_internal_to_property_key(vm, arg0, arg1)
        }
        BuiltinId::InternalGetTemplateObject => {
            let arg2 = args.get(2).copied().unwrap_or(Value::UNDEFINED);
            crate::gen_proto::builtin_get_template_object(vm, arg0, arg1, arg2)
        }
        BuiltinId::InternalMakeGenerator => crate::gen_proto::builtin_make_generator(vm, arg0),
        BuiltinId::InternalMakeAsyncGenerator => {
            crate::gen_proto::builtin_make_async_generator(vm, arg0)
        }
        BuiltinId::InternalSetFnName => {
            let arg2 = args.get(2).copied().unwrap_or(Value::UNDEFINED);
            crate::gen_proto::builtin_set_fn_name(vm, arg0, arg1, arg2)
        }
        BuiltinId::InternalDefineDataProp => crate::gen_proto::builtin_define_data_prop(vm, args),
        BuiltinId::GenProtoOp => {
            crate::gen_proto::builtin_gen_proto_op(vm, this_val, args, bound_cap)
        }
        BuiltinId::MapGroupBy => crate::collections::builtin_map_group_by(vm, args),
        BuiltinId::ObjectRest => crate::iter_ops::builtin_object_rest(vm, args),
        BuiltinId::IsFastArray => Ok(crate::iter_ops::builtin_is_fast_array(vm, args)),
        BuiltinId::IteratorNext => crate::iter_ops::step_iterator_obj(vm, this_val),
        BuiltinId::RegExpLitTest => crate::iter_ops::builtin_regexp_lit_test(vm, args),
        BuiltinId::ArrayAppendIterable => crate::iter_ops::builtin_array_append_iterable(vm, args),
        BuiltinId::ObjectDefineProps => {
            let obj = args.first().copied().unwrap_or(Value::UNDEFINED);
            let props = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            crate::descriptor::builtin_define_properties(vm, obj, props)
        }
        BuiltinId::ObjectGetOwnPropDescs => {
            let obj = args.first().copied().unwrap_or(Value::UNDEFINED);
            crate::descriptor::builtin_get_own_property_descriptors(vm, obj)
        }
        BuiltinId::WebApi => crate::web_apis::dispatch_web_api(vm, bound_cap, this_val, args),
        BuiltinId::BooleanToString
        | BuiltinId::FunctionToString
        | BuiltinId::GetNewTarget
        | BuiltinId::BoxedPrimValueOf
        | BuiltinId::ObjectProtoToLocaleString
        | BuiltinId::ThrowTypeError => {
            crate::intrinsics::dispatch_proto_misc(vm, id, this_val, args, bound_cap)
        }
        BuiltinId::ArrayToString => crate::array_generic::array_to_string(vm, this_val),
        BuiltinId::ArrayLastIndexOf => {
            crate::array_generic::array_last_index_of(vm, this_val, args)
        }
        BuiltinId::AggregateErrorCtor => {
            let mut scope = vm.root_scope();
            let h_arg0 = scope.root(arg0);
            let h_arg1 = scope.root(arg1);
            let h_arg2 = scope.root(args.get(2).copied().unwrap_or(Value::UNDEFINED));
            let a_ae = scope.vm().roots.atoms.intern("AggregateError");
            let g_val = Value::from_object(scope.vm_ref().roots.intrinsics.global_obj);
            let ae_ctor = get_prop_by_atom(scope.vm(), g_val, a_ae);
            let wk_proto = scope.vm_ref().wk.prototype;
            let ae_proto = get_prop_by_atom(scope.vm(), ae_ctor, wk_proto);
            let proto = if ae_proto.is_object() {
                ae_proto.as_ptr().unwrap()
            } else {
                scope.vm_ref().roots.intrinsics.error_proto
            };
            let h_proto = scope.root(Value::from_object(proto));
            let msg_v = scope.get(h_arg1);
            let opts_v = scope.get(h_arg2);
            let pp = scope.get_ptr(h_proto);
            let err = crate::stack_trace::make_error_from_ctor(
                scope.vm(),
                pp,
                "AggregateError",
                msg_v,
                opts_v,
            )?;
            let h_err = scope.root(err);
            let arg0_v = scope.get(h_arg0);
            let elems = crate::collections::collect_iterable(scope.vm(), arg0_v)?;
            let h_elems = scope.root_slice(&elems);
            let arr = alloc_array(scope.vm(), elems.len().max(4), ElementsKind::PackedValues)
                .map_err(|_| scope.vm().make_range_error("oom"))?;
            let h_arr = scope.root(Value::from_object(arr));
            for i in 0..scope.slice_len(h_elems) {
                let v = scope.slice_get(h_elems, i);
                let ap = scope.get_ptr(h_arr);
                array_push(scope.vm(), ap, v).map_err(|_| scope.vm().make_range_error("oom"))?;
            }
            let a_errors = scope.vm().roots.atoms.intern("errors");
            let arr_v = scope.get(h_arr);
            let err_p = scope.get_ptr(h_err);
            let _ = crate::func_meta::put_own_prop_with_attrs(
                scope.vm(),
                err_p,
                a_errors,
                arr_v,
                crate::shape::PROP_WRITABLE | crate::shape::PROP_CONFIGURABLE,
            );
            let opts = scope.get(h_arg2);
            if opts.is_object() {
                let a_cause = scope.vm().roots.atoms.intern("cause");
                if crate::object::has_prop_by_atom(scope.vm_ref(), opts, a_cause) {
                    let cv = crate::object::get_prop_result(scope.vm(), opts, a_cause, None)?;
                    let err_p = scope.get_ptr(h_err);
                    let _ = crate::func_meta::put_own_prop_with_attrs(
                        scope.vm(),
                        err_p,
                        a_cause,
                        cv,
                        crate::shape::PROP_WRITABLE | crate::shape::PROP_CONFIGURABLE,
                    );
                }
            }
            Ok(scope.get(h_err))
        }
        BuiltinId::SetUnion => crate::set_ops::dispatch_set_algebra(vm, 0, this_val, arg0),
        BuiltinId::SetIntersection => crate::set_ops::dispatch_set_algebra(vm, 1, this_val, arg0),
        BuiltinId::SetDifference => crate::set_ops::dispatch_set_algebra(vm, 2, this_val, arg0),
        BuiltinId::SetSymmetricDifference => {
            crate::set_ops::dispatch_set_algebra(vm, 3, this_val, arg0)
        }
        BuiltinId::SetIsSubsetOf => crate::set_ops::dispatch_set_algebra(vm, 4, this_val, arg0),
        BuiltinId::SetIsSupersetOf => crate::set_ops::dispatch_set_algebra(vm, 5, this_val, arg0),
        BuiltinId::SetIsDisjointFrom => crate::set_ops::dispatch_set_algebra(vm, 6, this_val, arg0),
        other => crate::builtins_extra::call_builtin_extra(vm, other, this_val, args),
    }
}
