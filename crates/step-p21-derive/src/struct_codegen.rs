//! Shared code generation for named ENTITY and positional TYPE records.

use inflector::Inflector;
use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};

use crate::{
    common::{CratePaths, as_holder_ident},
    field_type::FieldType,
    holder_attr::{EntityKind, FieldMapping, HolderAttr},
    holder_codegen,
};

/// The syntax of the source record determines both its visitor constructor
/// and its generated holder fields. Lower each field once.
enum RecordShape<'a> {
    Named(&'a syn::FieldsNamed),
    Positional(&'a syn::FieldsUnnamed),
}

impl<'a> RecordShape<'a> {
    fn from_struct(
        ident: &syn::Ident,
        st: &'a syn::DataStruct,
    ) -> syn::Result<Self> {
        match &st.fields {
            syn::Fields::Named(fields) => Ok(Self::Named(fields)),
            syn::Fields::Unnamed(fields) => Ok(Self::Positional(fields)),
            syn::Fields::Unit => Err(syn::Error::new(
                ident.span(),
                "Unit struct is not supported.",
            )),
        }
    }

    const fn fields(
        &self,
    ) -> &syn::punctuated::Punctuated<syn::Field, syn::Token![,]> {
        match self {
            Self::Named(fields) => &fields.named,
            Self::Positional(fields) => &fields.unnamed,
        }
    }

    fn bindings(&self) -> syn::Result<Vec<syn::Ident>> {
        match self {
            Self::Named(fields) => fields
                .named
                .iter()
                .map(|field| {
                    field.ident.clone().ok_or_else(|| {
                        syn::Error::new_spanned(
                            field,
                            "expected named entity field",
                        )
                    })
                })
                .collect(),
            Self::Positional(fields) => Ok((0..fields.unnamed.len())
                .map(|i| format_ident!("a_{}", i))
                .collect()),
        }
    }

    fn visitor(
        &self,
        ident: &syn::Ident,
        name: &str,
        bindings: &[syn::Ident],
        paths: &CratePaths,
    ) -> TokenStream2 {
        let construct = match self {
            Self::Named(_) => quote! { #ident { #(#bindings),* } },
            Self::Positional(_) => quote! { #ident (#(#bindings),*) },
        };
        holder_codegen::def_visitor(ident, name, bindings, &construct, paths)
    }
}

struct LoweredField {
    ty: syn::Type,
    owned: TokenStream2,
    mapping: FieldMapping,
    domain: Option<syn::Expr>,
}

fn lower_field(
    field: &syn::Field,
    value: &TokenStream2,
    table_arg: &syn::Ident,
    context_arg: &syn::Ident,
    paths: &CratePaths,
) -> syn::Result<LoweredField> {
    let attributes = HolderAttr::parse(&field.attrs)?;
    let mapping = attributes.mapping;
    let domain = attributes.domain;
    if mapping == FieldMapping::Direct {
        return Ok(LoweredField {
            ty: field.ty.clone(),
            owned: value.clone(),
            mapping,
            domain,
        });
    }
    let field_type = FieldType::try_from(field.ty.clone())?;
    let expression = holder_codegen::into_owned_value(
        &field_type,
        value,
        table_arg,
        context_arg,
    );
    let holder_type = field_type.into_holder()?;
    let ty = if mapping == FieldMapping::Supertype {
        if !matches!(holder_type, FieldType::Path(_)) {
            return Err(syn::Error::new_spanned(
                field,
                "supertype must be a concrete entity, not a placeholder or aggregate",
            ));
        }
        holder_type.into()
    } else {
        holder_type.into_place_holder(&paths.step).into()
    };
    let owned = match &field.ident {
        Some(ident) => quote! { #ident: #expression },
        None => expression,
    };
    Ok(LoweredField {
        ty,
        owned,
        mapping,
        domain,
    })
}

pub fn derive_deserialize(
    ident: &syn::Ident,
    st: &syn::DataStruct,
    paths: &CratePaths,
) -> syn::Result<TokenStream2> {
    let shape = RecordShape::from_struct(ident, st)?;
    let bindings = shape.bindings()?;
    let name = ident.to_string().to_screaming_snake_case();
    let def_visitor_tt = shape.visitor(ident, &name, &bindings, paths);
    let impl_deserialize_tt =
        holder_codegen::impl_deserialize(ident, &name, bindings.len(), paths);
    Ok(quote! {
        #def_visitor_tt
        #impl_deserialize_tt
    })
}

struct EntityMappingCode {
    trait_impl: TokenStream2,
    methods: TokenStream2,
}

fn entity_mapping(
    holder_ident: &syn::Ident,
    name: &str,
    shape: &RecordShape<'_>,
    bindings: &[syn::Ident],
    fields: &[LoweredField],
    attr: &HolderAttr,
    paths: &CratePaths,
) -> syn::Result<EntityMappingCode> {
    if attr.entity == EntityKind::None {
        if let Some((binding, _)) = bindings
            .iter()
            .zip(fields)
            .find(|(_, field)| field.mapping == FieldMapping::Supertype)
        {
            return Err(syn::Error::new_spanned(
                binding,
                "supertype requires an entity holder",
            ));
        }
        return Ok(EntityMappingCode {
            trait_impl: TokenStream2::new(),
            methods: TokenStream2::new(),
        });
    }
    if !attr.generate_deserialize || !matches!(shape, RecordShape::Named(_)) {
        return Err(syn::Error::new_spanned(
            holder_ident,
            "entity mapping requires a named struct with generated deserialization",
        ));
    }
    let step_p21 = &paths.step;
    let mut parent_layouts = Vec::new();
    let mut parent_fields = Vec::new();
    let mut local_fields = Vec::new();
    let mut local_index = 0usize;
    for (binding, lowered) in bindings.iter().zip(fields) {
        if lowered.mapping == FieldMapping::Supertype {
            let ty = &lowered.ty;
            parent_layouts.push(
                quote!(&<#ty as #step_p21::tables::EntityHolder>::LAYOUT),
            );
            parent_fields.push(quote!(let #binding = <#ty as #step_p21::tables::EntityHolder>::decode_parts(_parts)?;));
        } else {
            let index = syn::Index::from(local_index);
            let domain = lowered.domain.as_ref().map_or_else(
                || quote!(#step_p21::tables::Domain::Unconstrained),
                |expr| quote!(#expr),
            );
            local_fields.push(quote!(let #binding = _parts.attribute(&<Self as #step_p21::tables::EntityHolder>::LAYOUT, _values, #index, #domain)?;));
            local_index += 1;
        }
    }
    let abstract_entity = attr.entity == EntityKind::Abstract;
    let constraint = attr
        .subtype_constraint
        .as_ref()
        .map_or_else(|| quote!(None), |expr| quote!(Some(#expr)));
    let total_over = &attr.total_over;
    let derived_slots = &attr.derived_slots;
    let numeric_derivations = &attr.numeric_derivations;
    let numeric_observations = &attr.numeric_observations;
    let attribute_restrictions = &attr.attribute_restrictions;
    let trait_impl = quote! {
            #[automatically_derived]
            impl #step_p21::tables::EntityHolder for #holder_ident {
                const LAYOUT: #step_p21::tables::EntityLayout = #step_p21::tables::EntityLayout {
                    name: #name,
                    attribute_count: #local_index,
                    parents: &[#(#parent_layouts),*],
                    abstract_entity: #abstract_entity,
                    constraint: #constraint,
                    total_over: &[#(#total_over),*],
                    derived_slots: &[#(#derived_slots),*],
                    numeric_derivations: &[#(#numeric_derivations),*],
                    numeric_observations: &[#(#numeric_observations),*],
                    attribute_restrictions: &[#(#attribute_restrictions),*],
                };
                fn validate_internal() -> #step_p21::error::Result<()> {
                    static VALIDATION: #step_p21::tables::InternalValidation = #step_p21::tables::InternalValidation::new();
                    VALIDATION.check(&Self::LAYOUT)
                }
                fn instance_layout() -> &'static #step_p21::tables::InstanceLayout {
                    static MAPPING: ::std::sync::OnceLock<#step_p21::tables::InstanceLayout> = ::std::sync::OnceLock::new();
                    MAPPING.get_or_init(|| #step_p21::tables::InstanceLayout::for_entity(&Self::LAYOUT))
                }
                fn decode_parts(_parts: &mut #step_p21::tables::EntityParts<'_>) -> #step_p21::error::Result<Self> {
                    #(#parent_fields)*
                    let _values = _parts.take(&Self::LAYOUT)?;
                    #(#local_fields)*
                    Ok(Self { #(#bindings),* })
                }
            }
    };
    let methods = entity_mapping_methods(step_p21);
    Ok(EntityMappingCode {
        trait_impl,
        methods,
    })
}

fn entity_mapping_methods(step_p21: &syn::Path) -> TokenStream2 {
    quote! {
        fn layout() -> Option<&'static #step_p21::tables::EntityLayout> {
            Some(&<Self as #step_p21::tables::EntityHolder>::LAYOUT)
        }
        fn decode_record_collect(record: &#step_p21::ast::Record, collector: Option<&#step_p21::tables::ReferenceCollector>) -> #step_p21::error::Result<Self> {
            <Self as #step_p21::tables::EntityHolder>::decode_internal_collect(record, collector)
        }
        fn decode_complex(_id: u64, record: &#step_p21::ast::SubSuperRecord) -> #step_p21::error::Result<Self> {
            <Self as #step_p21::tables::EntityHolder>::decode_external(record)
        }
        fn decode_projection_collect(_id: u64, record: &#step_p21::ast::SubSuperRecord, mapping: &#step_p21::tables::InstanceLayout, collector: Option<&#step_p21::tables::ReferenceCollector>) -> #step_p21::error::Result<Self> {
            <Self as #step_p21::tables::EntityHolder>::decode_projection_collect(record, mapping, collector)
        }
    }
}

fn holder_deserialization(
    ident: &syn::Ident,
    holder_ident: &syn::Ident,
    name: &str,
    shape: &RecordShape<'_>,
    bindings: &[syn::Ident],
    paths: &CratePaths,
) -> TokenStream2 {
    let def_visitor_tt = shape.visitor(holder_ident, name, bindings, paths);
    let impl_deserialize_tt = holder_codegen::impl_deserialize(
        holder_ident,
        name,
        bindings.len(),
        paths,
    );
    let impl_with_visitor_tt = holder_codegen::impl_with_visitor(ident, paths);
    quote! {
        #def_visitor_tt
        #impl_deserialize_tt
        #impl_with_visitor_tt
    }
}

fn lower_fields(
    shape: &RecordShape<'_>,
    bindings: &[syn::Ident],
    table_arg: &syn::Ident,
    context_arg: &syn::Ident,
    paths: &CratePaths,
) -> syn::Result<Vec<LoweredField>> {
    shape
        .fields()
        .iter()
        .zip(bindings)
        .enumerate()
        .map(|(i, (field, binding))| {
            let value = match shape {
                RecordShape::Named(_) => quote!(#binding),
                RecordShape::Positional(_) => {
                    let index = syn::Index::from(i);
                    quote!(self.#index)
                }
            };
            lower_field(field, &value, table_arg, context_arg, paths)
        })
        .collect::<syn::Result<Vec<_>>>()
}

fn deserialize_holder(
    ident: &syn::Ident,
    holder_ident: &syn::Ident,
    name: &str,
    shape: &RecordShape<'_>,
    bindings: &[syn::Ident],
    attr: &HolderAttr,
    paths: &CratePaths,
) -> syn::Result<TokenStream2> {
    if !attr.generate_deserialize {
        return Ok(TokenStream2::new());
    }
    if attr.domain.is_some() {
        if !matches!(shape, RecordShape::Positional(_)) || bindings.len() != 1 {
            return Err(syn::Error::new_spanned(
                ident,
                "defined type domain requires exactly one positional field",
            ));
        }
        Ok(holder_codegen::defined_type_deserialization(
            ident,
            holder_ident,
            name,
            paths,
        ))
    } else {
        Ok(holder_deserialization(
            ident,
            holder_ident,
            name,
            shape,
            bindings,
            paths,
        ))
    }
}

pub fn derive_holder(
    ident: &syn::Ident,
    st: &syn::DataStruct,
    attr: &HolderAttr,
    paths: &CratePaths,
) -> syn::Result<TokenStream2> {
    let shape = RecordShape::from_struct(ident, st)?;
    let bindings = shape.bindings()?;
    let table = attr.table.as_ref().ok_or_else(|| {
        syn::Error::new(ident.span(), "missing holder table attribute")
    })?;
    let table_arg = holder_codegen::table_arg();
    let context_arg = holder_codegen::context_arg();
    let fields =
        lower_fields(&shape, &bindings, &table_arg, &context_arg, paths)?;
    let holder_ident = as_holder_ident(ident);
    let name = attr
        .name
        .clone()
        .unwrap_or_else(|| ident.to_string().to_screaming_snake_case());
    let holder_derives =
        holder_codegen::holder_derive_attrs(attr.derive_eq, false);
    let holder_types = fields.iter().map(|field| &field.ty);
    let into_owned = fields.iter().map(|field| &field.owned);
    let (definition, destructure, constructor) = match &shape {
        RecordShape::Named(_) => (
            quote! { { #(pub #bindings: #holder_types),* } },
            quote! { let #holder_ident { #(#bindings),* } = self; },
            quote! { #ident { #(#into_owned),* } },
        ),
        RecordShape::Positional(_) => (
            quote! { (#(pub #holder_types),*); },
            TokenStream2::new(),
            quote! { #ident (#(#into_owned),*) },
        ),
    };
    let def_holder_tt = quote! {
        /// Auto-generated by `#[derive(Holder)]`
        #holder_derives
        pub struct #holder_ident #definition
    };
    let step_p21 = &paths.step;
    let field_count = fields.len();
    let EntityMappingCode {
        trait_impl: entity_impl,
        methods: mapping_methods,
    } = entity_mapping(
        &holder_ident,
        &name,
        &shape,
        &bindings,
        &fields,
        attr,
        paths,
    )?;
    let defined_domain = attr.domain.as_ref().map(|domain| {
        quote! {
            fn domain() -> Option<#step_p21::tables::Domain> { Some(#domain) }
        }
    });
    let impl_holder_tt = quote! {
        #[automatically_derived]
        impl #step_p21::tables::IntoOwned for #holder_ident {
            type Table = #table;
            type Owned = #ident;
            fn into_owned_with(self, #table_arg: &Self::Table, #context_arg: &mut #step_p21::tables::ResolutionContext) -> #step_p21::error::Result<Self::Owned> {
                #destructure
                Ok(#constructor)
            }
        }
        #[automatically_derived]
        impl #step_p21::tables::Holder for #holder_ident {
            fn name() -> &'static str {
                #name
            }
            fn attr_len() -> usize {
                #field_count
            }
            #mapping_methods
            #defined_domain
        }
    };
    let impl_entity_table_tt =
        holder_codegen::impl_entity_table(ident, attr, paths)?;
    let deserialize = deserialize_holder(
        ident,
        &holder_ident,
        &name,
        &shape,
        &bindings,
        attr,
        paths,
    )?;
    Ok(quote! {
        #def_holder_tt
        #impl_holder_tt
        #entity_impl
        #impl_entity_table_tt
        #deserialize
    })
}
