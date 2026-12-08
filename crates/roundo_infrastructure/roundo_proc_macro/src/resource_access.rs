use proc_macro2::TokenStream;
use quote::quote;
use syn::Ident;

pub(crate) fn expand(token: Ident) -> TokenStream {
    let access = quote!(crate::data_structure::resource_access);
    quote! {
        impl<T, M: #access::Storage> #token<T, M> {
            pub(crate) fn new(grant: #access::GrantId) -> Self {
                Self {
                    grant,
                    marker: ::core::marker::PhantomData,
                }
            }

            /// Retains this grant's administrative metadata, never the payload.
            /// The exact Owner is still required for revocation.
            pub fn grant_id(&self) -> #access::GrantId {
                self.grant.clone()
            }

            /// Target identity alone grants no data access or issuing authority.
            pub fn resource_id(&self) -> &#access::ResourceId {
                self.grant.resource_id()
            }

            /// Instantaneous diagnostic validity, not a guard or lasting permit.
            /// Actual access must use a matching protected scope; resource end
            /// takes precedence over revocation when both are terminal.
            pub fn check(&self) -> Result<(), #access::AccessError> {
                self::check(&self.grant)
            }
        }

        impl<T, M: #access::Storage> ::core::clone::Clone for #token<T, M> {
            fn clone(&self) -> Self {
                Self::new(self.grant.clone())
            }
        }

        impl<T, M: #access::Storage> ::core::fmt::Debug for #token<T, M> {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.debug_struct(stringify!(#token))
                    .field("grant", &self.grant)
                    .finish()
            }
        }
    }
}
