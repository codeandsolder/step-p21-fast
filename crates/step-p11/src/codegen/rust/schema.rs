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
        let version = self.version.as_ref().map(|version| {
            quote! {
                /// Version identifier authored in the EXPRESS schema declaration.
                pub const SCHEMA_VERSION: &str = #version;
            }
        });
        let equality = Equality::new(self);
        let indirection = super::indirection::Indirection::new(self);
        let step_p21_path = prefix.as_path();
        let entities = &self.entities;
        let mut declarations = TokenStream::new();
        for ty in &self.types {
            let domain = super::domain::declaration_domain(ty, &step_p21_path);
            let domain_ident = super::domain::domain_ident(ty.id());
            declarations.extend(quote! {
                const fn #domain_ident() -> #step_p21_path::tables::Domain { #domain }
            });
            ty.emit(
                &mut declarations,
                equality.supports(Declaration::Type(ty.id())),
                &step_p21_path,
                &indirection,
            );
        }
        let observations = super::observations::collect(self, &step_p21_path);
        for entity in entities {
            entity.emit(
                &mut declarations,
                equality.supports(Declaration::Entity(&entity.name)),
                equality.supports(Declaration::Any(&entity.name)),
                &step_p21_path,
                observations.get(&entity.name),
                &indirection,
            );
        }
        let type_decls = self.types.iter().filter(|e| {
            !matches!(e, TypeDecl::Enumeration(_) | TypeDecl::Select(_))
        });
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

        quote! {
            pub mod #name {
                #version
                use #step_p21_path::{as_holder, Holder, TableInit, primitive::*, derive_more::{AsMut, AsRef, Deref, DerefMut, From, Into}};
                use std::collections::HashMap;

                #[derive(Debug, Clone, PartialEq, Default, TableInit)]
                pub struct Tables {
                    #[table_init(complex)]
                    __complex_instances: #step_p21_path::tables::ComplexInstances,
                    #[table_init(references)]
                    __references: #step_p21_path::tables::ReferenceIndex,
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
