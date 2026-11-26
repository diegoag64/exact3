//! `components!`.

use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::{bracketed, parenthesized, Error, Ident, Member, Path, Result, Token};

/// The sections of a list, each a bracketed run of paths.
#[derive(Default)]
struct Sections {
    saved: Vec<Path>,
    engine_saved: Vec<Path>,
    derived: Vec<Path>,
    engine: Vec<Path>,
    looks: Vec<Path>,
    tracks: Vec<(Path, Vec<Member>, Vec<Member>)>,
    resources: Vec<Path>,
    cues: Vec<Path>,
}

impl Parse for Sections {
    fn parse(input: ParseStream) -> Result<Self> {
        let mut out = Sections::default();
        let mut tracks_seen = false;
        while !input.is_empty() {
            let section: Ident = input.parse()?;
            input.parse::<Token![:]>()?;
            let body;
            bracketed!(body in input);
            if section == "tracks" {
                if tracks_seen {
                    return Err(Error::new(
                        section.span(),
                        "tracks section is given twice; combine its declarations",
                    ));
                }
                tracks_seen = true;
                out.tracks = body
                    .parse_terminated(
                        |input| {
                            let path = input.parse()?;
                            let fields;
                            parenthesized!(fields in input);
                            let mut tracks = Vec::new();
                            while !fields.is_empty() && !fields.peek(Token![;]) {
                                tracks.push(fields.parse()?);
                                if !fields.peek(Token![,]) {
                                    break;
                                }
                                fields.parse::<Token![,]>()?;
                            }
                            let plain = if fields.is_empty() {
                                Vec::new()
                            } else {
                                fields.parse::<Token![;]>()?;
                                fields
                                    .parse_terminated(Member::parse, Token![,])?
                                    .into_iter()
                                    .collect()
                            };
                            Ok((path, tracks, plain))
                        },
                        Token![,],
                    )?
                    .into_iter()
                    .collect();
                let mut paths = Vec::new();
                for (path, _, _) in &out.tracks {
                    let written = quote!(#path).to_string();
                    if paths.contains(&written) {
                        return Err(Error::new_spanned(
                            path,
                            "tracked path is given twice; classify its fields once",
                        ));
                    }
                    paths.push(written);
                }
            } else {
                let paths = body
                    .parse_terminated(Path::parse, Token![,])?
                    .into_iter()
                    .collect();
                let into = match section.to_string().as_str() {
                    "saved" => &mut out.saved,
                    "engine_saved" => &mut out.engine_saved,
                    "derived" => &mut out.derived,
                    "engine" => &mut out.engine,
                    "looks" => &mut out.looks,
                    "resources" => &mut out.resources,
                    "cues" => &mut out.cues,
                    _ => {
                        let message = "expected `saved`, `engine_saved`, `derived`, `engine`, \
                                       `looks`, `resources` or `cues`";
                        return Err(Error::new(section.span(), message));
                    }
                };
                if !into.is_empty() {
                    return Err(Error::new(section.span(), "this section is given twice"));
                }
                *into = paths;
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(out)
    }
}

/// A type's name as written: the last segment of its path.
fn written(path: &Path) -> String {
    path.segments.last().expect("a type path").ident.to_string()
}

pub fn expand(input: TokenStream) -> Result<TokenStream> {
    let sections: Sections = syn::parse2(input)?;
    let core = quote!(::exact_game_core);
    // What only a tool reads is not in a delivery build (LLP 1183.004 K31).
    let tools = quote!(#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]);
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
    // A saved component the engine writes is saved and hashed as any other, and
    // only the key of the capability that registers the list writes it.
    let saved = sections
        .saved
        .iter()
        .map(|ty| (ty, quote!(ByGame), quote!(Game)));
    let engine_saved = sections.engine_saved.iter();
    for (ty, writer, by) in
        saved.chain(engine_saved.map(|ty| (ty, quote!(ByEngine), quote!(Engine))))
    {
        let name = quote!(<#ty as #core::data::Named>::NAME);
        let short = written(ty);
        impls.push(component(ty, &name, columns.len(), quote!(Saved)));
        impls.push(quote! {
            impl #core::Stored for #ty {}
            impl #core::Saved for #ty {}
            impl #core::WrittenBy for #ty { type Writer = #core::#writer; }
        });
        columns.push(quote! {
            #core::ColumnEntry {
                id: <#ty as #core::Component>::ID,
                name: #core::data::shown(#name),
                #tools short: #short,
                writer: #core::By::#by,
                #tools about: Some(<#ty as #core::data::Data>::about),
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
    let derived = sections
        .derived
        .iter()
        .map(|ty| (ty, quote!(ByGame), quote!(Game)));
    let engine = sections.engine.iter();
    for (ty, writer, by) in derived.chain(engine.map(|ty| (ty, quote!(ByEngine), quote!(Engine)))) {
        let name = written(ty);
        let name = quote!(#name);
        impls.push(component(ty, &name, columns.len(), quote!(Derived)));
        impls.push(quote! {
            impl #core::Stored for #ty {}
            impl #core::Derived for #ty {}
            impl #core::WrittenBy for #ty { type Writer = #core::#writer; }
        });
        columns.push(quote! {
            #core::ColumnEntry {
                id: <#ty as #core::Component>::ID,
                name: #core::data::shown(#name),
                #tools short: #name,
                writer: #core::By::#by,
                #tools about: None,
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
    let mut emitted = Vec::new();
    for ty in sections
        .looks
        .iter()
        .chain(sections.tracks.iter().map(|(ty, _, _)| ty))
    {
        let path = quote!(#ty).to_string();
        if emitted.contains(&path) {
            continue;
        }
        emitted.push(path.clone());
        let name = written(ty);
        let name = quote!(#name);
        impls.push(component(ty, &name, looks.len(), quote!(Look)));
        let fields = sections
            .tracks
            .iter()
            .find(|(ty, _, _)| quote!(#ty).to_string() == path);
        let deadline = fields.map(|(_, fields, plain)| {
            impls.push(quote! {
                const _: fn(&#ty) = |value| {
                    let #ty { #(#fields: _,)* #(#plain: _,)* } = value;
                    #(let _: &::exact_game_core::Track<_> = &value.#fields;)*
                };
            });
            quote! {
                fn until(&self) -> Option<::exact_game_core::Tick> {
                    let ends: &[::exact_game_core::Tick] = &[#(::exact_game_core::Track::deadline(&self.#fields)?),*];
                    ends.iter().copied().max()
                }
            }
        });
        impls.push(quote!(impl #core::Look for #ty { #deadline }));
        looks.push(quote!(#core::LookEntry { id: <#ty as #core::Component>::ID, name: #core::data::shown(#name) }));
    }
    for ty in &sections.resources {
        let name = quote!(<#ty as #core::data::Named>::NAME);
        let short = written(ty);
        impls.push(component(ty, &name, resources.len(), quote!(Saved)));
        impls.push(quote! {
            impl #core::Saved for #ty {}
            impl #core::Resource for #ty {}
        });
        resources.push(
            quote!(#core::ResourceEntry::of::<#ty>(#core::data::shown(#name), #tools #short)),
        );
    }
    let cues = &sections.cues;
    // A list with tracks names what keeps their deadlines (LLP 1183.008.004 G5).
    let deadlines = match sections.tracks.is_empty() {
        true => quote!(None),
        false => quote!(Some(#core::Keep::DEADLINES)),
    };
    Ok(quote! {
        const LIST_NAME: &str = concat!(env!("CARGO_PKG_NAME"), "::", module_path!());
        const LIST_ID: #core::ListId = #core::ListId(#core::data::fnv1a(LIST_NAME.as_bytes()));
        #(#impls)*

        /// This crate's components, for a game's registration.
        pub fn list() -> &'static #core::List {
            static LIST: #core::List = #core::List {
                id: LIST_ID,
                name: #core::data::shown(LIST_NAME),
                #tools path: module_path!(),
                columns: &[#(#columns),*],
                looks: &[#(#looks),*],
                resources: &[#(#resources),*],
                cues: &[#(#cues),*],
                deadlines: #deadlines,
            };
            &LIST
        }
    })
}

#[cfg(test)]
#[path = "tests/classified.rs"]
mod classified;
#[cfg(test)]
#[path = "tests/deadline.rs"]
mod tests;
