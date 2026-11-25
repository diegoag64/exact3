//! `assets!` (LLP 1183.006 B2).

use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::{parenthesized, Ident, LitStr, Result, Token, Type, Visibility};

/// One declaration: `pub KEEPER: Picture = "art/keeper.png", facts(frames);` or
/// `pub BEEP: Sound = code "beep";`.
struct Declaration {
    vis: Visibility,
    name: Ident,
    ty: Type,
    code: bool,
    path: LitStr,
    facts: Vec<Ident>,
    line: usize,
}

impl Parse for Declaration {
    fn parse(input: ParseStream) -> Result<Self> {
        let vis = input.parse()?;
        let name: Ident = input.parse()?;
        input.parse::<Token![:]>()?;
        let ty = input.parse()?;
        input.parse::<Token![=]>()?;
        let code = input.peek(Ident) && input.parse::<Ident>()? == "code";
        let path: LitStr = input.parse()?;
        let mut facts = Vec::new();
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
            let clause: Ident = input.parse()?;
            if clause != "facts" {
                let e = "expected `facts(…)` after the path";
                return Err(syn::Error::new(clause.span(), e));
            }
            let body;
            parenthesized!(body in input);
            facts = body
                .parse_terminated(Ident::parse, Token![,])?
                .into_iter()
                .collect();
        }
        input.parse::<Token![;]>()?;
        // The line a refusal names: where the declaration's name is written.
        let line = name.span().unwrap().line();
        Ok(Declaration {
            vis,
            name,
            ty,
            code,
            path,
            facts,
            line,
        })
    }
}

pub fn expand(input: TokenStream) -> Result<TokenStream> {
    let declarations = syn::parse::Parser::parse2(
        |input: ParseStream| {
            let mut out = Vec::new();
            while !input.is_empty() {
                out.push(input.parse::<Declaration>()?);
            }
            Ok(out)
        },
        input,
    )?;
    let mut consts = Vec::new();
    let mut listed = Vec::new();
    for d in &declarations {
        let (vis, name, ty, path, code, line) = (&d.vis, &d.name, &d.ty, &d.path, d.code, d.line);
        let text = name.to_string();
        let facts = d.facts.iter().map(|f| f.to_string());
        let line = line as u32;
        consts.push(quote! { #vis const #name: #ty = <#ty>::named(#path); });
        listed.push(quote! {
            ::exact_game_core::authoring::Declared {
                name: #text,
                kind: <#ty as ::exact_game_asset::Asset>::KIND as u8,
                code: #code,
                path: #path,
                facts: &[#(#facts),*],
                file: ::core::file!(),
                line: #line,
            }
        });
    }
    Ok(quote! {
        #(#consts)*
        /// Every declaration of this `assets!`, with its file and line, for the
        /// description a native export writes (`Description::declare`).
        pub const ASSETS: &[::exact_game_core::authoring::Declared] = &[#(#listed),*];
    })
}
