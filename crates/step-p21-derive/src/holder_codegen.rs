//! Common code generation for named ENTITY structs and tuple TYPE declarations.

use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::quote;

use crate::{
    common::{
        CratePaths, as_holder_ident, as_holder_visitor, as_visitor_ident,
    },
    field_type::FieldType,
    holder_attr::{EntityKind, HolderAttr},
};

pub fn table_arg() -> syn::Ident {
    syn::Ident::new("table", Span::mixed_site())
}

pub fn context_arg() -> syn::Ident {
    syn::Ident::new("_resolution", Span::mixed_site())
}

/// Declare `Eq` only when explicitly requested with `#[holder(eq)]`.
/// Sibling `#[derive(Eq)]` attributes are removed from proc-macro input by
/// rustc, and floating-point holder fields do not support `Eq`.
pub fn holder_derive_attrs(derive_eq: bool, is_enum: bool) -> TokenStream2 {
    match (derive_eq, is_enum) {
        (true, true) => quote! { #[derive(Clone, Debug, PartialEq, Eq)] },
        (false, true) => quote! { #[derive(Clone, Debug, PartialEq)] },
        (true, false) => quote! { #[derive(Debug, Clone, PartialEq, Eq)] },
        (false, false) => quote! { #[derive(Debug, Clone, PartialEq)] },
    }
}

/// Produce the same reference resolution contract for named and tuple holders.
pub fn impl_entity_table(
    ident: &syn::Ident,
    attr: &HolderAttr,
    paths: &CratePaths,
) -> syn::Result<TokenStream2> {
    let table = attr.table.as_ref().ok_or_else(|| {
        syn::Error::new(ident.span(), "missing holder table attribute")
    })?;
    let field = attr.field.as_ref().ok_or_else(|| {
        syn::Error::new(ident.span(), "missing holder field attribute")
    })?;
    let holder_ident = as_holder_ident(ident);
    let step_p21 = &paths.step;

    let (get_holder, ids) = if attr.entity == EntityKind::None {
        (
            quote!(Ok(self.#field.get(&entity_id).map(::std::borrow::Cow::Borrowed))),
            quote!(self.#field.keys().copied()),
        )
    } else {
        (
            quote!(#step_p21::tables::find_holder(&self.#field, #step_p21::tables::TableInit::complex_instances(self), entity_id)),
            quote!(#step_p21::tables::concrete_ids(&self.#field, #step_p21::tables::TableInit::complex_instances(self))),
        )
    };
    Ok(quote! {
        #[automatically_derived]
        impl #step_p21::tables::EntityTable<#holder_ident> for #table {
            fn get_holder(&self, entity_id: u64) -> #step_p21::error::Result<Option<::std::borrow::Cow<'_, #holder_ident>>> {
                #get_holder
            }
            fn entity_ids(&self) -> Box<dyn Iterator<Item = u64> + '_> {
                Box::new(#ids)
            }
        }
    })
}

pub fn impl_with_visitor(
    ident: &syn::Ident,
    paths: &CratePaths,
) -> TokenStream2 {
    let step_p21 = &paths.step;
    let visitor_ident = as_holder_visitor(ident);
    let holder_ident = as_holder_ident(ident);

    quote! {
        #[automatically_derived]
        impl #step_p21::tables::WithVisitor for #holder_ident {
            type Visitor = #visitor_ident;
            fn visitor_new() -> #visitor_ident {
                #visitor_ident {}
            }
        }
    }
}

pub fn impl_deserialize(
    ident: &syn::Ident,
    name: &str,
    field_count: usize,
    paths: &CratePaths,
) -> TokenStream2 {
    let visitor_ident = as_visitor_ident(ident);
    let serde = &paths.serde;
    quote! {
        #[automatically_derived]
        impl<'de> #serde::de::Deserialize<'de> for #ident {
            fn deserialize<D>(deserializer: D) -> ::std::result::Result<Self, D::Error>
            where
                D: #serde::de::Deserializer<'de>,
            {
                deserializer.deserialize_tuple_struct(#name, #field_count, #visitor_ident {})
            }
        }
    }
}

/// Defined values are a single parameter, which may itself be an aggregate.
pub fn defined_type_deserialization(
    ident: &syn::Ident,
    holder: &syn::Ident,
    name: &str,
    paths: &CratePaths,
) -> TokenStream2 {
    let visitor = as_holder_visitor(ident);
    let serde = &paths.serde;
    let with_visitor = impl_with_visitor(ident, paths);
    quote! {
        #[doc(hidden)]
        pub struct #visitor;
        impl<'de> #serde::de::Visitor<'de> for #visitor {
            type Value = #holder;
            fn expecting(&self, formatter: &mut ::std::fmt::Formatter) -> ::std::fmt::Result {
                formatter.write_str(#name)
            }
            fn visit_newtype_struct<D: #serde::Deserializer<'de>>(self, deserializer: D) -> ::std::result::Result<Self::Value, D::Error> {
                #serde::Deserialize::deserialize(deserializer).map(#holder)
            }
        }
        impl<'de> #serde::Deserialize<'de> for #holder {
            fn deserialize<D: #serde::Deserializer<'de>>(deserializer: D) -> ::std::result::Result<Self, D::Error> {
                deserializer.deserialize_newtype_struct(#name, #visitor)
            }
        }
        #with_visitor
    }
}

/// Only the final constructor differs between named and tuple records. The
/// tuple/map visitor and all of its error reporting should stay identical.
pub fn def_visitor(
    ident: &syn::Ident,
    name: &str,
    attributes: &[syn::Ident],
    construct: &TokenStream2,
    paths: &CratePaths,
) -> TokenStream2 {
    let visitor_ident = as_visitor_ident(ident);
    let field_count = attributes.len();
    let indexes = 0..field_count;
    let serde = &paths.serde;

    quote! {
        #[doc(hidden)]
        pub struct #visitor_ident;

        #[automatically_derived]
        impl<'de> #serde::de::Visitor<'de> for #visitor_ident {
            type Value = #ident;
            fn expecting(&self, formatter: &mut ::std::fmt::Formatter) -> ::std::fmt::Result {
                write!(formatter, #name)
            }

            fn visit_seq<A>(self, mut seq: A) -> ::std::result::Result<Self::Value, A::Error>
            where
                A: #serde::de::SeqAccess<'de>,
            {
                use #serde::de::Error as _;
                if let Some(size) = seq.size_hint() {
                    if size != #field_count {
                        return Err(A::Error::invalid_length(size, &self));
                    }
                }
                #(
                    let #attributes = seq.next_element()?.ok_or_else(|| {
                        A::Error::invalid_length(#indexes, &self)
                    })?;
                )*
                Ok(#construct)
            }

            fn visit_map<A>(self, mut map: A) -> ::std::result::Result<Self::Value, A::Error>
            where
                A: #serde::de::MapAccess<'de>,
            {
                use #serde::de::{Error as _, Unexpected};
                let key: String = map.next_key()?.ok_or_else(|| {
                    A::Error::invalid_length(0, &self)
                })?;
                if key != #name {
                    return Err(A::Error::invalid_value(Unexpected::Other(&key), &self));
                }
                map.next_value()
            }
        }
    }
}

/// Normalize the shared placeholder conversion for all field shapes; only
/// the field access and final struct construction differ.
pub fn into_owned_value(
    field_type: &FieldType,
    value: &TokenStream2,
    table: &syn::Ident,
    context: &syn::Ident,
) -> TokenStream2 {
    fn conversion(
        field_type: &FieldType,
        value: &TokenStream2,
        table: &syn::Ident,
        context: &syn::Ident,
    ) -> TokenStream2 {
        match field_type {
            FieldType::Path(_) => {
                quote! { #value.into_owned_with(#table, #context) }
            }
            FieldType::Optional(inner) => {
                let converted =
                    conversion(inner, &quote!(holder), table, context);
                quote! { #value.map(|holder| #converted).transpose() }
            }
            FieldType::List(inner) => {
                let converted =
                    conversion(inner, &quote!(holder), table, context);
                quote! {
                    #value.into_iter()
                        .map(|holder| #converted)
                        .collect::<::std::result::Result<Vec<_>, _>>()
                }
            }
            FieldType::Attribute(inner, _) => {
                let converted =
                    conversion(inner, &quote!(holder), table, context);
                quote! { #value.try_map(|holder| #converted) }
            }
            FieldType::Boxed(inner) => {
                let converted =
                    conversion(inner, &quote!((*#value)), table, context);
                quote! { #converted.map(Box::new) }
            }
        }
    }
    let converted = conversion(field_type, value, table, context);
    quote! { #converted? }
}
