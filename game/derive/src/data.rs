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

/// `Shape` fields, the inline test and the checks, shared by structs and variants.
struct Parts {
    shapes: Vec<TokenStream>,
    inline: Vec<TokenStream>,
    checks: Vec<TokenStream>,
}

fn parts(fields: &[Field], parts: &mut Parts) {
    for f in fields {
        let (ty, tag, name) = (&f.ty, f.tag, &f.name);
        parts.shapes.push(quote! {
            __d::Field { tag: #tag, name: #name, shape: <#ty as __d::Data>::shape() }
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
        shapes: Vec::new(),
        inline: Vec::new(),
        checks: Vec::new(),
    };
    let (encode, decode, shape) = match &input.data {
        Data::Struct(data) => {
            let fields = fields(&data.fields, false)?;
            parts(&fields, &mut p);
            record(&fields, &p.shapes)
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

/// A struct: its fields in order, with no tags on the wire. A save whose header
/// records other fields for this id is decoded field by field.
fn record(fields: &[Field], shapes: &[TokenStream]) -> (TokenStream, TokenStream, TokenStream) {
    let (members, bindings): (Vec<_>, Vec<_>) =
        fields.iter().map(|f| (&f.member, &f.binding)).unzip();
    let tags: Vec<_> = fields.iter().map(|f| f.tag).collect();
    let absent = fields.iter().map(|f| {
        let tag = f.tag;
        if f.default {
            quote!(::core::default::Default::default())
        } else {
            quote!(return Err(__d::DecodeError::MissingField { ty: ID, tag: #tag }))
        }
    });
    let encode = quote!(#(__d::Data::encode(&self.#members, w);)*);
    let decode = quote! {
        if let Some(saved) = r.saved_fields(ID) {
            #(let mut #bindings = None;)*
            for tag in saved.iter() {
                match *tag {
                    #(#tags => #bindings = Some(__d::Data::decode(r)?),)*
                    tag => return Err(__d::DecodeError::UnknownField { ty: ID, tag }),
                }
            }
            return Ok(Self {
                #(#members: match #bindings {
                    Some(value) => value,
                    None => #absent,
                },)*
            });
        }
        Ok(Self { #(#members: __d::Data::decode(r)?,)* })
    };
    let name_of = quote!(<Self as __d::Named>::NAME);
    let shape = quote! {
        __d::Shape::Record(__d::Record { id: ID, name: #name_of, fields: vec![#(#shapes),*] })
    };
    (encode, decode, shape)
}

/// An enum: a `u32` variant tag, then that variant's fields in order.
fn choice(
    variants: &[(&Ident, u32, Vec<Field>)],
    p: &mut Parts,
) -> (TokenStream, TokenStream, TokenStream) {
    let (mut encodes, mut decodes, mut shapes) = (Vec::new(), Vec::new(), Vec::new());
    for (ident, tag, fields) in variants {
        let start = p.shapes.len();
        parts(fields, p);
        let (members, bindings): (Vec<_>, Vec<_>) =
            fields.iter().map(|f| (&f.member, &f.binding)).unzip();
        let (name, field_shapes) = (ident.to_string(), &p.shapes[start..]);
        encodes.push(quote! {
            Self::#ident { #(#members: #bindings),* } => {
                w.u32(#tag);
                #(__d::Data::encode(#bindings, w);)*
            }
        });
        decodes.push(quote!(#tag => Ok(Self::#ident { #(#members: __d::Data::decode(r)?),* }),));
        shapes.push(quote! {
            __d::Variant { tag: #tag, name: #name, fields: vec![#(#field_shapes),*] }
        });
    }
    let encode = quote!(match self { #(#encodes)* });
    let decode = quote! {
        match r.u32()? {
            #(#decodes)*
            tag => Err(__d::DecodeError::UnknownVariant { ty: ID, tag }),
        }
    };
    let shape = quote! {
        __d::Shape::Enum(__d::Enum {
            id: ID,
            name: <Self as __d::Named>::NAME,
            variants: vec![#(#shapes),*],
        })
    };
    (encode, decode, shape)
}
