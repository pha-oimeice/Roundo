use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Ident, LitStr, ext::IdentExt};

pub(crate) fn expand(input: DeriveInput) -> syn::Result<TokenStream> {
    let name = &input.ident;
    if !matches!(input.data, Data::Struct(_)) || !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            name,
            "Currency requires a concrete, non-generic struct",
        ));
    }

    let struct_name = LitStr::new(&name.unraw().to_string(), name.span());
    let mut id = None;
    let mut attributes = input
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("currency"));
    if let Some(attribute) = attributes.next() {
        if let Some(duplicate) = attributes.next() {
            return Err(syn::Error::new_spanned(
                duplicate,
                "duplicate currency attribute",
            ));
        }
        attribute.parse_nested_meta(|meta| {
            if !meta.path.is_ident("id") {
                return Err(meta.error("expected `id = \"...\"`"));
            }
            if id.is_some() {
                return Err(meta.error("duplicate currency ID"));
            }
            let value: LitStr = meta.value()?.parse()?;
            if value.value().trim().is_empty() {
                return Err(syn::Error::new_spanned(
                    value,
                    "currency ID cannot be blank",
                ));
            }
            id = Some(value);
            Ok(())
        })?;
        if id.is_none() {
            return Err(syn::Error::new_spanned(
                attribute,
                "expected `id = \"...\"`",
            ));
        }
    }
    let id = id.as_ref().unwrap_or(&struct_name);
    let economy =
        match crate_name("roundo_economy").map_err(|error| syn::Error::new(name.span(), error))? {
            FoundCrate::Itself => quote!(crate),
            FoundCrate::Name(dependency) => {
                let dependency = Ident::new_raw(&dependency, name.span());
                quote!(::#dependency)
            }
        };

    Ok(quote! {
        #[automatically_derived]
        impl #economy::__private::Sealed for #name {}

        #[automatically_derived]
        impl #economy::Currency for #name {
            const ID: &'static str = #id;
        }

        #[automatically_derived]
        impl #economy::__private::TypePath for #name {
            fn type_path() -> &'static str {
                ::core::concat!(::core::module_path!(), "::", #struct_name)
            }

            fn short_type_path() -> &'static str {
                #struct_name
            }

            fn type_ident() -> ::core::option::Option<&'static str> {
                ::core::option::Option::Some(#struct_name)
            }

            fn crate_name() -> ::core::option::Option<&'static str> {
                ::core::option::Option::Some(::core::env!("CARGO_CRATE_NAME"))
            }

            fn module_path() -> ::core::option::Option<&'static str> {
                ::core::option::Option::Some(::core::module_path!())
            }
        }
    })
}
