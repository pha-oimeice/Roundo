use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::{
    Expr, Ident, LitStr, Token, Type,
    parse::{Parse, ParseStream},
};

pub(crate) enum Shape {
    ItemType,
    Specialized,
}

pub(crate) struct Declaration {
    payload: Type,
    key: LitStr,
    validator: Expr,
}

impl Parse for Declaration {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let payload = input.parse()?;
        input.parse::<Token![,]>()?;
        let key = input.parse()?;
        input.parse::<Token![,]>()?;
        let validator = input.parse()?;
        let _ = input.parse::<Option<Token![,]>>()?;
        Ok(Self {
            payload,
            key,
            validator,
        })
    }
}

pub(crate) fn expand(input: Declaration, shape: Shape) -> syn::Result<TokenStream> {
    let Declaration {
        payload,
        key,
        validator,
    } = input;
    let items =
        match crate_name("roundo_items").map_err(|error| syn::Error::new(key.span(), error))? {
            FoundCrate::Itself => quote!(crate),
            FoundCrate::Name(name) => {
                let name = Ident::new_raw(&name, Span::call_site());
                quote!(::#name)
            }
        };
    let shape = match shape {
        Shape::ItemType => quote!(#items::ItemTypeShape),
        Shape::Specialized => quote!(#items::SpecializedShape),
    };
    Ok(quote! {
        impl #items::__private::Sealed for #payload {}
        impl #items::ItemData for #payload {
            type Shape = #shape;
            const KEY: #items::ItemDataKey = #items::ItemDataKey::from_source(#key);

            fn validate(&self) -> bool {
                let validate: fn(&#payload) -> bool = #validator;
                validate(self)
            }
        }
    })
}
