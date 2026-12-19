use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Ident, LitStr, ext::IdentExt};

pub(crate) fn expand(input: DeriveInput) -> syn::Result<TokenStream> {
    let ty = &input.ident;
    if !matches!(input.data, Data::Struct(_)) || !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            ty,
            "Attribute requires a concrete, non-generic struct",
        ));
    }
    let mut name = None;
    for attr in input
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("attribute"))
    {
        if name.is_some() {
            return Err(syn::Error::new_spanned(
                attr,
                "duplicate attribute declaration",
            ));
        }
        attr.parse_nested_meta(|meta| {
            if !meta.path.is_ident("name") || name.is_some() {
                return Err(meta.error("expected one `name = \"...\"`"));
            }
            let literal: LitStr = meta.value()?.parse()?;
            let value = literal.value();
            if value.is_empty() || value.trim() != value || value.chars().any(char::is_control) {
                return Err(syn::Error::new_spanned(literal, "invalid attribute name"));
            }
            name = Some(literal);
            Ok(())
        })?;
        if name.is_none() {
            return Err(syn::Error::new_spanned(attr, "missing attribute name"));
        }
    }
    let name = name.unwrap_or_else(|| LitStr::new(&ty.unraw().to_string(), ty.span()));
    let domain = match crate_name("roundo_attribute").map_err(|e| syn::Error::new(ty.span(), e))? {
        FoundCrate::Itself => quote!(crate),
        FoundCrate::Name(dependency) => {
            let dependency = Ident::new_raw(&dependency, ty.span());
            quote!(::#dependency)
        }
    };
    Ok(quote! {
        #[automatically_derived]
        impl #domain::__private::Sealed for #ty {}

        #[automatically_derived]
        impl #domain::Attribute for #ty {
            const NAME: &'static str = #name;
        }
        #domain::__private::inventory::submit! {
            #domain::__private::Registration::of::<#ty>()
        }
    })
}
