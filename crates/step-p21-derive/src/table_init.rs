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
    let stage_complex = complex.map(|_| quote! {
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
                    #(#indices => #step_p21::tables::validate_projection_collect(&self.#members, *id, subsuper, &plan.mapping, references)?,)*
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

struct ReferenceCode {
    methods: Option<TokenStream2>,
    initialize: Option<TokenStream2>,
    collector: TokenStream2,
    simple_stage: Option<TokenStream2>,
    complex_target: Option<TokenStream2>,
    complex_stage: Option<TokenStream2>,
    commit: Option<TokenStream2>,
}

fn reference_code(
    member: Option<&syn::Member>,
    step_p21: &syn::Path,
) -> ReferenceCode {
    ReferenceCode {
        methods: member.map(|member| quote! {
            fn reference_index(&self) -> Option<&#step_p21::tables::ReferenceIndex> {
                Some(&self.#member)
            }
        }),
        initialize: member.map(|_| quote! {
            let mut staged_references = #step_p21::tables::ReferenceIndex::default();
        }),
        collector: if member.is_some() {
            quote!(let collector = #step_p21::tables::ReferenceCollector::new(*id); let references = Some(&collector);)
        } else {
            quote!(let references = None;)
        },
        simple_stage: member.map(|member| quote! {
            staged_references.stage(&self.#member, *id, dispatch.reference_target(&record.name)?, collector)?;
        }),
        complex_target: member.map(|_| quote!(let target = plan.target.clone();)),
        complex_stage: member.map(|member| quote!(staged_references.stage(&self.#member, *id, target, collector)?;)),
        commit: member.map(|member| quote!(self.#member.commit(staged_references);)),
    }
}

fn identity_code(members: &TableMembers) -> TokenStream2 {
    members.references.as_ref().map_or_else(|| {
        let maps = &members.maps;
        let complex = members.complex.as_ref().map(|member| quote! {
            for id in self.#member.ids() {
                if !seen_ids.insert(id) { return Err(Error::DuplicatedEntity(id)); }
            }
        });
        quote! {
            let mut seen_ids = ::std::collections::HashSet::with_capacity(data_sec.entities.len() #(+ self.#maps.len())*);
            #(
                for &id in self.#maps.keys() {
                    if !seen_ids.insert(id) { return Err(Error::DuplicatedEntity(id)); }
                }
            )*
            #complex
            let mut insert_id = |id| seen_ids.insert(id);
        }
    }, |index| {
        quote! {
            let mut seen_ids = ::std::collections::HashSet::with_capacity(data_sec.entities.len());
            let mut insert_id = |id| !self.#index.contains(id) && seen_ids.insert(id);
        }
    })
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
    let table_members = table_members(&st.fields)?;
    let identity = identity_code(&table_members);
    let TableMembers {
        maps: members,
        complex,
        references,
    } = table_members;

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
    let ReferenceCode {
        methods: reference_methods,
        initialize: initialize_references,
        collector,
        simple_stage,
        complex_target,
        complex_stage,
        commit: commit_references,
    } = reference_code(references.as_ref(), step_p21);
    let from_str = from_str_code(ident, step_p21);
    Ok(quote! {
        #[automatically_derived]
        impl #step_p21::tables::TableInit for #ident {
            #complex_methods
            #reference_methods
            fn append_data_section(
                &mut self,
                data_sec: &#step_p21::ast::DataSection
            ) -> #step_p21::error::Result<()> {
                use #step_p21::{
                    error::Error,
                    ast::EntityInstance,
                };
                #identity
                #stage_complex
                let mut dispatch = #step_p21::tables::TableDispatch::new(#count);
                #(dispatch.register(&self.#members, #indices)?;)*
                let mut staged = (#(#buffers,)*);
                #initialize_references
                for entity in &data_sec.entities {
                    match entity {
                        EntityInstance::Simple { id, record } => {
                            if !insert_id(*id) {
                                return Err(Error::DuplicatedEntity(*id));
                            }
                            #collector
                            match dispatch.slot(&record.name) {
                                #(Some(#indices) => staged.#indices.push((*id, #step_p21::tables::Holder::decode_record_collect(record, references)?)),)*
                                _ => return Err(Error::UnknownEntityName {
                                    entity_name: record.name.clone(),
                                    table: stringify!(#ident),
                                }),
                            }
                            #simple_stage
                        }
                        EntityInstance::Complex { id, subsuper } => {
                            if !insert_id(*id) {
                                return Err(Error::DuplicatedEntity(*id));
                            }
                            let plan = dispatch.complex_plan(*id, subsuper, stringify!(#ident))?;
                            #collector
                            #complex_target
                            if let [slot] = plan.leaves.as_slice() {
                                match slot.index {
                                    #(#indices => staged.#indices.push((*id, #step_p21::tables::Holder::decode_projection_collect(*id, subsuper, &plan.mapping, references)?)),)*
                                    _ => return Err(Error::UnsupportedComplexEntity(*id)),
                                }
                            } else {
                                #multi_leaf
                            }
                            #complex_stage
                        }
                    }
                }
                #(self.#members.extend(staged.#indices);)*
                #commit_complex
                #commit_references
                Ok(())
            }
        }

        #from_str
    })
}

fn from_str_code(ident: &syn::Ident, step_p21: &syn::Path) -> TokenStream2 {
    quote! {
        #[automatically_derived]
        impl ::std::str::FromStr for #ident {
            type Err = #step_p21::error::Error;
            fn from_str(input: &str) -> #step_p21::error::Result<Self> {
                use #step_p21::{tables::TableInit, ast::DataSection};
                let data_sec = DataSection::from_str(input)?;
                Self::from_data_section(&data_sec)
            }
        }
    }
}

struct TableMembers {
    maps: Vec<syn::Member>,
    complex: Option<syn::Member>,
    references: Option<syn::Member>,
}

/// Enumerate storage maps and optional metadata independently of field names.
fn table_members(fields: &syn::Fields) -> syn::Result<TableMembers> {
    if matches!(fields, syn::Fields::Unit) {
        return Err(syn::Error::new_spanned(
            fields,
            "Unit struct is not supported.",
        ));
    }
    let mut result = TableMembers {
        maps: Vec::new(),
        complex: None,
        references: None,
    };
    for (index, field) in fields.iter().enumerate() {
        let member = field.ident.clone().map_or_else(
            || syn::Member::Unnamed(syn::Index::from(index)),
            syn::Member::Named,
        );
        let mut metadata = None;
        for attr in &field.attrs {
            if attr.path().is_ident("table_init") {
                let name = attr.parse_args::<syn::Ident>()?;
                if metadata.is_some()
                    || !(name == "complex" || name == "references")
                {
                    return Err(syn::Error::new_spanned(
                        attr,
                        "expected one table_init(complex) or table_init(references) attribute",
                    ));
                }
                metadata = Some(name);
            }
        }
        let slot = match metadata {
            Some(name) if name == "complex" => &mut result.complex,
            Some(_) => &mut result.references,
            None => {
                result.maps.push(member);
                continue;
            }
        };
        if slot.replace(member).is_some() {
            return Err(syn::Error::new_spanned(
                field,
                "only one store of each table metadata kind is allowed",
            ));
        }
    }
    Ok(result)
}
