//! Literal packing and constructor/prototype assembly.

use std::collections::HashSet;

use ibex_bc::{LiteralConst, Opcode};
use oxc_ast::ast::*;

use crate::{
    CompileError, Result,
    lower::{Key, Lower},
    resumable::{array_suspends, object_suspends},
};

/// Format an IEEE-754 `f64` using ES2024 `Number::toString` canonical property-key form.
pub(crate) fn js_number_key(n: f64) -> String {
    if n == 0.0 {
        return "0".into();
    }
    let abs = n.abs();
    if (1e-6..1e21).contains(&abs) {
        return n.to_string();
    }
    let raw = format!("{n:e}");
    if let Some((mant, exp_str)) = raw.split_once('e') {
        let exp: i32 = exp_str.parse().unwrap_or(0);
        if exp >= 0 {
            format!("{mant}e+{exp}")
        } else {
            format!("{mant}e{exp}")
        }
    } else {
        raw
    }
}

pub(crate) fn static_key(key: &PropertyKey<'_>) -> Option<String> {
    match key {
        PropertyKey::StaticIdentifier(id) => Some(id.name.to_string()),
        PropertyKey::StringLiteral(s) => Some(s.value.display().to_string()),
        PropertyKey::NumericLiteral(n) => Some(js_number_key(n.value)),
        PropertyKey::BigIntLiteral(b) => Some(b.value.as_str().to_string()),
        _ => None,
    }
}

pub(crate) fn is_anonymous_fn_def(expr: &Expression<'_>) -> bool {
    match crate::ts::unwrap_parens_and_ts(expr) {
        Expression::ArrowFunctionExpression(_) => true,
        Expression::FunctionExpression(f) => f.id.is_none(),
        Expression::ClassExpression(c) => c.id.is_none(),
        _ => false,
    }
}

impl<'a> Lower<'_, '_, 'a> {
    pub fn property_key(&mut self, key: &PropertyKey<'a>) -> Result<Key> {
        if let Some(name) = static_key(key) {
            Ok(Key::Id(self.atom(&name)?))
        } else if let Some(expression) = key.as_expression() {
            Ok(Key::Register(self.expr(expression)?))
        } else {
            Err(CompileError::new("private property keys are unsupported"))
        }
    }

    pub fn object(&mut self, object: &ObjectExpression<'a>, dst: u8) -> Result<()> {
        if self.is_resumable() && object_suspends(object) {
            return self.resumable_object(object, dst);
        }
        let mut keys = HashSet::new();
        let pack = object.properties.len() <= 64
            && object.properties.iter().all(|property| {
                let ObjectPropertyKind::ObjectProperty(p) = property else {
                    return false;
                };
                p.kind == PropertyKind::Init
                    && static_key(&p.key).is_some_and(|key| key != "__proto__" && keys.insert(key))
            });
        if pack {
            let mut entries = Vec::new();
            let mut dynamic = Vec::new();
            for (index, property) in object.properties.iter().enumerate() {
                let ObjectPropertyKind::ObjectProperty(p) = property else {
                    unreachable!()
                };
                let key = self.module.intern_string(&static_key(&p.key).unwrap());
                let value = self.literal(&p.value).unwrap_or_else(|| {
                    dynamic.push((index as u8, &p.value));
                    LiteralConst::Undefined
                });
                entries.push((key, value));
            }
            self.pools.object()?;
            let template = self.module.add_obj_template(entries);
            self.emit_u16(Opcode::NewObjectWithBuffer, dst, template);
            let home_synth = crate::scope::SynthId::ObjHome(object.span.start);
            if self.analysis.synth_owners.contains_key(&home_synth) {
                self.store_synth(home_synth, dst)?;
            }
            for (slot, expression) in dynamic {
                let mark = self.mark();
                let value = self.expr(expression)?;
                self.emit(Opcode::PutOwnBySlot, &[dst, slot, value]);
                self.release(mark);
            }
        } else {
            self.emit(
                Opcode::NewObject,
                &[dst, object.properties.len().min(255) as u8],
            );
            let home_synth = crate::scope::SynthId::ObjHome(object.span.start);
            if self.analysis.synth_owners.contains_key(&home_synth) {
                self.store_synth(home_synth, dst)?;
            }
            let has_accessor = object.properties.iter().any(|prop| {
                matches!(
                    prop,
                    ObjectPropertyKind::ObjectProperty(p) if p.kind != PropertyKind::Init
                )
            });
            for property in &object.properties {
                let mark = self.mark();
                match property {
                    ObjectPropertyKind::ObjectProperty(p) => {
                        let key = self.property_key(&p.key)?;
                        if let Key::Register(kr) = key {
                            self.call_builtin(
                                kr,
                                crate::class::BUILTIN_INTERNAL_TO_PROPERTY_KEY,
                                &[dst, kr],
                            )?;
                        }
                        let value = self.expr(&p.value)?;
                        if let Key::Register(kr) = key
                            && (p.kind != PropertyKind::Init || is_anonymous_fn_def(&p.value))
                        {
                            let pref = self.alloc()?;
                            match p.kind {
                                PropertyKind::Get => self.string(pref, "get"),
                                PropertyKind::Set => self.string(pref, "set"),
                                PropertyKind::Init => self.string(pref, ""),
                            }
                            let ign = self.alloc()?;
                            self.call_builtin(
                                ign,
                                crate::class::BUILTIN_INTERNAL_SET_FN_NAME,
                                &[value, kr, pref],
                            )?;
                        }
                        if p.kind != PropertyKind::Init {
                            self.define_accessor(dst, key, value, p.kind == PropertyKind::Get)?;
                        } else if !p.computed
                            && !p.shorthand
                            && !p.method
                            && static_key(&p.key).as_deref() == Some("__proto__")
                        {
                            // ES2024 13.2.5.5: only set [[Prototype]] when value is Object or Null.
                            let skip_proto = self.ir.label();
                            let do_proto = self.ir.label();
                            let null_r = self.alloc()?;
                            self.emit(Opcode::LoadNull, &[null_r]);
                            self.ir
                                .branch(Opcode::JStrictEq, &[value, null_r], do_proto);
                            let ty = self.alloc()?;
                            self.emit(Opcode::TypeOf, &[ty, value]);
                            let s_obj = self.alloc()?;
                            self.string(s_obj, "object");
                            self.ir.branch(Opcode::JStrictEq, &[ty, s_obj], do_proto);
                            let s_fn = self.alloc()?;
                            self.string(s_fn, "function");
                            self.ir.branch(Opcode::JStrictNeq, &[ty, s_fn], skip_proto);
                            self.ir.bind(do_proto);
                            let object_builtin = self.alloc()?;
                            self.get_global(object_builtin, "Object")?;
                            let setter = self.alloc()?;
                            self.get_id(setter, object_builtin, "setPrototypeOf")?;
                            let ignored = self.alloc()?;
                            self.call_registers(
                                ignored,
                                setter,
                                Some(object_builtin),
                                &[dst, value],
                            )?;
                            self.ir.bind(skip_proto);
                        } else if has_accessor
                            || p.computed
                            || static_key(&p.key).as_deref() == Some("__proto__")
                        {
                            // ES2024 CreateDataPropertyOrThrow (does not trigger __proto__ / accessor).
                            let key_reg = self.key_to_reg(&key)?;
                            self.define_class_prop(dst, key_reg, "value", value, true, Some(true))?;
                        } else {
                            self.put_key(dst, &key, value)?;
                        }
                    }
                    ObjectPropertyKind::SpreadProperty(p) => {
                        let value = self.expr(&p.argument)?;
                        let object = self.alloc()?;
                        self.get_global(object, "Object")?;
                        let assign = self.alloc()?;
                        self.get_id(assign, object, "assign")?;
                        let ignored = self.alloc()?;
                        self.call_registers(ignored, assign, Some(object), &[dst, value])?;
                    }
                }
                self.release(mark);
            }
        }
        Ok(())
    }

    pub(crate) fn define_accessor(
        &mut self,
        dst: u8,
        key: Key,
        value: u8,
        get: bool,
    ) -> Result<()> {
        let object = self.alloc()?;
        self.get_global(object, "Object")?;
        let define = self.alloc()?;
        self.get_id(define, object, "defineProperty")?;
        let key = match key {
            Key::Register(reg) => reg,
            Key::Id(atom) => {
                let reg = self.alloc()?;
                let [a, b] = atom.to_le_bytes();
                self.emit(Opcode::LoadStr, &[reg, a, b, 0, 0]);
                reg
            }
        };
        let descriptor = self.alloc()?;
        self.emit(Opcode::NewObject, &[descriptor, 3]);
        self.put_id(descriptor, if get { "get" } else { "set" }, value)?;
        let flag = self.alloc()?;
        self.emit(Opcode::LoadTrue, &[flag]);
        self.put_id(descriptor, "enumerable", flag)?;
        self.put_id(descriptor, "configurable", flag)?;
        let ignored = self.alloc()?;
        self.call_registers(ignored, define, Some(object), &[dst, key, descriptor])?;
        Ok(())
    }

    pub fn array(&mut self, array: &ArrayExpression<'a>, dst: u8) -> Result<()> {
        if self.is_resumable() && array_suspends(array) {
            return self.resumable_array(array, dst);
        }
        let values = array
            .elements
            .iter()
            .map(|e| e.as_expression().and_then(|e| self.literal(e)))
            .collect::<Option<Vec<_>>>();
        if let Some(values) = values {
            self.pools.array()?;
            let template = self.module.add_arr_template(values);
            self.emit_u16(Opcode::NewArrayWithBuffer, dst, template);
            return Ok(());
        }
        let holes = array
            .elements
            .iter()
            .any(|e| matches!(e, ArrayExpressionElement::Elision(_)));
        let spread = array
            .elements
            .iter()
            .any(|e| matches!(e, ArrayExpressionElement::SpreadElement(_)));
        if !holes && !spread && array.elements.len() >= 2 && array.elements.len() <= 16 {
            let mut const_count = 0usize;
            let mut all_const_nums = true;
            let mut parsed = Vec::with_capacity(array.elements.len());
            for elem in &array.elements {
                let expr = elem.to_expression();
                if let Some(lit) = self.literal(expr) {
                    const_count += 1;
                    if !matches!(lit, LiteralConst::F64(_)) {
                        all_const_nums = false;
                    }
                    parsed.push(Ok(lit));
                } else {
                    parsed.push(Err(expr));
                }
            }
            if const_count >= 2 && all_const_nums {
                let template_vals: Vec<LiteralConst> = parsed
                    .iter()
                    .map(|entry| match entry {
                        Ok(lit) => *lit,
                        Err(_) => LiteralConst::F64(0.0),
                    })
                    .collect();
                self.pools.array()?;
                let template = self.module.add_arr_template(template_vals);
                self.emit_u16(Opcode::NewArrayWithBuffer, dst, template);
                for (index, entry) in parsed.into_iter().enumerate() {
                    if let Err(expr) = entry {
                        let mark = self.mark();
                        let value = self.expr(expr)?;
                        let key = self.alloc()?;
                        self.number(key, index as f64)?;
                        self.emit(Opcode::PutByVal, &[dst, key, value]);
                        self.release(mark);
                    }
                }
                return Ok(());
            }
        }
        let capacity = u16::try_from(array.elements.len())
            .map_err(|_| CompileError::new("dynamic array literal exceeds 65535 elements"))?;
        self.emit_u16(Opcode::NewArray, dst, capacity);
        if spread {
            for element in &array.elements {
                let mark = self.mark();
                match element {
                    ArrayExpressionElement::Elision(_) => {
                        let length = self.alloc()?;
                        self.emit(Opcode::GetLength, &[length, dst]);
                        self.emit(Opcode::AddI8N, &[length, length, 1]);
                        self.put_id(dst, "length", length)?;
                    }
                    ArrayExpressionElement::SpreadElement(e) => {
                        let value = self.expr(&e.argument)?;
                        self.append_iterable(dst, value)?;
                    }
                    e => {
                        let value = self.expr(e.to_expression())?;
                        self.emit(Opcode::ArrayPush, &[dst, value]);
                    }
                }
                self.release(mark);
            }
            return Ok(());
        }
        for (index, element) in array.elements.iter().enumerate() {
            let mark = self.mark();
            match element {
                ArrayExpressionElement::Elision(_) => {}
                ArrayExpressionElement::SpreadElement(_) => unreachable!(),
                expression => {
                    let value = self.expr(expression.to_expression())?;
                    if holes {
                        let key = self.alloc()?;
                        self.number(key, index as f64)?;
                        self.emit(Opcode::PutByVal, &[dst, key, value]);
                    } else {
                        self.emit(Opcode::ArrayPush, &[dst, value]);
                    }
                }
            }
            self.release(mark);
        }
        if holes {
            let mark = self.mark();
            let length = self.alloc()?;
            self.number(length, array.elements.len() as f64)?;
            self.put_id(dst, "length", length)?;
            self.release(mark);
        }
        Ok(())
    }
}
