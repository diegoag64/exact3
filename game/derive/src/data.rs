//! `#[derive(Data)]`.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Error, Fields, Ident, LitInt, LitStr, Result, Type};

/// What `#[data(...)]` says on a type, a variant or a field.
#[derive(Default)]
struct Attrs {
    name: Option<String>,
    tag: Option<u32>,
    default: bool,
    owned: bool,
}

fn attrs(attrs: &[syn::Attribute]) -> Result<Attrs> {
    let mut out = Attrs::default();
    for attr in attrs.iter().filter(|a| a.path().is_ident("data")) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("name") {
                out.name = Some(meta.value()?.parse::<LitStr>()?.value());
            } else if meta.path.is_ident("tag") {
                out.tag = Some(meta.value()?.parse::<LitInt>()?.base10_parse()?);
            } else if meta.path.is_ident("default") {
                out.default = true;
            } else if meta.path.is_ident("owned") {
                out.owned = true;
            } else {
                return Err(meta.error("expected `name = \"…\"`, `tag = n`, `default` or `owned`"));
            }
            Ok(())
        })?;
    }
    Ok(out)
}

struct Field {
    /// How the field is named in a pattern or a constructor: `x`, or `0`.
    member: syn::Member,
    /// The variable bound to it.
    binding: Ident,
    name: String,
    ty: Type,
    tag: u32,
    default: bool,
    owned: bool,
}

/// The last segment of a type's path: `Vec` for `std::vec::Vec<u8>`.
fn head(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(path) => path.path.segments.last().map(|s| s.ident.to_string()),
        _ => None,
    }
}

/// Reads a struct's or a variant's fields, giving each its tag, and refuses by name
/// what the type's path already shows cannot be saved.
fn fields(fields: &Fields, variant: bool) -> Result<Vec<Field>> {
    let mut out: Vec<Field> = Vec::new();
    for (i, field) in fields.iter().enumerate() {
        let a = attrs(&field.attrs)?;
        let name = field.ident.as_ref().map_or(i.to_string(), Ident::to_string);
        if variant && a.default {
            let message = "`default` is for a struct's field: a variant is saved whole";
            return Err(Error::new(field.span(), message));
        }
        let refuse =
            |why: String| Err(Error::new(field.ty.span(), format!("field `{name}` {why}")));
        match head(&field.ty).as_deref() {
            Some(kind @ ("Vec" | "String")) if !a.owned => {
                return refuse(format!(
                    "is a growing `{kind}`: use the fixed-capacity `Seq<T, N>` or `Str<N>`, \
                     or mark it `#[data(owned)]` to accept that a page copy clones it"
                ));
            }
            Some(kind @ ("Cell" | "RefCell" | "UnsafeCell" | "OnceCell" | "Mutex" | "RwLock")) => {
                return refuse(format!(
                    "has interior mutability (`{kind}`): saved state changes only through a write"
                ));
            }
            _ => {}
        }
        let tag = a.tag.unwrap_or(out.last().map_or(0, |f: &Field| f.tag + 1));
        if out.iter().any(|f| f.tag == tag) {
            return Err(Error::new(field.span(), format!("tag {tag} is used twice")));
        }
        out.push(Field {
            member: field
                .ident
                .clone()
                .map_or(syn::Member::Unnamed(i.into()), syn::Member::Named),
            binding: format_ident!("f{i}"),
            name,
            ty: field.ty.clone(),
            tag,
            default: a.default,
            owned: a.owned,
        });
    }
    Ok(out)
}

/// The fields' slots, the inline test and the checks, shared by structs and variants.
struct Parts {
    slots: Vec<TokenStream>,
    inline: Vec<TokenStream>,
    checks: Vec<TokenStream>,
}

/// Each field's slot: its tag, name, shape, step and default.
fn parts(fields: &[Field], parts: &mut Parts) {
    for f in fields {
        let (ty, tag, name, default) = (&f.ty, f.tag, &f.name, f.default);
        parts.slots.push(quote! {
            __d::Slot { tag: #tag, name: #name, shape: <#ty as __d::Data>::shape, skip: __d::skip::<#ty>, default: #default }
        });
        if f.owned {
            parts.inline.push(quote!(false));
            parts
                .checks
                .push(quote_spanned!(ty.span()=> owned::<#ty>();));
        } else {
            parts
                .inline
                .push(quote_spanned!(ty.span()=> <#ty as __d::SavedField>::INLINE));
        }
    }
}

pub fn derive(input: TokenStream) -> Result<TokenStream> {
    let input: DeriveInput = syn::parse2(input)?;
    if !input.generics.params.is_empty() {
        let message = "`Data` is derived for a type without parameters";
        return Err(Error::new(input.generics.span(), message));
    }
    let ty = &input.ident;
    let name = attrs(&input.attrs)?.name.unwrap_or(ty.to_string());
    let mut p = Parts {
        slots: Vec::new(),
        inline: Vec::new(),
        checks: Vec::new(),
    };
    let Shell {
        encode,
        decode,
        shape,
        skip,
        table,
    } = match &input.data {
        Data::Struct(data) => {
            let fields = fields(&data.fields, false)?;
            parts(&fields, &mut p);
            record(&fields, &p.slots)
        }
        Data::Enum(data) => {
            let mut variants = Vec::new();
            for v in &data.variants {
                let tag = attrs(&v.attrs)?.tag;
                let tag = tag.unwrap_or(variants.last().map_or(0, |(_, t, _): &(_, u32, _)| t + 1));
                if variants.iter().any(|(_, t, _)| *t == tag) {
                    return Err(Error::new(v.span(), format!("tag {tag} is used twice")));
                }
                variants.push((&v.ident, tag, fields(&v.fields, true)?));
            }
            choice(&variants, &mut p)
        }
        Data::Union(_) => return Err(Error::new(Span::call_site(), "a union has no encoding")),
    };
    let (inline, checks) = (&p.inline, &p.checks);
    let copy = format!(
        "`{ty}` holds only inline fields, so its pages are copied as bytes: add \
         `#[derive(Clone, Copy)]`"
    );
    Ok(quote! {
        const _: () = {
            use ::exact_game_core::data as __d;
            use __d::NotCopy as _;
            const ID: u64 = __d::fnv1a(#name.as_bytes());
            #table
            #[allow(unused_variables)]
            impl __d::Data for #ty {
                fn encode(&self, w: &mut __d::Writer) {
                    #encode
                }
                fn decode(r: &mut __d::Reader) -> ::core::result::Result<Self, __d::DecodeError> {
                    #decode
                }
                fn shape() -> __d::Shape {
                    #shape
                }
                fn skip(r: &mut __d::Reader) -> ::core::result::Result<(), __d::DecodeError> {
                    #skip
                }
            }
            impl __d::Named for #ty {
                const NAME: &'static str = #name;
            }
            impl __d::SavedField for #ty {
                const INLINE: bool = true #(&& #inline)*;
            }
            const _: () = assert!(
                !<#ty as __d::SavedField>::INLINE || <__d::IsCopy<#ty>>::YES,
                #copy
            );
            #[allow(dead_code)]
            fn checks() {
                fn owned<T: __d::OwnedField>() {}
                #(#checks)*
            }
        };
    })
}

/// What the derive writes for one type: its typed shell and its static table.
struct Shell {
    encode: TokenStream,
    decode: TokenStream,
    shape: TokenStream,
    skip: TokenStream,
    table: TokenStream,
}

/// A struct: its fields in order, with no tags on the wire. A save whose header
/// records other fields for this id is planned by the driver (`Cursor`).
fn record(fields: &[Field], slots: &[TokenStream]) -> Shell {
    let members: Vec<_> = fields.iter().map(|f| &f.member).collect();
    let reads = fields.iter().map(|f| {
        if f.default {
            quote!(c.or_default(r)?)
        } else {
            quote!(c.field(r)?)
        }
    });
    let decode = quote! {
        let mut c = __d::Cursor::default();
        c.plan(r, ID, SLOTS)?;
        let value = Self { #(#members: #reads,)* };
        c.finish(r);
        Ok(value)
    };
    let name_of = quote!(__d::shown(<Self as __d::Named>::NAME));
    Shell {
        encode: quote!(#(__d::Data::encode(&self.#members, w);)*),
        decode,
        shape: quote! {
            __d::Shape::Record(__d::Record { id: ID, name: #name_of, fields: __d::fields(SLOTS) })
        },
        skip: quote!(__d::step(r, ID, SLOTS)),
        table: quote!(static SLOTS: &[__d::Slot] = &[#(#slots),*];),
    }
}

/// An enum: a `u32` variant tag, then that variant's fields in order.
fn choice(variants: &[(&Ident, u32, Vec<Field>)], p: &mut Parts) -> Shell {
    let (mut encodes, mut decodes, mut alts) = (Vec::new(), Vec::new(), Vec::new());
    for (ident, tag, fields) in variants {
        let start = p.slots.len();
        parts(fields, p);
        let (members, bindings): (Vec<_>, Vec<_>) =
            fields.iter().map(|f| (&f.member, &f.binding)).unzip();
        let (name, slots) = (ident.to_string(), &p.slots[start..]);
        encodes.push(quote! {
            Self::#ident { #(#members: #bindings),* } => {
                w.u32(#tag);
                #(__d::Data::encode(#bindings, w);)*
            }
        });
        decodes.push(quote!(#tag => Ok(Self::#ident { #(#members: __d::Data::decode(r)?),* }),));
        alts.push(quote! {
            __d::Alt { tag: #tag, name: __d::shown(#name), slots: &[#(#slots),*] }
        });
    }
    let decode = quote! {
        match r.u32()? {
            #(#decodes)*
            tag => Err(__d::DecodeError::UnknownVariant { ty: ID, tag }),
        }
    };
    let shape = quote! {
        __d::Shape::Enum(__d::Enum {
            id: ID,
            name: __d::shown(<Self as __d::Named>::NAME),
            variants: __d::variants(ALTS),
        })
    };
    Shell {
        encode: quote!(match self { #(#encodes)* }),
        decode,
        shape,
        skip: quote!(__d::step_variant(r, ID, ALTS)),
        table: quote!(static ALTS: &[__d::Alt] = &[#(#alts),*];),
    }
}
