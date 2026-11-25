use crate::*;
pub(crate) const FRAME_MAGIC: &[u8; 4] = b"EGPU";
pub(crate) const FRAME_VERSION: u32 = 4;

/// A malformed wire record; the context names the field type to repair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodeError(pub &'static str);
pub(crate) struct Reader<'a>(pub &'a [u8]);
impl Reader<'_> {
    pub(crate) fn take(&mut self, n: usize) -> Result<&[u8], DecodeError> {
        let part = self.0.get(..n).ok_or(DecodeError("truncated field"))?;
        self.0 = &self.0[n..];
        Ok(part)
    }
}
pub(crate) trait Wire: Sized {
    fn put(&self, out: &mut Vec<u8>);
    fn get(input: &mut Reader<'_>) -> Result<Self, DecodeError>;
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn examples() -> Vec<Self>;
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn schema() -> String;
}
macro_rules! number {
    ($($t:ty),*) => {$ (
        impl Wire for $t {
            fn put(&self, out: &mut Vec<u8>) { out.extend(self.to_le_bytes()); }
            fn get(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
                Ok(Self::from_le_bytes(r.take(size_of::<Self>())?.try_into().map_err(|_| DecodeError("number"))?))
            }
            #[cfg(any(test, not(target_arch = "wasm32")))]
            fn examples() -> Vec<Self> { vec![0, 1, Self::MAX] }
            #[cfg(any(test, not(target_arch = "wasm32")))]
            fn schema() -> String { format!("{:?}", stringify!($t)) }
        }
    )*};
}
number!(u8, u32, i32, u64);
impl Wire for bool {
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn schema() -> String {
        "\"bool\"".into()
    }
    fn put(&self, out: &mut Vec<u8>) {
        u8::from(*self).put(out);
    }
    fn get(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match u8::get(r)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(DecodeError("bool")),
        }
    }
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn examples() -> Vec<Self> {
        vec![false, true]
    }
}
impl<T: Wire> Wire for Vec<T> {
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn schema() -> String {
        format!("{{\"vec\":{}}}", T::schema())
    }
    fn put(&self, out: &mut Vec<u8>) {
        (self.len() as u64).put(out);
        for value in self {
            value.put(out);
        }
    }
    fn get(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let n = usize::try_from(u64::get(r)?).map_err(|_| DecodeError("length overflow"))?;
        if n > r.0.len() {
            return Err(DecodeError("length exceeds input"));
        }
        (0..n).map(|_| T::get(r)).collect()
    }
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn examples() -> Vec<Self> {
        vec![vec![], T::examples()]
    }
}
impl<T: Wire> Wire for Option<T> {
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn schema() -> String {
        format!("{{\"option\":{}}}", T::schema())
    }
    fn put(&self, out: &mut Vec<u8>) {
        self.is_some().put(out);
        if let Some(v) = self {
            v.put(out);
        }
    }
    fn get(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        if bool::get(r)? {
            Ok(Some(T::get(r)?))
        } else {
            Ok(None)
        }
    }
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn examples() -> Vec<Self> {
        std::iter::once(None)
            .chain(T::examples().into_iter().map(Some))
            .collect()
    }
}
impl<T: Wire, const N: usize> Wire for [T; N] {
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn schema() -> String {
        format!("{{\"array\":[{},{}]}}", N, T::schema())
    }
    fn put(&self, out: &mut Vec<u8>) {
        for v in self {
            v.put(out);
        }
    }
    fn get(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        (0..N)
            .map(|_| T::get(r))
            .collect::<Result<Vec<_>, _>>()?
            .try_into()
            .map_err(|_| DecodeError("array"))
    }
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn examples() -> Vec<Self> {
        let mut out = vec![std::array::from_fn(|_| T::examples().remove(0))];
        for field in 0..N {
            for value in 0..T::examples().len() {
                out.push(std::array::from_fn(|i| {
                    T::examples().swap_remove(if i == field { value } else { 0 })
                }));
            }
        }
        out
    }
}
macro_rules! record {
    ($name:ident { $($field:ident : $ty:ty),* $(,)? }) => {
        #[doc = concat!(stringify!($name), " is a wire record; invalid uses are refused by validate.")]
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct $name { $(pub $field: $ty),* }
        impl crate::wire::Wire for $name {
            #[cfg(any(test, not(target_arch = "wasm32")))]
            fn schema() -> String {
                format!("{{\"record\":[{}]}}", [$(format!("[{:?},{}]", stringify!($field), <$ty as crate::wire::Wire>::schema())),*].join(","))
            }
            fn put(&self, out: &mut Vec<u8>) { let Self { $($field),* } = self; $($field.put(out);)* }
            fn get(r: &mut crate::wire::Reader<'_>) -> Result<Self, DecodeError> { Ok(Self { $($field: <$ty as crate::wire::Wire>::get(r)?),* }) }
            #[cfg(any(test, not(target_arch = "wasm32")))]
            fn examples() -> Vec<Self> {
                let base = Self { $($field: <$ty as crate::wire::Wire>::examples().remove(0)),* };
                let mut all = vec![base.clone()];
                $(for value in <$ty as crate::wire::Wire>::examples() { let mut next = base.clone(); next.$field = value; all.push(next); })*
                all
            }
        }
    };
}
#[cfg(any(test, not(target_arch = "wasm32")))]
macro_rules! variant_cases {
    ($out:ident, $name:ident, $variant:ident, [$($field:ident:$ty:ty),*];) => {};
    ($out:ident, $name:ident, $variant:ident, [$($field:ident:$ty:ty),*]; $next:ident:$next_ty:ty $(,$rest:ident:$rest_ty:ty)*) => {
        for value in <$next_ty as crate::wire::Wire>::examples() {
            $(let $field=<$ty as crate::wire::Wire>::examples().remove(0); let _=&$field;)*
            let $next=value;
            $out.push($name::$variant($($field),*));
        }
        crate::wire::variant_cases!($out,$name,$variant,[$($field:$ty),*];$($rest:$rest_ty),*);
    };
}
#[cfg(any(test, not(target_arch = "wasm32")))]
macro_rules! named_cases {
    ($out:ident, $name:ident, $variant:ident, [$($field:ident:$ty:ty),*];) => {};
    ($out:ident, $name:ident, $variant:ident, [$($field:ident:$ty:ty),*]; $next:ident:$next_ty:ty $(,$rest:ident:$rest_ty:ty)*) => {
        for value in <$next_ty as crate::wire::Wire>::examples() {
            $(let $field=<$ty as crate::wire::Wire>::examples().remove(0); let _=&$field;)*
            let $next=value;
            $out.push($name::$variant {$($field),*});
        }
        crate::wire::named_cases!($out,$name,$variant,[$($field:$ty),*];$($rest:$rest_ty),*);
    };
}
macro_rules! variants {
    ($name:ident { $($variant:ident $(($($field:ident : $ty:ty),*))? $({$($key:ident : $kind:ty),*})? = $tag:literal),* $(,)? }) => {
        #[doc = concat!(stringify!($name), " is a closed wire choice; unknown tags are refused by decode.")]
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub enum $name { $($variant $(($($ty),*))? $({$($key:$kind),*})?),* }
        impl crate::wire::Wire for $name {
            #[cfg(any(test, not(target_arch = "wasm32")))]
            fn schema() -> String {
                format!("{{\"variants\":[{}]}}", [$({
                    let fields: Vec<String> = vec![$($(format!("[{:?},{}]", stringify!($field), <$ty as crate::wire::Wire>::schema())),*)? $($(format!("[{:?},{}]", stringify!($key), <$kind as crate::wire::Wire>::schema())),*)?];
                    format!("[{}, {:?}, [{}]]", $tag, stringify!($variant), fields.join(","))
                }),*].join(","))
            }
            fn put(&self, out: &mut Vec<u8>) { match self { $(Self::$variant $(($($field),*))? $({$($key),*})? => { ($tag as u32).put(out); $($($field.put(out);)*)? $($($key.put(out);)*)? }),* } }
            fn get(r: &mut crate::wire::Reader<'_>) -> Result<Self, DecodeError> {
                match <u32 as crate::wire::Wire>::get(r)? { $($tag => Ok(Self::$variant $(( $(<$ty as crate::wire::Wire>::get(r)?),* ))? $({$($key:<$kind as crate::wire::Wire>::get(r)?),*})?)),*, _ => Err(DecodeError(stringify!($name))) }
            }
            #[cfg(any(test, not(target_arch = "wasm32")))]
            fn examples() -> Vec<Self> {
                #[allow(unused_mut)] // Payload-free enums have no field mutations.
                let mut all = vec![$(Self::$variant $(($(<$ty as crate::wire::Wire>::examples().remove(0)),*))? $({$($key:<$kind as crate::wire::Wire>::examples().remove(0)),*})?),*];
                $(
                    $(crate::wire::variant_cases!(all,Self,$variant,[$($field:$ty),*];$($field:$ty),*);)?
                    $(crate::wire::named_cases!(all,Self,$variant,[$($key:$kind),*];$($key:$kind),*);)?
                )*
                all
            }
        }
    };
}
#[cfg(any(test, not(target_arch = "wasm32")))]
pub(crate) use {named_cases, variant_cases};
pub(crate) use {record, variants};

/// Encodes every bit, including floating point payloads; schema version is three.
pub fn encode(frame: &Frame) -> Vec<u8> {
    encode_inner(
        frame,
        #[cfg(test)]
        0,
    )
}
pub(crate) fn encode_inner(frame: &Frame, #[cfg(test)] fault: u8) -> Vec<u8> {
    #[cfg(test)]
    let mutated;
    #[cfg(test)]
    let frame = if fault != 0 {
        mutated = Frame {
            commands: if fault == 1 {
                vec![]
            } else {
                frame.commands.clone()
            },
            bytes: if fault == 2 {
                vec![]
            } else {
                frame.bytes.clone()
            },
        };
        &mutated
    } else {
        frame
    };
    let mut out = FRAME_MAGIC.to_vec();
    FRAME_VERSION.put(&mut out);
    frame.put(&mut out);
    checksum(&out).put(&mut out);
    out
}
/// Refuses unknown versions, tags, overflow, truncation and trailing bytes.
pub fn decode(bytes: &[u8]) -> Result<Frame, DecodeError> {
    let end = bytes
        .len()
        .checked_sub(8)
        .ok_or(DecodeError("truncated checksum"))?;
    let mut footer = Reader(&bytes[end..]);
    if u64::get(&mut footer)? != checksum(&bytes[..end]) {
        return Err(DecodeError("checksum mismatch"));
    }
    let mut r = Reader(&bytes[..end]);
    if r.take(4)? != FRAME_MAGIC || u32::get(&mut r)? != FRAME_VERSION {
        return Err(DecodeError("magic or version"));
    }
    let frame = Frame::get(&mut r)?;
    if !r.0.is_empty() {
        return Err(DecodeError("trailing bytes"));
    }
    Ok(frame)
}
pub(crate) fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |sum, byte| {
        (sum ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}
