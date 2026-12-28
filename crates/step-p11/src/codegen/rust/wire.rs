//! Generate compact, borrowed access metadata rather than owned holders.
use super::CratePrefix;
use crate::ir::{WireEntityIR, WireIR, WireSchemaIR};
use check_keyword::CheckKeyword;
use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use quote::{format_ident, quote};

impl WireIR {
    /// Emit static wire layouts and qualified explicit attributes.
    #[must_use = "The generated schema tokens must be emitted."]
    pub fn to_token_stream(&self, prefix: CratePrefix) -> TokenStream {
        let schemas =
            self.schemas.iter().map(|schema| schema.wire_tokens(prefix));
        quote! { #(#schemas)* }
    }

    /// Emit readable Rust source for a file, breaking at token boundaries so
    /// compiler diagnostics do not quote an entire application schema.
    #[must_use = "Write the generated Rust source to the requested file."]
    pub fn to_rust_source(&self, prefix: CratePrefix) -> String {
        let mut source = String::new();
        write_source(self.to_token_stream(prefix), &mut source);
        source
    }
}

impl WireSchemaIR {
    fn wire_tokens(&self, prefix: CratePrefix) -> TokenStream {
        let path = prefix.as_path();
        let name = format_ident!("{}", self.name.as_str().into_safe());
        let schema_doc =
            format!("Borrowed wire layouts for the `{}` schema.", self.name);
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
    let module_doc = format!("Original explicit attributes of `{keyword}`.");
    let slots = entity.attributes.iter().map(|attribute| {
        let attribute = attribute.to_ascii_uppercase();
        let name = format_ident!("{attribute}");
        let doc = format!("Original explicit attribute `{keyword}.{attribute}`.");
        quote!(#[doc = #doc] pub const #name: #path::schema::WireAttribute = #path::schema::WireAttribute { entity: #keyword, name: #attribute };)
    });
    quote!(#[doc = #module_doc] pub mod #name { #(#slots)* })
}

/// Preserve literal tokens and joint punctuation rather than replacing text
/// inside identifiers or doc strings. The generated source uses no implicit
/// grouping; the in-process macro path keeps its original token tree.
fn write_source(tokens: TokenStream, output: &mut String) {
    for token in tokens {
        match token {
            TokenTree::Group(group) => {
                let (open, close) = match group.delimiter() {
                    Delimiter::Brace => ("{", "}"),
                    Delimiter::Bracket => ("[", "]"),
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::None => ("", ""),
                };
                output.push_str(open);
                write_source(group.stream(), output);
                output.push_str(close);
            }
            TokenTree::Punct(punct) => {
                output.push(punct.as_char());
                if matches!(punct.as_char(), ',' | ';') {
                    output.push('\n');
                    continue;
                }
                if punct.spacing() == Spacing::Joint {
                    continue;
                }
            }
            other => output.push_str(&other.to_string()),
        }
        output.push(' ');
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::SyntaxTree;

    #[test]
    fn on_disk_wire_source_preserves_tokens_and_quotes_rustdoc_identifiers() {
        let syntax = SyntaxTree::parse(
            "SCHEMA test_schema; ENTITY some_entity;
             field_name : INTEGER; END_ENTITY; END_SCHEMA;",
        )
        .unwrap();
        let ir = WireIR::from_syntax_tree(&syntax).unwrap();
        let source = ir.to_rust_source(CratePrefix::External);
        for id in ["`test_schema`", "`SOME_ENTITY`", "`SOME_ENTITY.FIELD_NAME`"]
        {
            assert!(source.contains(id), "{id}");
        }
        assert!(source.lines().all(|line| line.len() < 512));
        let disk: syn::File = syn::parse_str(&source).unwrap();
        let tokens: syn::File =
            syn::parse2(ir.to_token_stream(CratePrefix::External)).unwrap();
        assert_eq!(disk, tokens);
    }
}
