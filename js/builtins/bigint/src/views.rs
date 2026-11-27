use super::{range, type_error, BuiltinResult as R};
use exact_js_typed_arrays::TypedArrays;
use exact_js_vm::{BufferView, HandleKind, JsValue as V, Realm, TypedArrayProvider, TypedMember};
use exact_js_vm_api::Host;

pub struct BigIntTypedArrays;

const SIGNED: u8 = 11;
const UNSIGNED: u8 = 12;

fn bigint_kind(kind: u8) -> bool {
    matches!(kind, SIGNED | UNSIGNED)
}

fn index(n: f64) -> R<usize> {
    let n = n.trunc();
    if n.is_nan() {
        Ok(0)
    } else if n >= 0. && n <= f64::from(u32::MAX) {
        Ok(n as usize)
    } else {
        Err(range())
    }
}

fn relative(
    r: &mut Realm,
    argument: Option<&V>,
    len: usize,
    default: usize,
    host: &mut dyn Host,
) -> R<usize> {
    let Some(&value) = argument.filter(|&&v| v != V::UNDEFINED) else {
        return Ok(default);
    };
    // ToIntegerOrInfinity: NaN is 0.
    let n = r.builtin_number(value, host)?.trunc();
    let n = if n.is_nan() { 0. } else { n };
    Ok(if n < 0. {
        (len as f64 + n).max(0.) as usize
    } else {
        n.min(len as f64) as usize
    })
}

fn offset(view: BufferView, i: usize) -> R<usize> {
    i.checked_mul(8)
        .and_then(|n| n.checked_add(view.offset as usize))
        .ok_or_else(range)
}

fn empty(r: &mut Realm, kind: u8, length: usize) -> R<V> {
    let buffer = r.allocate_buffer(length.checked_mul(8).ok_or_else(range)?)?;
    r.builtin_root(buffer)?;
    r.allocate_view(BufferView {
        buffer,
        kind,
        offset: 0,
        length: length.try_into().map_err(|_| range())?,
    })
}

fn construct(r: &mut Realm, kind: u8, args: &[V], host: &mut dyn Host) -> R<V> {
    let source = args.first().copied().unwrap_or(V::UNDEFINED);
    if source.reference().map(|(kind, _)| kind) == Some(HandleKind::ArrayBuffer) {
        let start = index(r.builtin_number(args.get(1).copied().unwrap_or(V::UNDEFINED), host)?)?;
        if start % 8 != 0 {
            return Err(range());
        }
        let length = args
            .get(2)
            .copied()
            .filter(|&arg| arg != V::UNDEFINED)
            .map(|arg| index(r.builtin_number(arg, host)?))
            .transpose()?;
        let remaining = r
            .buffer_bytes(source)?
            .len()
            .checked_sub(start)
            .ok_or_else(range)?;
        let length = match length {
            Some(length) if length <= remaining / 8 => length,
            None if remaining % 8 == 0 => remaining / 8,
            _ => return Err(range()),
        };
        return r.allocate_view(BufferView {
            buffer: source,
            kind,
            offset: start as u32,
            length: length as u32,
        });
    }
    if !source.is_object() {
        let length = index(r.builtin_number(source, host)?)?;
        return empty(r, kind, length);
    }
    let (source, length) = r.builtin_typed_array_source(source, host)?;
    r.builtin_root(source)?;
    let result = empty(r, kind, length)?;
    r.builtin_root(result)?;
    copy_to(r, result, source, length, 0, host)?;
    Ok(result)
}

fn copy_to(
    r: &mut Realm,
    receiver: V,
    source: V,
    len: usize,
    start: usize,
    host: &mut dyn Host,
) -> R<()> {
    let dest = r.view(receiver)?;
    if start
        .checked_add(len)
        .is_none_or(|end| end > dest.length as usize)
    {
        return Err(range());
    }
    let bytes = len.checked_mul(8).ok_or_else(range)?;
    r.builtin_reserve(bytes)?;
    let mut staged = Vec::with_capacity(bytes);
    for i in 0..len {
        r.builtin_spend(1)?;
        let value = r.builtin_indexed_value(source, i, host)?;
        let bits = r.bigint_to_bits64(value, host)?;
        staged.extend(bits.to_le_bytes());
    }
    if bytes != 0 {
        let target = offset(dest, start)?..offset(dest, start + len)?;
        r.writable_buffer(dest.buffer)?
            .get_mut(target)
            .ok_or_else(range)?
            .copy_from_slice(&staged);
    }
    Ok(())
}

impl TypedArrayProvider for BigIntTypedArrays {
    fn constructor_name(&self, id: u16) -> Option<&'static [u8]> {
        match id as u8 {
            SIGNED if id == u16::from(SIGNED) => Some(b"BigInt64Array"),
            UNSIGNED if id == u16::from(UNSIGNED) => Some(b"BigUint64Array"),
            _ => TypedArrays.constructor_name(id),
        }
    }

    fn prototype_members(&self, id: u16) -> &'static [TypedMember] {
        TypedArrays.prototype_members(id)
    }

    fn get_f64(&self, r: &mut Realm, view: V, index: V, host: &mut dyn Host) -> R<V> {
        TypedArrays.get_f64(r, view, index, host)
    }

    fn is_constructor(&self, id: u16) -> bool {
        self.constructor_name(id).is_some()
    }

    fn global(&self, name: &[u8]) -> Option<u16> {
        match name {
            b"BigInt64Array" => Some(u16::from(SIGNED)),
            b"BigUint64Array" => Some(u16::from(UNSIGNED)),
            _ => TypedArrays.global(name),
        }
    }

    fn property(&self, r: &Realm, receiver: V, name: &[u8]) -> R<Option<V>> {
        if let Ok(view) = r.view(receiver) {
            if bigint_kind(view.kind) {
                let live = r.buffer_bytes(view.buffer).is_ok();
                return Ok(match name {
                    b"buffer" => Some(view.buffer),
                    b"length" => Some(V::number(if live { f64::from(view.length) } else { 0. })),
                    b"byteLength" => Some(V::number(if live {
                        f64::from(view.length) * 8.
                    } else {
                        0.
                    })),
                    b"byteOffset" => {
                        Some(V::number(if live { f64::from(view.offset) } else { 0. }))
                    }
                    _ => None,
                });
            }
        }
        TypedArrays.property(r, receiver, name)
    }

    fn call(&self, r: &mut Realm, id: u16, receiver: V, args: &[V], host: &mut dyn Host) -> R<V> {
        if matches!(id, 11 | 12) {
            return construct(r, id as u8, args, host);
        }
        let Ok(view) = r.view(receiver) else {
            return TypedArrays.call(r, id, receiver, args, host);
        };
        if !bigint_kind(view.kind) {
            return TypedArrays.call(r, id, receiver, args, host);
        }
        let method = TypedArrays
            .prototype_members(2)
            .iter()
            .find(|m| m.id == id)
            .ok_or_else(type_error)?;
        if method.getter {
            return self
                .property(r, receiver, method.name)?
                .ok_or_else(type_error);
        }
        r.buffer_bytes(view.buffer)?;
        let len = view.length as usize;
        match method.name {
            b"slice" | b"subarray" => {
                let a = relative(r, args.first(), len, 0, host)?;
                let b = relative(r, args.get(1), len, len, host)?.max(a);
                let sub = r.allocate_view(BufferView {
                    offset: offset(view, a)?.try_into().map_err(|_| range())?,
                    length: (b - a) as u32,
                    ..view
                })?;
                if method.name == b"subarray" {
                    return Ok(sub);
                }
                r.builtin_root(sub)?;
                construct(r, view.kind, &[sub], host)
            }
            b"fill" => {
                let bits =
                    r.bigint_to_bits64(args.first().copied().unwrap_or(V::UNDEFINED), host)?;
                let a = relative(r, args.get(1), len, 0, host)?;
                let b = relative(r, args.get(2), len, len, host)?.max(a);
                r.builtin_spend(b - a)?;
                let bytes = r.writable_buffer(view.buffer)?;
                for entry in bytes
                    .get_mut(offset(view, a)?..offset(view, b)?)
                    .ok_or_else(range)?
                    .chunks_exact_mut(8)
                {
                    entry.copy_from_slice(&bits.to_le_bytes());
                }
                Ok(receiver)
            }
            b"set" => {
                let start =
                    index(r.builtin_number(args.get(1).copied().unwrap_or(V::UNDEFINED), host)?)?;
                let source = *args.first().ok_or_else(type_error)?;
                let length = r.builtin_array_like_length(source, host)?;
                copy_to(r, receiver, source, length, start, host)?;
                Ok(V::UNDEFINED)
            }
            _ => Err(type_error()),
        }
    }

    fn read(&self, r: &Realm, view: V, i: usize) -> R<Option<V>> {
        TypedArrays.read(r, view, i)
    }

    fn read_value(&self, r: &mut Realm, receiver: V, i: usize) -> R<Option<V>> {
        let (view, bytes) = r.view_bytes(receiver)?;
        if !bigint_kind(view.kind) {
            return TypedArrays.read(r, receiver, i);
        }
        let Some(bytes) = bytes.filter(|_| i < view.length as usize) else {
            return Ok(None);
        };
        let start = offset(view, i)?;
        let bits = u64::from_le_bytes(bytes[start..start + 8].try_into().unwrap());
        r.bigint_from_bits64(bits, view.kind == SIGNED).map(Some)
    }

    fn uint8_elements<'a>(&self, r: &'a Realm, view: V) -> Option<&'a [u8]> {
        TypedArrays.uint8_elements(r, view)
    }

    fn write(&self, r: &mut Realm, receiver: V, i: usize, value: V, host: &mut dyn Host) -> R<()> {
        let view = r.view(receiver)?;
        if !bigint_kind(view.kind) {
            return TypedArrays.write(r, receiver, i, value, host);
        }
        let value = r.bigint_to_bits64(value, host)?;
        if i >= view.length as usize || r.buffer_bytes(view.buffer).is_err() {
            return Ok(());
        }
        let start = offset(view, i)?;
        r.writable_buffer(view.buffer)?[start..start + 8].copy_from_slice(&value.to_le_bytes());
        Ok(())
    }

    fn valid(&self, view: BufferView, bytes: usize, detached: bool) -> bool {
        if !bigint_kind(view.kind) {
            return TypedArrays.valid(view, bytes, detached);
        }
        view.offset.is_multiple_of(8)
            && (detached || offset(view, view.length as usize).is_ok_and(|end| end <= bytes))
    }
}
