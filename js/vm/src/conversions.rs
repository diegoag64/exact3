use super::*;
use exact_js_vm_api::bytecode::Op;
use heap::type_error;
use seam::Key;

#[derive(Clone, Copy)]
pub(super) enum Hint {
    Default,
    Number,
    String,
}

impl Realm {
    pub(super) fn to_object(&mut self, value: V) -> Run<V> {
        match value {
            V::NULL | V::UNDEFINED => Err(type_error()),
            _ if value.is_object() => Ok(value),
            _ => self.box_primitive(value),
        }
    }

    pub(super) fn intrinsic_symbol(&mut self, name: &[u8]) -> Run<Option<V>> {
        let registry = self.state.globals.get(4).copied();
        if let Some(registry) = registry.filter(|&v| self.kind_matches(v, K::Object)) {
            return Ok(self.property(registry, Key::Name(name))?.map(|(_, v)| v));
        }
        Ok(None)
    }

    /// The object stays rooted until the conversion answers: a callback's
    /// fresh result is held only here while its conversion methods are read,
    /// rooted and called.
    pub(super) fn to_primitive(&mut self, value: V, hint: Hint, host: &mut dyn Host) -> Run<V> {
        if !value.is_object() {
            return Ok(value);
        }
        let scope = self.roots.len();
        self.root(value)?;
        let result = self.rooted_to_primitive(value, hint, host);
        self.roots.truncate(scope);
        result
    }

    fn rooted_to_primitive(&mut self, value: V, hint: Hint, host: &mut dyn Host) -> Run<V> {
        if let Some(symbol) = self.intrinsic_symbol(b"toPrimitive")? {
            let method = self.get_value(value, Key::Word(symbol), host)?;
            if !matches!(method, V::UNDEFINED | V::NULL) {
                if !self.is_callable(method) {
                    return Err(type_error());
                }
                self.root(method)?;
                let hint = self.text(match hint {
                    Hint::Default => b"default",
                    Hint::Number => b"number",
                    Hint::String => b"string",
                })?;
                let primitive = self.callback(method, value, &[hint], host)?;
                return if primitive.is_object() {
                    Err(type_error())
                } else {
                    Ok(primitive)
                };
            }
        }
        self.ordinary_to_primitive(value, hint, host)
    }

    pub(super) fn ordinary_to_primitive(
        &mut self,
        value: V,
        hint: Hint,
        host: &mut dyn Host,
    ) -> Run<V> {
        let names = if matches!(hint, Hint::String) {
            [b"toString".as_slice(), b"valueOf"]
        } else {
            [b"valueOf".as_slice(), b"toString"]
        };
        for name in names {
            let method = self.get_value(value, Key::Name(name), host)?;
            if self.is_callable(method) {
                let result = self.callback(method, value, &[], host)?;
                if !result.is_object() {
                    return Ok(result);
                }
            }
        }
        Err(type_error())
    }

    pub(super) fn to_number(&mut self, value: V, host: &mut dyn Host) -> Run<f64> {
        if let Some(number) = value.as_number() {
            return Ok(number);
        }
        let value = self.to_primitive(value, Hint::Number, host)?;
        if value.handle_id(K::Symbol).is_some() || value.handle_id(K::BigInt).is_some() {
            return Err(type_error());
        }
        if value.handle_id(K::String).is_some() {
            let len = self.state.heap.bytes(value)?.len();
            self.spend(len as u64)?;
        }
        Ok(self.numeric(value))
    }

    pub(super) fn to_integer_or_infinity(&mut self, value: V, host: &mut dyn Host) -> Run<f64> {
        let number = self.to_number(value, host)?;
        Ok(if number.is_nan() { 0. } else { number.trunc() })
    }

    fn primitive_string(&mut self, value: V) -> Run<V> {
        if value.handle_id(K::String).is_some() {
            return Ok(value);
        }
        if value.handle_id(K::Symbol).is_some() {
            return Err(type_error());
        }
        if value.handle_id(K::BigInt).is_some() {
            return self.bigint_string(value, 10);
        }
        self.text(self.describe(value).as_bytes())
    }

    pub(super) fn to_string(&mut self, value: V, host: &mut dyn Host) -> Run<V> {
        let primitive = self.to_primitive(value, Hint::String, host)?;
        self.primitive_string(primitive)
    }

    pub(super) fn symbol_string(&mut self, value: V) -> Run<V> {
        let desc = self.word(value, K::Symbol, 0)?;
        let mut text = b"Symbol(".to_vec();
        text.extend(self.state.heap.bytes(desc)?);
        text.push(b')');
        self.text(&text)
    }

    pub(super) fn to_property_key(&mut self, value: V, host: &mut dyn Host) -> Run<V> {
        let primitive = self.to_primitive(value, Hint::String, host)?;
        let key = if primitive.handle_id(K::Symbol).is_some() {
            primitive
        } else {
            self.primitive_string(primitive)?
        };
        self.root(key)?;
        Ok(key)
    }

    pub(super) fn abstract_equal(&mut self, mut a: V, mut b: V, host: &mut dyn Host) -> Run<bool> {
        loop {
            let left_bigint = a.handle_id(K::BigInt).is_some();
            let right_bigint = b.handle_id(K::BigInt).is_some();
            if left_bigint && right_bigint {
                return self.bigint_equal(a, b);
            }
            if self.equal(a, b)? {
                return Ok(true);
            }
            let nullish = |v| matches!(v, V::NULL | V::UNDEFINED);
            if nullish(a) || nullish(b) {
                return Ok(nullish(a) && nullish(b));
            }
            if let Some(value) = a.as_bool() {
                a = V::int(i32::from(value));
            } else if let Some(value) = b.as_bool() {
                b = V::int(i32::from(value));
            } else if a.is_object() && !b.is_object() {
                a = self.to_primitive(a, Hint::Default, host)?;
                self.root(a)?;
            } else if b.is_object() && !a.is_object() {
                b = self.to_primitive(b, Hint::Default, host)?;
                self.root(b)?;
            } else if (left_bigint || right_bigint)
                && (a.as_number().is_some()
                    || b.as_number().is_some()
                    || a.handle_id(K::String).is_some()
                    || b.handle_id(K::String).is_some())
            {
                return Ok(self
                    .bigint_order(a, b, true, host)?
                    .is_some_and(|order| order.is_eq()));
            } else if let Some(number) = a.as_number().filter(|_| b.handle_id(K::String).is_some())
            {
                return Ok(number == self.to_number(b, host)?);
            } else if let Some(number) = b.as_number().filter(|_| a.handle_id(K::String).is_some())
            {
                return Ok(self.to_number(a, host)? == number);
            } else {
                return Ok(false);
            }
        }
    }

    pub(super) fn add_values(&mut self, a: V, b: V, host: &mut dyn Host) -> Run<V> {
        let a = self.to_primitive(a, Hint::Default, host)?;
        self.root(a)?;
        let b = self.to_primitive(b, Hint::Default, host)?;
        self.root(b)?;
        if a.handle_id(K::String).is_some() || b.handle_id(K::String).is_some() {
            let a = self.primitive_string(a)?;
            self.root(a)?;
            let b = self.primitive_string(b)?;
            self.root(b)?;
            self.concat(a, b)
        } else if a.handle_id(K::BigInt).is_some() || b.handle_id(K::BigInt).is_some() {
            self.bigint_binary(BigIntOp::Add, a, b)
        } else {
            let a = self.to_number(a, host)?;
            let b = self.to_number(b, host)?;
            Ok(V::number(a + b))
        }
    }

    pub(super) fn compare_values(&mut self, op: Op, a: V, b: V, host: &mut dyn Host) -> Run<V> {
        let a = self.to_primitive(a, Hint::Number, host)?;
        self.root(a)?;
        let b = self.to_primitive(b, Hint::Number, host)?;
        if a.handle_id(K::String).is_some() && b.handle_id(K::String).is_some() {
            let cost = self.str_parts(a)?.1.len.min(self.str_parts(b)?.1.len);
            self.root(b)?;
            self.spend(u64::from(cost))?;
            let (x, xi) = self.str_parts(a)?;
            let (y, yi) = self.str_parts(b)?;
            let order = xi.units(x, 0).cmp(yi.units(y, 0));
            return Ok(V::bool(match op {
                Op::Lt => order.is_lt(),
                Op::Le => order.is_le(),
                Op::Gt => order.is_gt(),
                _ => order.is_ge(),
            }));
        }
        self.root(b)?;
        if a.handle_id(K::BigInt).is_some() || b.handle_id(K::BigInt).is_some() {
            return Ok(V::bool(self.bigint_order(a, b, true, host)?.is_some_and(
                |order| match op {
                    Op::Lt => order.is_lt(),
                    Op::Le => order.is_le(),
                    Op::Gt => order.is_gt(),
                    _ => order.is_ge(),
                },
            )));
        }
        let x = self.to_number(a, host)?;
        let y = self.to_number(b, host)?;
        Ok(dispatch::number_binary(op, x, y))
    }

    pub(super) fn object_string(&mut self, receiver: V, host: &mut dyn Host) -> Run<V> {
        let base = self.primitive_value(receiver)?;
        let tag = if base == V::UNDEFINED {
            "Undefined"
        } else if base == V::NULL {
            "Null"
        } else if base.as_bool().is_some() {
            "Boolean"
        } else if base.as_number().is_some() {
            "Number"
        } else if self.proxy_is_array(base)? {
            "Array"
        } else if self.is_callable(base) {
            "Function"
        } else {
            match base.reference().map(|(k, _)| k) {
                Some(K::Array) => "Array",
                Some(K::String) => "String",
                Some(K::Symbol) => "Symbol",
                Some(K::Date) => "Date",
                Some(K::Map) => "Map",
                Some(K::Set) => "Set",
                Some(K::WeakMap) => "WeakMap",
                Some(K::WeakSet) => "WeakSet",
                Some(K::ArrayBuffer) => "ArrayBuffer",
                Some(K::Promise) => "Promise",
                Some(K::TypedArray) => {
                    let kind = u16::from(self.view(base)?.kind);
                    let name = self
                        .typed()?
                        .constructor_name(kind)
                        .ok_or_else(type_error)?;
                    std::str::from_utf8(name).map_err(|_| type_error())?
                }
                _ => self.slot_tag(base)?.unwrap_or("Object"),
            }
        };
        let mut text = b"[object ".to_vec();
        if let Some(symbol) = self.intrinsic_symbol(b"toStringTag")? {
            if !matches!(receiver, V::UNDEFINED | V::NULL) {
                let custom = self.get_value(receiver, Key::Word(symbol), host)?;
                if custom.handle_id(K::String).is_some() {
                    text.extend(self.state.heap.bytes(custom)?);
                    text.push(b']');
                    return self.text(&text);
                }
            }
        }
        text.extend(tag.as_bytes());
        text.push(b']');
        self.text(&text)
    }
}
