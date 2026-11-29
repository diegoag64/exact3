use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

pub fn only(input: TokenStream) -> TokenStream {
    quote! {
        #[allow(unexpected_cfgs)]
        #[cfg(any(debug_assertions, exact_game_development))]
        #input
    }
}

pub fn commands(input: TokenStream) -> Result<TokenStream> {
    let declaration: DeriveInput = syn::parse2(input.clone())?;
    if !matches!(declaration.data, syn::Data::Enum(_)) || !declaration.generics.params.is_empty() {
        return Err(Error::new_spanned(
            declaration,
            "development commands are one enum without type parameters",
        ));
    }
    let name = declaration.ident;
    let implementation = only(quote! {
        impl ::exact_game_core::data::DevelopmentCommands for #name {
            const NAME: &'static str = concat!(module_path!(), "::", stringify!(#name));
        }
    });
    let declaration = only(input);
    Ok(quote! { #declaration #implementation })
}
