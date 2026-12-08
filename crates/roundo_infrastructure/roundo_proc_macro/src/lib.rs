//! Compile-time generators for Roundo Rust APIs.

mod identifier;
mod item_data;
mod resource_access;

use proc_macro::TokenStream;
use syn::{Ident, parse_macro_input};

/// Defines a transparent identifier newtype, defaulting to `u64`.
/// Extra attributes, such as Serde derives, are supplied by the caller.
#[proc_macro]
pub fn identifier(input: TokenStream) -> TokenStream {
    identifier::expand(parse_macro_input!(input as identifier::Identifier)).into()
}

/// Implements the resource-access capability boilerplate inside `roundo_dsa`.
#[proc_macro]
pub fn impl_resource_access_token(input: TokenStream) -> TokenStream {
    resource_access::expand(parse_macro_input!(input as Ident)).into()
}

/// Declares a payload for the single item type slot: type, key, validator.
#[proc_macro]
pub fn declare_item_type_data(input: TokenStream) -> TokenStream {
    item_data::expand(
        parse_macro_input!(input as item_data::Declaration),
        item_data::Shape::ItemType,
    )
    .unwrap_or_else(syn::Error::into_compile_error)
    .into()
}

/// Declares a payload for a specialized item data slot: type, key, validator.
#[proc_macro]
pub fn declare_specialized_data(input: TokenStream) -> TokenStream {
    item_data::expand(
        parse_macro_input!(input as item_data::Declaration),
        item_data::Shape::Specialized,
    )
    .unwrap_or_else(syn::Error::into_compile_error)
    .into()
}
