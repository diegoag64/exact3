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
    unit: Option<String>,
    retired: Vec<u32>,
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
            } else if meta.path.is_ident("unit") {
                let unit = meta.value()?.parse::<LitStr>()?;
                if !["ticks", "srgb8"].contains(&unit.value().as_str()) {
                    return Err(Error::new(unit.span(), "a unit is `ticks` or `srgb8`"));
                }
                out.unit = Some(unit.value());
            } else if meta.path.is_ident("retired") {
                let value = meta.value()?;
                let content;
                syn::bracketed!(content in value);
                let tags =
                    syn::punctuated::Punctuated::<LitInt, syn::Token![,]>::parse_terminated(
                        &content,
                    )?;
                for lit in tags {
                    let tag: u32 = lit.base10_parse()?;
                    if out.retired.contains(&tag) {
                        return Err(Error::new(
                            lit.span(),
                            format!("retired tag {tag} is listed twice"),
                        ));
                    }
                    out.retired.push(tag);
                }
            } else {
                return Err(meta.error(
                    "expected `name = \"…\"`, `tag = n`, `default`, `owned`, `unit = \"…\"` or `retired = [...]`",
                ));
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
    explicit_tag: bool,
    default: bool,
    owned: bool,
    unit: String,
    hint: Option<TokenStream>,
}

/// The last segment of a type's path: `Vec` for `std::vec::Vec<u8>`.
fn head(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(path) => path.path.segments.last().map(|s| s.ident.to_string()),
        _ => None,
    }
}

/// Reads a struct's or a variant's fields, giving each its tag, and refuses by name
/// what the type's path already shows cannot be saved, or any tag listed in `retired`.
fn fields(fields: &Fields, retired: &[u32]) -> Result<Vec<Field>> {
    let mut out: Vec<Field> = Vec::new();
    for (i, field) in fields.iter().enumerate() {
        let a = attrs(&field.attrs)?;
        let name = field.ident.as_ref().map_or(i.to_string(), Ident::to_string);
        if !a.retired.is_empty() {
            return Err(Error::new(
                field.span(),
                "`retired = [...]` belongs on the struct or enum variant, not a field",
            ));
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
        let explicit_tag = a.tag.is_some();
        let tag = a.tag.unwrap_or(out.last().map_or(0, |f: &Field| f.tag + 1));
        if out.iter().any(|f| f.tag == tag) {
            return Err(Error::new(field.span(), format!("tag {tag} is used twice")));
        }
        if retired.contains(&tag) {
            return Err(Error::new(
                field.span(),
                format!("tag {tag} is listed in `retired` and cannot be reused by field `{name}`"),
            ));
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
            explicit_tag,
            default: a.default,
            owned: a.owned,
            unit: a.unit.unwrap_or_default(),
            hint: hint(&field.attrs)?,
        });
    }
    Ok(out)
}

/// What a tool is told of a struct's or a variant's fields ([`About`]): each
/// default's encoder, each unit, and the form the fields are declared in.
fn told(fields: &[Field], form: &Fields) -> TokenStream {
    let told = fields.iter().map(|f| {
        let (ty, unit) = (&f.ty, &f.unit);
        let default = match f.default {
            true => quote!(Some(|w: &mut __d::Writer| {
                __d::Data::encode(&<#ty as ::core::default::Default>::default(), w)
            })),
            false => quote!(None),
        };
        let about = match &f.hint {
            Some(hint) => quote!(|| __d::About::Hint(<#ty as __d::Data>::about, #hint)),
            None => quote!(<#ty as __d::Data>::about),
        };
        quote!(__d::Told { default: #default, unit: #unit, about: #about })
    });
    let form = match form {
        Fields::Named(_) => quote!(__d::Form::Named),
        Fields::Unnamed(_) => quote!(__d::Form::Positional),
        Fields::Unit => quote!(__d::Form::Unit),
    };
    quote!(__d::Fields { form: #form, fields: &[#(#told),*], marked: &__d::DESCRIBED })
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
        let (ty, tag, name) = (&f.ty, f.tag, &f.name);
        let default = match f.default {
            true => quote!(Some(|w: &mut __d::Writer| {
                __d::Data::encode(&<#ty as ::core::default::Default>::default(), w)
            })),
            false => quote!(None),
        };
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
    let ty_attrs = attrs(&input.attrs)?;
    let name = ty_attrs.name.unwrap_or(ty.to_string());
    let mut p = Parts {
        slots: Vec::new(),
        inline: Vec::new(),
        checks: Vec::new(),
    };
    let short = ty.to_string();
    let Shell {
        encode,
        decode,
        shape,
        skip,
        table,
        about,
        printed,
    } = match &input.data {
        Data::Struct(data) => {
            let fields = fields(&data.fields, &ty_attrs.retired)?;
            parts(&fields, &mut p);
            let told = told(&fields, &data.fields);
            let mut shell = record(&fields, &p.slots, &ty_attrs.retired);
            shell.about = quote!(__d::About::Record(#short, #told));
            shell
        }
        Data::Enum(data) => {
            if !ty_attrs.retired.is_empty() {
                return Err(Error::new(
                    input.ident.span(),
                    "`retired = [...]` belongs on each enum variant, not on the enum itself",
                ));
            }
            let mut variants = Vec::new();
            for v in &data.variants {
                let va = attrs(&v.attrs)?;
                let tag = va.tag.unwrap_or(
                    variants
                        .last()
                        .map_or(0, |(_, t, _, _): &(_, u32, _, _)| t + 1),
                );
                if variants.iter().any(|(_, t, _, _)| *t == tag) {
                    return Err(Error::new(v.span(), format!("tag {tag} is used twice")));
                }
                let vf = fields(&v.fields, &va.retired)?;
                variants.push((&v.ident, tag, vf, va.retired));
            }
            let pairs = data.variants.iter().zip(&variants);
            let told = pairs.map(|(v, (_, _, f, _))| told(f, &v.fields));
            let mut shell = choice(ty, &name, &variants, &mut p);
            shell.about = quote!(__d::About::Enum(#short, &[#(#told),*]));
            shell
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
            const __DATA_ID: u64 = __d::fnv1a(#name.as_bytes());
            #table
            static __DATA_ABOUT: __d::About = #about;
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
                fn about() -> __d::About {
                    __DATA_ABOUT
                }
            }
            impl __d::Named for #ty {
                const NAME: &'static str = #name;
            }
            #printed
            impl __d::SavedField for #ty {
                const INLINE: bool = true #(&& #inline)*;
            }
            const _: () = assert!(
                !<#ty as __d::SavedField>::INLINE || <__d::IsCopy<#ty>>::YES,
                #copy
            );
            #[allow(dead_code)]
            fn __data_checks() {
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
    /// Filled in by the caller, which knows how the fields are written.
    about: TokenStream,
    /// An enum's variants' fingerprints (`Printed`); nothing for a struct.
    printed: TokenStream,
}

/// A struct: its fields in order, with no tags on the wire. A save whose header
/// records other fields for this id is planned by the driver (`Cursor`).
fn record(fields: &[Field], slots: &[TokenStream], retired: &[u32]) -> Shell {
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
        c.plan(r, __DATA_ID, __DATA_SLOTS)?;
        let value = Self { #(#members: #reads,)* };
        c.finish(r);
        Ok(value)
    };
    let name_of = quote!(__d::shown(<Self as __d::Named>::NAME));
    Shell {
        encode: quote!(#(__d::Data::encode(&self.#members, w);)*),
        decode,
        shape: quote! {
            __d::Shape::Record(__d::Record {
                id: __DATA_ID,
                name: #name_of,
                fields: __d::fields(__DATA_SLOTS),
                retired: __d::Retired(vec![#(#retired),*]),
            })
        },
        skip: quote!(__d::step(r, __DATA_ID, __DATA_SLOTS)),
        table: quote!(static __DATA_SLOTS: &[__d::Slot] = &[#(#slots),*];),
        about: TokenStream::new(),
        printed: TokenStream::new(),
    }
}

/// An enum: a `u32` variant tag, then that variant's fields in order. Variants
/// declaring `default`, `retired`, or explicit tags emit a `Cursor` shell; all
/// other variants decode directly with zero extra overhead (LLP 1183.017 S2).
fn choice(
    ty: &Ident,
    enum_name: &str,
    variants: &[(&Ident, u32, Vec<Field>, Vec<u32>)],
    p: &mut Parts,
) -> Shell {
    let (mut encodes, mut decodes, mut alts) = (Vec::new(), Vec::new(), Vec::new());
    let mut prints = Vec::new();
    for (vi, (ident, tag, fields, retired)) in variants.iter().enumerate() {
        let start = p.slots.len();
        parts(fields, p);
        let (members, bindings): (Vec<_>, Vec<_>) =
            fields.iter().map(|f| (&f.member, &f.binding)).unzip();
        let (name, slots) = (ident.to_string(), &p.slots[start..]);
        let planned = fields.iter().any(|f| f.default || f.explicit_tag) || !retired.is_empty();
        encodes.push(quote! {
            Self::#ident { #(#members: #bindings),* } => {
                w.u32(#tag);
                #(__d::Data::encode(#bindings, w);)*
            }
        });
        if planned {
            let reads = fields.iter().map(|f| {
                if f.default {
                    quote!(c.or_default(r)?)
                } else {
                    quote!(c.field(r)?)
                }
            });
            decodes.push(quote! {
                #tag => {
                    let mut c = __d::Cursor::default();
                    c.plan(r, __DATA_ALTS[#vi].id, __DATA_ALTS[#vi].slots)?;
                    let value = Self::#ident { #(#members: #reads,)* };
                    c.finish(r);
                    Ok(value)
                }
            });
        } else {
            decodes
                .push(quote!(#tag => Ok(Self::#ident { #(#members: __d::Data::decode(r)?),* }),));
        }
        alts.push(quote! {
            __d::Alt {
                id: __d::variant_id(__DATA_ID, #tag),
                tag: #tag,
                name: __d::shown(#name),
                slots: &[#(#slots),*],
                retired: &[#(#retired),*],
                planned: #planned,
            }
        });
        prints.push(quote!((#tag, __d::variant_fingerprint(#enum_name, #name))));
    }
    let decode = quote! {
        match r.u32()? {
            #(#decodes)*
            tag => Err(__d::DecodeError::UnknownVariant { ty: __DATA_ID, tag }),
        }
    };
    let shape = quote! {
        __d::Shape::Enum(__d::Enum {
            id: __DATA_ID,
            name: __d::shown(<Self as __d::Named>::NAME),
            variants: __d::variants(__DATA_ALTS),
        })
    };
    Shell {
        encode: quote!(match self { #(#encodes)* }),
        decode,
        shape,
        skip: quote!(__d::step_variant(r, __DATA_ID, __DATA_ALTS)),
        table: quote!(static __DATA_ALTS: &[__d::Alt] = &[#(#alts),*];),
        about: TokenStream::new(),
        printed: quote! {
            impl __d::Printed for #ty {
                const PRINTS: &'static [(u32, u64)] = &[#(#prints),*];
            }
        },
    }
}

fn hint(attrs: &[syn::Attribute]) -> Result<Option<TokenStream>> {
    use proc_macro2::TokenTree;
    let mut hints = attrs.iter().filter(|a| a.path().is_ident("hint"));
    let Some(attr) = hints.next() else {
        return Ok(None);
    };
    if hints.next().is_some() {
        return Err(Error::new(attr.span(), "write one hint per field"));
    }
    let (mut extent, mut step, mut group, mut kind) =
        (quote!(None), quote!(None), quote!(""), quote!(""));
    let mut seen = Vec::new();
    let mut tokens = attr.parse_args::<TokenStream>()?.into_iter().peekable();
    let stream = |tokens: &[TokenTree]| tokens.iter().cloned().collect::<TokenStream>();
    let punct = |token: &TokenTree, ch| matches!(token, TokenTree::Punct(p) if p.as_char() == ch);
    while tokens.peek().is_some() {
        let mut clause = Vec::new();
        for token in tokens.by_ref() {
            if punct(&token, ',') {
                break;
            }
            clause.push(token);
        }
        let bad = || {
            Error::new(
                attr.span(),
                "use an inclusive extent, step, group, colour or angle",
            )
        };
        let key = match clause.as_slice() {
            [TokenTree::Ident(name)] if name == "colour" || name == "angle" => {
                let name = name.to_string();
                kind = quote!(#name);
                "kind"
            }
            [TokenTree::Ident(name), eq, value @ ..] if punct(eq, '=') && !value.is_empty() => {
                let value = stream(value);
                if name == "step" {
                    step = quote!(Some((#value) as f64));
                    "step"
                } else if name == "group" {
                    group = value;
                    "group"
                } else {
                    return Err(bad());
                }
            }
            values => {
                let at = values
                    .windows(3)
                    .position(|w| punct(&w[0], '.') && punct(&w[1], '.') && punct(&w[2], '='));
                let at = at
                    .filter(|at| *at > 0 && *at + 3 < values.len())
                    .ok_or_else(bad)?;
                let (a, b) = (stream(&values[..at]), stream(&values[at + 3..]));
                extent = quote!(Some([(#a) as f64, (#b) as f64]));
                "extent"
            }
        };
        if seen.contains(&key) {
            return Err(Error::new(attr.span(), "state each hint once"));
        }
        seen.push(key);
    }
    Ok(Some(
        quote!(__d::Hint { extent: #extent, step: #step, group: #group, kind: #kind }),
    ))
}
