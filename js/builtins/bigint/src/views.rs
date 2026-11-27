use super::{range, type_error, BuiltinResult as R};
use exact_js_typed_arrays::{index, TypedArrays};
use exact_js_vm::{BufferView, HandleKind, JsValue as V, Realm, TypedArrayProvider, TypedMember};
use exact_js_vm_api::Host;

pub struct BigIntTypedArrays;

const SIGNED: u8 = 11;
const UNSIGNED: u8 = 12;

fn bigint_kind(kind: u8) -> bool {
    matches!(kind, SIGNED | UNSIGNED)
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
        tracking: false,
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
        let tracking = length.is_none() && r.buffer_bounds(source)?.max.is_some();
        let length = match length {
            Some(length) if length <= remaining / 8 => length,
            None if tracking || remaining % 8 == 0 => remaining / 8,
            _ => return Err(range()),
        };
        return r.allocate_view(BufferView {
            buffer: source,
            kind,
            offset: start as u32,
            length: length as u32,
            tracking,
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
    if source.reference().map(|(kind, _)| kind) == Some(HandleKind::TypedArray) {
        if !r.view(source).is_ok_and(|view| bigint_kind(view.kind)) {
            return Err(type_error());
        }
        copy_to(r, r.view(result)?, source, length, 0)?;
    } else {
        r.typed_set_array_like(result, source, 0, Some(length), host)?;
    }
    Ok(result)
}

/// Copies `len` elements of the 64-bit view `source` into `dest` from `start`.
/// No script runs: the elements are read as bits and staged, so an overlap
/// of one buffer copies the source as it was.
fn copy_to(r: &mut Realm, dest: BufferView, source: V, len: usize, start: usize) -> R<()> {
    if start
        .checked_add(len)
        .is_none_or(|end| end > dest.length as usize)
    {
        return Err(range());
    }
    let bytes = len.checked_mul(8).ok_or_else(range)?;
    r.builtin_reserve(bytes)?;
    r.builtin_spend(len)?;
    let (from, data) = r.view_bytes(source)?;
    let first = from.offset as usize;
    let staged = data
        .and_then(|data| data.get(first..first + bytes))
        .ok_or_else(type_error)?
        .to_vec();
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

    fn constructor_members(&self, id: u16) -> &'static [TypedMember] {
        TypedArrays.constructor_members(id)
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
        if r.view(receiver).is_ok_and(|view| bigint_kind(view.kind)) {
            return TypedArrays.view_property(r, receiver, name, 8);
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
        if let Some(method) = TypedArrays.extended_method(id) {
            return r.typed_array_method(method, receiver, args, host, 8);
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
        match method.name {
            b"slice" => r.typed_slice(receiver, args, host),
            b"subarray" => r.typed_subarray(receiver, args, host),
            b"fill" => r.typed_fill(receiver, args, host),
            b"set" => {
                let start =
                    index(r.builtin_number(args.get(1).copied().unwrap_or(V::UNDEFINED), host)?)?;
                let source = *args.first().ok_or_else(type_error)?;
                if source.reference().map(|(kind, _)| kind) != Some(HandleKind::TypedArray) {
                    r.typed_set_array_like(receiver, source, start, None, host)?;
                    return Ok(V::UNDEFINED);
                }
                // ECMA-262 §23.2.3.26.1: both views are witnessed, and no
                // script runs before the copy.
                let (dest, bytes) = r.view_bytes(receiver)?;
                bytes.ok_or_else(type_error)?;
                let (from, bytes) = r.view_bytes(source)?;
                bytes.ok_or_else(type_error)?;
                if !bigint_kind(from.kind) {
                    return Err(type_error());
                }
                copy_to(r, dest, source, from.length as usize, start)?;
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
        let raw = bytes.get(start..start + 8).ok_or_else(range)?;
        let bits = u64::from_le_bytes(raw.try_into().map_err(|_| range())?);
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
        // ECMA-262 TypedArraySetElement (§10.4.5): the conversion can run
        // script that resizes or detaches the buffer, so the view is read
        // again after it, and an index it no longer holds stores nothing.
        let value = r.bigint_to_bits64(value, host)?;
        let (view, bytes) = r.view_bytes(receiver)?;
        if bytes.is_none() || i >= view.length as usize {
            return Ok(());
        }
        let start = offset(view, i)?;
        r.writable_buffer(view.buffer)?
            .get_mut(start..start + 8)
            .ok_or_else(range)?
            .copy_from_slice(&value.to_le_bytes());
        Ok(())
    }

    fn width(&self, kind: u8) -> Option<usize> {
        if bigint_kind(kind) {
            Some(8)
        } else {
            TypedArrays.width(kind)
        }
    }

    fn valid(&self, view: BufferView, bytes: usize, detached: bool) -> bool {
        if !bigint_kind(view.kind) {
            return TypedArrays.valid(view, bytes, detached);
        }
        view.offset.is_multiple_of(8)
            && (detached || offset(view, view.length as usize).is_ok_and(|end| end <= bytes))
    }
}
