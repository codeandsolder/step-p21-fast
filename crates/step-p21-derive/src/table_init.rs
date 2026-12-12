use proc_macro2::TokenStream as TokenStream2;
use quote::quote;

use crate::common::CratePaths;

pub fn derive_table_init(
    ast: &syn::DeriveInput,
    paths: &CratePaths,
) -> syn::Result<TokenStream2> {
    let ident = &ast.ident;
    let syn::Data::Struct(st) = &ast.data else {
        return Err(syn::Error::new(
            ident.span(),
            "TableInit only supports structs",
        ));
    };

    // A Part 21 entity instance ID is unique across the entire exchange
    // structure, not just within a map for one EXPRESS entity type. Recover
    // existing IDs when appending a later DATA section, too.
    let members = table_members(&st.fields)?;

    let step_p21 = &paths.step;
    let count = members.len();
    let indices: Vec<_> = (0..members.len()).map(syn::Index::from).collect();
    let buffers = members.iter().map(|_| quote!(::std::vec::Vec::new()));
    Ok(quote! {
        #[automatically_derived]
        impl #step_p21::tables::TableInit for #ident {
            fn append_data_section(
                &mut self,
                data_sec: &#step_p21::ast::DataSection
            ) -> #step_p21::error::Result<()> {
                use #step_p21::{
                    error::Error,
                    ast::EntityInstance,
                };
                // Keep file-wide entity identity independent of the storage
                // map selected by each record's EXPRESS type.
                let mut seen_ids = ::std::collections::HashSet::with_capacity(
                    data_sec.entities.len() #(+ self.#members.len())*
                );
                #(
                    for &id in self.#members.keys() {
                        if !seen_ids.insert(id) {
                            return Err(Error::DuplicatedEntity(id));
                        }
                    }
                )*
                let mut dispatch = #step_p21::tables::TableDispatch::new(#count);
                #(dispatch.register(&self.#members, #indices)?;)*
                let mut staged = (#(#buffers,)*);
                for entity in &data_sec.entities {
                    match entity {
                        EntityInstance::Simple { id, record } => {
                            if !seen_ids.insert(*id) {
                                return Err(Error::DuplicatedEntity(*id));
                            }
                            match dispatch.slot(&record.name) {
                                #(Some(#indices) => staged.#indices.push((*id, #step_p21::tables::Holder::decode_record(record)?)),)*
                                _ => return Err(Error::UnknownEntityName {
                                    entity_name: record.name.clone(),
                                    table: stringify!(#ident),
                                }),
                            }
                        }
                        EntityInstance::Complex { id, subsuper } => {
                            if !seen_ids.insert(*id) {
                                return Err(Error::DuplicatedEntity(*id));
                            }
                            match dispatch.complex_slot(*id, subsuper, stringify!(#ident))? {
                                #(#indices => staged.#indices.push((*id, #step_p21::tables::Holder::decode_complex(*id, subsuper)?)),)*
                                _ => return Err(Error::UnsupportedComplexEntity(*id)),
                            }
                        }
                    }
                }
                #(self.#members.extend(staged.#indices);)*
                Ok(())
            }
        }

        #[automatically_derived]
        impl ::std::str::FromStr for #ident {
            type Err = #step_p21::error::Error;
            fn from_str(input: &str) -> #step_p21::error::Result<Self> {
                use #step_p21::{tables::TableInit, ast::DataSection};
                let data_sec = DataSection::from_str(input)?;
                Self::from_data_section(&data_sec)
            }
        }
    })
}

/// Enumerate the storage maps independently from their dispatch rules.
fn table_members(fields: &syn::Fields) -> syn::Result<Vec<syn::Member>> {
    match fields {
        syn::Fields::Named(fields) => fields
            .named
            .iter()
            .map(|field| {
                field.ident.clone().map(syn::Member::Named).ok_or_else(|| {
                    syn::Error::new_spanned(field, "named table field")
                })
            })
            .collect(),
        syn::Fields::Unnamed(fields) => (0..fields.unnamed.len())
            .map(|index| Ok(syn::Member::Unnamed(syn::Index::from(index))))
            .collect(),
        syn::Fields::Unit => Err(syn::Error::new_spanned(
            fields,
            "Unit struct is not supported.",
        )),
    }
}
