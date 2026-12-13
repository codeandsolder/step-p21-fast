//! Generate compact, borrowed access metadata rather than owned holders.
use super::CratePrefix;
use crate::ir::{Entity, IR, Schema, SemanticError, TypeRef};
use check_keyword::CheckKeyword;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use std::collections::HashMap;

impl IR {
    /// Generate only the original explicit Part 21 wire layouts and named
    /// slots. The resulting module has no generated holder or table types.
    ///
    /// # Errors
    /// Reports an unresolved parent declaration in a malformed IR.
    pub fn to_wire_token_stream(
        &self,
        prefix: CratePrefix,
    ) -> Result<TokenStream, SemanticError> {
        let schemas = self
            .schemas
            .iter()
            .map(|schema| schema.wire_tokens(prefix))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(quote! { #(#schemas)* })
    }
}

impl Schema {
    fn wire_tokens(
        &self,
        prefix: CratePrefix,
    ) -> Result<TokenStream, SemanticError> {
        let path = prefix.as_path();
        let name = format_ident!("{}", self.name.as_str().into_safe());
        let entities: HashMap<_, _> = self
            .entities
            .iter()
            .map(|entity| (entity.name.as_str(), entity))
            .collect();
        let parents = self
            .entities
            .iter()
            .map(|entity| {
                let parents = entity
                    .supertypes
                    .iter()
                    .map(|parent| {
                        let TypeRef::Entity { name, .. } = parent else {
                            return Err(SemanticError::UnsupportedConstruct {
                                context: "wire layout",
                                detail: format!(
                                    "non-entity parent of {}",
                                    entity.name
                                ),
                            });
                        };
                        entities.get(name.as_str()).copied().ok_or_else(|| {
                            SemanticError::UnsupportedConstruct {
                                context: "wire layout",
                                detail: format!(
                                    "missing parent {name} of {}",
                                    entity.name
                                ),
                            }
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok((entity.name.as_str(), parents))
            })
            .collect::<Result<HashMap<_, _>, SemanticError>>()?;
        let mut ordered = self.entities.iter().collect::<Vec<_>>();
        ordered.sort_unstable_by_key(|entity| entity.name.to_ascii_uppercase());
        let layouts = ordered.iter().map(|&entity| {
            let mut offset = 0;
            let components = step_p21::schema::ancestor_first(entity, |entity| entity.name.as_str(), |entity| {
                parents.get(entity.name.as_str()).into_iter().flatten().copied()
            }).into_iter().map(|component| {
                let entity = component.name.to_ascii_uppercase();
                let count = component.attributes.len();
                let start = offset;
                offset += count;
                quote!(#path::schema::WireComponent { entity: #entity, offset: #start, count: #count })
            }).collect::<Vec<_>>();
            let keyword = entity.name.to_ascii_uppercase();
            quote!(#path::schema::WireEntity { keyword: #keyword, attribute_count: #offset, components: &[#(#components),*] })
        });
        let slots = ordered
            .iter()
            .filter(|entity| !entity.attributes.is_empty())
            .map(|entity| slot_module(entity, &path));
        Ok(quote! {
            pub mod #name {
                /// Structural wire layouts for the complete schema.
                pub static SCHEMA: #path::schema::WireSchema = #path::schema::WireSchema::new(&[#(#layouts),*]);
                /// Original explicit attributes, qualified by declaring entity.
                pub mod attributes {
                    #(#slots)*
                }
            }
        })
    }
}

fn slot_module(entity: &Entity, path: &syn::Path) -> TokenStream {
    let name = format_ident!("{}", entity.name.as_str().into_safe());
    let keyword = entity.name.to_ascii_uppercase();
    let slots = entity.attributes.iter().enumerate().map(|(index, attribute)| {
        let name = format_ident!("{}", attribute.name.to_ascii_uppercase());
        quote!(pub const #name: #path::tables::AttributeSlot = #path::tables::AttributeSlot { entity: #keyword, index: #index };)
    });
    quote!(pub mod #name { #(#slots)* })
}
