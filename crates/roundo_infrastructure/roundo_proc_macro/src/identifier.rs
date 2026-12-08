use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Attribute, Ident, Token, Type,
    parse::{Parse, ParseStream},
    parse_quote,
};

pub(crate) struct Identifier {
    attributes: Vec<Attribute>,
    name: Ident,
    value: Type,
}

impl Parse for Identifier {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let attributes = input.call(Attribute::parse_outer)?;
        let name = input.parse()?;
        let value = if input.parse::<Option<Token![,]>>()?.is_some() {
            input.parse()?
        } else {
            parse_quote!(u64)
        };
        Ok(Self {
            attributes,
            name,
            value,
        })
    }
}

pub(crate) fn expand(input: Identifier) -> TokenStream {
    let Identifier {
        attributes,
        name,
        value,
    } = input;
    quote! {
        #(#attributes)*
        #[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
        #[repr(transparent)]
        pub struct #name(pub #value);
    }
}
