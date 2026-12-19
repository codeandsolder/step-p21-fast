//! Generate compact, borrowed access metadata rather than owned holders.
use super::CratePrefix;
use crate::ir::{WireEntityIR, WireIR, WireSchemaIR};
use check_keyword::CheckKeyword;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};

impl WireIR {
    /// Emit static wire layouts and qualified explicit attributes.
    #[must_use = "The generated schema tokens must be emitted."]
    pub fn to_token_stream(&self, prefix: CratePrefix) -> TokenStream {
        let schemas =
            self.schemas.iter().map(|schema| schema.wire_tokens(prefix));
        quote! { #(#schemas)* }
    }
}

impl WireSchemaIR {
    fn wire_tokens(&self, prefix: CratePrefix) -> TokenStream {
        let path = prefix.as_path();
        let name = format_ident!("{}", self.name.as_str().into_safe());
        let schema_doc =
            format!("Borrowed wire layouts for the {} schema.", self.name);
        let local_attributes = self.entities.iter().map(|entity| {
            let name = format_ident!("{}", entity.name.to_ascii_uppercase());
            let attributes = entity
                .attributes
                .iter()
                .map(|name| name.to_ascii_uppercase());
            quote!(pub(super) const #name: &[&str] = &[#(#attributes),*];)
        });
        let layouts = self.entities.iter().map(|entity| {
            let components = entity.components.iter().map(|component| {
                let entity = &component.entity;
                let slots = format_ident!("{}", entity);
                let offset = component.offset;
                quote!(#path::schema::WireComponent { entity: #entity, offset: #offset, attributes: local_attributes::#slots })
            });
            let keyword = entity.name.to_ascii_uppercase();
            let slots = format_ident!("{}", keyword);
            let count = entity.attribute_count;
            quote!(#path::schema::WireEntity { keyword: #keyword, attribute_count: #count, attributes: local_attributes::#slots, components: &[#(#components),*] })
        });
        let slots = self
            .entities
            .iter()
            .filter(|entity| !entity.attributes.is_empty())
            .map(|entity| slot_module(entity, &path));
        quote! {
            #[doc = #schema_doc]
            pub mod #name {
                mod local_attributes {
                    #(#local_attributes)*
                }
                /// Structural wire layouts for the complete schema.
                pub static SCHEMA: #path::schema::WireSchema = #path::schema::WireSchema::new(&[#(#layouts),*]);
                /// Original explicit attributes, qualified by declaring entity.
                pub mod attributes {
                    #(#slots)*
                }
            }
        }
    }
}

fn slot_module(entity: &WireEntityIR, path: &syn::Path) -> TokenStream {
    let name = format_ident!("{}", entity.name.as_str().into_safe());
    let keyword = entity.name.to_ascii_uppercase();
    let module_doc = format!("Original explicit attributes of {keyword}.");
    let slots = entity.attributes.iter().map(|attribute| {
        let attribute = attribute.to_ascii_uppercase();
        let name = format_ident!("{attribute}");
        let doc = format!("Original explicit attribute {keyword}.{attribute}.");
        quote!(#[doc = #doc] pub const #name: #path::schema::WireAttribute = #path::schema::WireAttribute { entity: #keyword, name: #attribute };)
    });
    quote!(#[doc = #module_doc] pub mod #name { #(#slots)* })
}
