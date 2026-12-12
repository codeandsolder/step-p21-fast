use proc_macro2::TokenStream as TokenStream2;
use quote::quote;

use crate::common::CratePaths;

struct ComplexCode {
    methods: Option<TokenStream2>,
    stage: Option<TokenStream2>,
    commit: Option<TokenStream2>,
    multi_leaf: TokenStream2,
}

fn complex_code(
    complex: Option<&syn::Member>,
    members: &[syn::Member],
    indices: &[syn::Index],
    step_p21: &syn::Path,
) -> ComplexCode {
    let complex_methods = complex.map(|member| quote! {
        fn complex_instances(&self) -> Option<&#step_p21::tables::ComplexInstances> {
            Some(&self.#member)
        }
    });
    let stage_complex = complex.map(|member| quote! {
        for id in self.#member.ids() {
            if !seen_ids.insert(id) {
                return Err(Error::DuplicatedEntity(id));
            }
        }
        let mut staged_complex = #step_p21::tables::ComplexInstances::default();
    });
    let commit_complex = complex.map(|member| {
        quote! {
            self.#member.extend(staged_complex);
        }
    });
    let multi_leaf = if complex.is_some() {
        quote! {
            for slot in &plan.leaves {
                match slot.index {
                    #(#indices => #step_p21::tables::validate_projection(&self.#members, *id, subsuper, &plan.mapping)?,)*
                    _ => return Err(Error::UnsupportedComplexEntity(*id)),
                }
            }
            staged_complex.insert(*id, subsuper.clone(), plan);
        }
    } else {
        quote!(return Err(Error::UnsupportedComplexEntity(*id));)
    };
    ComplexCode {
        methods: complex_methods,
        stage: stage_complex,
        commit: commit_complex,
        multi_leaf,
    }
}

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
    let (members, complex) = table_members(&st.fields)?;

    let step_p21 = &paths.step;
    let count = members.len();
    let indices: Vec<_> = (0..members.len()).map(syn::Index::from).collect();
    let buffers = members.iter().map(|_| quote!(::std::vec::Vec::new()));
    let ComplexCode {
        methods: complex_methods,
        stage: stage_complex,
        commit: commit_complex,
        multi_leaf,
    } = complex_code(complex.as_ref(), &members, &indices, step_p21);
    Ok(quote! {
        #[automatically_derived]
        impl #step_p21::tables::TableInit for #ident {
            #complex_methods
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
                #stage_complex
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
                            let plan = dispatch.complex_plan(*id, subsuper, stringify!(#ident))?;
                            if let [slot] = plan.leaves.as_slice() {
                                match slot.index {
                                    #(#indices => staged.#indices.push((*id, #step_p21::tables::Holder::decode_projection(*id, subsuper, &plan.mapping)?)),)*
                                    _ => return Err(Error::UnsupportedComplexEntity(*id)),
                                }
                            } else {
                                #multi_leaf
                            }
                        }
                    }
                }
                #(self.#members.extend(staged.#indices);)*
                #commit_complex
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
fn table_members(
    fields: &syn::Fields,
) -> syn::Result<(Vec<syn::Member>, Option<syn::Member>)> {
    if matches!(fields, syn::Fields::Unit) {
        return Err(syn::Error::new_spanned(
            fields,
            "Unit struct is not supported.",
        ));
    }
    let mut maps = Vec::new();
    let mut complex = None;
    for (index, field) in fields.iter().enumerate() {
        let member = field.ident.clone().map_or_else(
            || syn::Member::Unnamed(syn::Index::from(index)),
            syn::Member::Named,
        );
        let mut is_complex = false;
        for attr in &field.attrs {
            if attr.path().is_ident("table_init") {
                let name = attr.parse_args::<syn::Ident>()?;
                if name != "complex" || is_complex {
                    return Err(syn::Error::new_spanned(
                        attr,
                        "expected one table_init(complex) attribute",
                    ));
                }
                is_complex = true;
            }
        }
        if is_complex {
            if complex.replace(member).is_some() {
                return Err(syn::Error::new_spanned(
                    field,
                    "only one complex instance store is allowed",
                ));
            }
        } else {
            maps.push(member);
        }
    }
    Ok((maps, complex))
}
