use super::equality::{Declaration, Equality};
use crate::ir::{IR, Schema, TypeDecl};

use check_keyword::CheckKeyword;
use inflector::Inflector;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CratePrefix {
    Internal,
    External,
}

impl CratePrefix {
    #[must_use = "the generated crate path is needed for emitted references"]
    pub fn as_path(self) -> syn::Path {
        match self {
            Self::Internal => syn::parse_quote!(crate),
            Self::External => syn::parse_quote!(::step_p21),
        }
    }
}

impl IR {
    #[must_use = "the generated schema tokens must be emitted"]
    pub fn to_token_stream(&self, prefix: CratePrefix) -> TokenStream {
        let schemas: Vec<_> = self
            .schemas
            .iter()
            .map(|schema| schema.to_token_stream(prefix))
            .collect();
        quote! { #(#schemas)* }
    }
}

impl Schema {
    #[must_use = "the generated schema tokens must be emitted"]
    pub fn to_token_stream(&self, prefix: CratePrefix) -> TokenStream {
        let name = format_ident!("{}", self.name);
        let equality = Equality::new(self);
        let entities = &self.entities;
        let mut declarations = TokenStream::new();
        for ty in &self.types {
            ty.emit(
                &mut declarations,
                equality.supports(Declaration::Type(ty.id())),
            );
        }
        for entity in entities {
            entity.emit(
                &mut declarations,
                equality.supports(Declaration::Entity(&entity.name)),
                equality.supports(Declaration::Any(&entity.name)),
            );
        }
        let table_eq = (entities
            .iter()
            .all(|e| equality.supports(Declaration::Entity(&e.name)))
            && self
                .types
                .iter()
                .all(|t| equality.supports(Declaration::Type(t.id()))))
        .then(|| quote! { #[derive(Eq)] });
        let type_decls = self
            .types
            .iter()
            .filter(|e| !matches!(e, TypeDecl::Enumeration(_)));
        let entity_types: Vec<_> = entities
            .iter()
            .map(|e| format_ident!("{}", e.name.to_pascal_case()))
            .chain(
                type_decls
                    .clone()
                    .map(|e| format_ident!("{}", e.id().to_pascal_case())),
            )
            .collect();
        let holder_name: Vec<_> = entities
            .iter()
            .map(|e| format_ident!("{}", e.name.as_str().into_safe()))
            .chain(
                type_decls
                    .clone()
                    .map(|e| format_ident!("{}", e.id().into_safe())),
            )
            .collect();
        let holder_getters: Vec<_> = entities
            .iter()
            .map(|e| format_ident!("{}_holders", e.name))
            .chain(type_decls.map(|e| format_ident!("{}_holders", e.id())))
            .collect();

        let step_p21_path = prefix.as_path();

        quote! {
            pub mod #name {
                use #step_p21_path::{as_holder, Holder, TableInit, primitive::*, derive_more::{AsMut, AsRef, Deref, DerefMut, From, Into}};
                use std::collections::HashMap;

                #[derive(Debug, Clone, PartialEq, Default, TableInit)]
                #table_eq
                pub struct Tables {
                    #(
                    #holder_name: HashMap<u64, as_holder!(#entity_types)>,
                    )*
                }

                impl Tables {
                    #(
                    pub fn #holder_getters(&self) -> &HashMap<u64, as_holder!(#entity_types)> {
                        &self.#holder_name
                    }
                    )*
                }

                #declarations
            }
        }
    }
}
