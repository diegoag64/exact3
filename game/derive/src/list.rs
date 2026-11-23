//! `components!`.

use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::{bracketed, Error, Ident, Path, Result, Token};

/// The sections of a list, each a bracketed run of paths.
#[derive(Default)]
struct Sections {
    saved: Vec<Path>,
    derived: Vec<Path>,
    engine: Vec<Path>,
    looks: Vec<Path>,
    resources: Vec<Path>,
    cues: Vec<Path>,
}

impl Parse for Sections {
    fn parse(input: ParseStream) -> Result<Self> {
        let mut out = Sections::default();
        while !input.is_empty() {
            let section: Ident = input.parse()?;
            input.parse::<Token![:]>()?;
            let body;
            bracketed!(body in input);
            let paths = body
                .parse_terminated(Path::parse, Token![,])?
                .into_iter()
                .collect();
            let into = match section.to_string().as_str() {
                "saved" => &mut out.saved,
                "derived" => &mut out.derived,
                "engine" => &mut out.engine,
                "looks" => &mut out.looks,
                "resources" => &mut out.resources,
                "cues" => &mut out.cues,
                _ => {
                    let message =
                        "expected `saved`, `derived`, `engine`, `looks`, `resources` or `cues`";
                    return Err(Error::new(section.span(), message));
                }
            };
            if !into.is_empty() {
                return Err(Error::new(section.span(), "this section is given twice"));
            }
            *into = paths;
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(out)
    }
}

/// A type's name as written: the last segment of its path.
fn written(path: &Path) -> String {
    path.segments
        .last()
        .map(|s| s.ident.to_string())
        .unwrap_or_default()
}

pub fn expand(input: TokenStream) -> Result<TokenStream> {
    let sections: Sections = syn::parse2(input)?;
    let core = quote!(::exact_game_core);
    let (mut impls, mut columns, mut looks, mut resources) = (vec![], vec![], vec![], vec![]);
    let component = |ty: &Path, name: &TokenStream, index: usize, class: TokenStream| {
        let index = index as u32;
        quote! {
            impl #core::Component for #ty {
                const ID: u64 = #core::data::fnv1a(#name.as_bytes());
                const LIST: #core::ListId = LIST_ID;
                const INDEX: u32 = #index;
                const CLASS: #core::Class = #core::Class::#class;
                const LISTED: #core::Listed = #core::Listed::by_the_list_macro();
            }
        }
    };
    for ty in &sections.saved {
        let name = quote!(<#ty as #core::data::Named>::NAME);
        impls.push(component(ty, &name, columns.len(), quote!(Saved)));
        impls.push(quote! {
            impl #core::Stored for #ty {}
            impl #core::Saved for #ty {}
            impl #core::WrittenBy for #ty {
                type Writer = #core::ByGame;
            }
        });
        columns.push(quote! {
            #core::ColumnEntry {
                id: <#ty as #core::Component>::ID,
                name: #core::data::shown(#name),
                class: #core::Class::Saved,
                kind: |rows| {
                    use #core::RowsOwned as _;
                    #core::Rows::<#ty>::new().saved(<#ty as #core::Component>::ID, #core::data::shown(#name), rows)
                },
                reads: &[],
                rebuild: None,
            }
        });
    }
    // An engine-owned component is a derived one that a game cannot write.
    let derived = sections.derived.iter().map(|ty| (ty, quote!(ByGame)));
    for (ty, writer) in derived.chain(sections.engine.iter().map(|ty| (ty, quote!(ByEngine)))) {
        let name = written(ty);
        let name = quote!(#name);
        impls.push(component(ty, &name, columns.len(), quote!(Derived)));
        impls.push(quote! {
            impl #core::Stored for #ty {}
            impl #core::Derived for #ty {}
            impl #core::WrittenBy for #ty {
                type Writer = #core::#writer;
            }
        });
        columns.push(quote! {
            #core::ColumnEntry {
                id: <#ty as #core::Component>::ID,
                name: #core::data::shown(#name),
                class: #core::Class::Derived,
                kind: |rows| {
                    use #core::RowsOwned as _;
                    #core::Rows::<#ty>::new().derived(<#ty as #core::Component>::ID, #core::data::shown(#name), rows)
                },
                reads: <#ty as #core::Rebuild>::READS,
                rebuild: Some(<#ty as #core::Rebuild>::rebuild),
            }
        });
    }
    for ty in &sections.looks {
        let name = written(ty);
        let name = quote!(#name);
        impls.push(component(ty, &name, looks.len(), quote!(Look)));
        impls.push(quote!(impl #core::Look for #ty {}));
        looks.push(quote!(#core::LookEntry { id: <#ty as #core::Component>::ID, name: #core::data::shown(#name) }));
    }
    for ty in &sections.resources {
        let name = quote!(<#ty as #core::data::Named>::NAME);
        impls.push(component(ty, &name, resources.len(), quote!(Saved)));
        impls.push(quote! {
            impl #core::Saved for #ty {}
            impl #core::Resource for #ty {}
        });
        resources.push(quote!(#core::ResourceEntry::of::<#ty>(#core::data::shown(#name))));
    }
    let cues = &sections.cues;
    Ok(quote! {
        const LIST_NAME: &str = concat!(env!("CARGO_PKG_NAME"), "::", module_path!());
        const LIST_ID: #core::ListId = #core::ListId(#core::data::fnv1a(LIST_NAME.as_bytes()));
        #(#impls)*

        /// This crate's components, for a game's registration.
        pub fn list() -> &'static #core::List {
            static LIST: #core::List = #core::List {
                id: LIST_ID,
                name: #core::data::shown(LIST_NAME),
                columns: &[#(#columns),*],
                looks: &[#(#looks),*],
                resources: &[#(#resources),*],
                cues: &[#(#cues),*],
            };
            &LIST
        }
    })
}
