//! Procedural macros for second step code generation
//!
//! ```text
//! ┌────────────────┐
//! │ EXPRESS schema │
//! └──┬─────────────┘
//!    │ expressc
//! ┌──▼─────────────────┐
//! │ Abstract Rust code │
//! └──┬─────────────────┘
//!    │ step_p21-derive
//! ┌──▼───────────────┐
//! │ Actual Rust code │
//! └──────────────────┘
//! ```
//!
//! Design
//! -------
//! - [`step_p11::codegen::rust`](../step_p11/codegen/rust/index.html) generates
//!   Rust code with proc-macros defined in this crate.
//! - This crate does not depend on `step_p11` explicitly.

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;

mod common;
mod field_type;
mod holder_attr;
mod holder_codegen;
mod select;
mod struct_codegen;
mod table_init;

use common::{CratePaths, as_holder_ident, as_holder_path, as_visitor_ident};
use field_type::FieldType;
use holder_attr::HolderAttr;
use table_init::derive_table_init;

/// Derive `TableInit` for tables
///
/// ```
/// use std::collections::HashMap;
/// use step_p21_derive::{Holder, TableInit, as_holder};
///
/// #[derive(TableInit, Default)]
/// pub struct Table {
///     a: HashMap<u64, as_holder!(A)>,
///     b: HashMap<u64, as_holder!(B)>,
/// }
///
/// #[derive(Debug, Clone, PartialEq, Holder)]
/// #[holder(table = Table)]
/// #[holder(field = a)]
/// #[holder(generate_deserialize)]
/// pub struct A {
///     pub x: f64,
///     pub y: f64,
/// }
///
/// #[derive(Debug, Clone, PartialEq, Holder)]
/// #[holder(table = Table)]
/// #[holder(field = b)]
/// #[holder(generate_deserialize)]
/// pub struct B {
///     pub z: f64,
///     #[holder(use_place_holder)]
///     pub a: A,
/// }
/// ```
#[proc_macro_derive(TableInit, attributes(table_init))]
pub fn derive_table_init_entry(input: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(input as syn::DeriveInput);
    finish(
        CratePaths::resolve()
            .and_then(|paths| derive_table_init(&input, &paths)),
    )
}

/// Generate `impl Deserialize` for entity structs
#[proc_macro_derive(Deserialize)]
pub fn derive_deserialize_entry(input: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(input as syn::DeriveInput);
    finish(derive_deserialize(&input))
}

fn derive_deserialize(ast: &syn::DeriveInput) -> syn::Result<TokenStream2> {
    let paths = CratePaths::resolve()?;
    let ident = &ast.ident;
    match &ast.data {
        syn::Data::Struct(st) => {
            struct_codegen::derive_deserialize(ident, st, &paths)
        }
        syn::Data::Enum(e) => select::derive_deserialize(ident, e),
        syn::Data::Union(_) => Err(syn::Error::new(
            ident.span(),
            "only structs and enums are supported",
        )),
    }
}

/// Generates `Holder` struct and related implementation for each `ENTITY`
/// struct
///
/// `#[holder]` attribute
/// ---------------------
///
/// There are three types of attributes:
///
/// ```ignore
/// #[derive(Holder)]
/// #[holder(table = Table)] // <- container attribute
/// #[holder(field = b)]     // <- this is also a container attribute
/// pub struct B {
///     pub z: f64,
///     #[holder(use_place_holder)] // <- field attribute
///     pub a: A,
/// }
///
/// #[derive(Holder)]
/// #[holder(table = Table)] // <- container attribute
/// pub enum S2 {
///     #[holder(use_place_holder)] // <- this is also a variant attribute
///     A(Box<A>),
///     P(f64),
/// }
/// ```
///
/// - `#[holder(table = {path::to::table::struct})]`
///   - This must be a container attribute
///   - Specify a struct path which contains a table for this Holder
/// - `#[holder(field = {field_ident_or_position})]`
///   - This can be both in container or variant attribute
///   - Identifier of table field
/// - `#[holder(generate_deserialize)]`
///   - This must be a container attribute
///   - Flag for generating `impl Deserialize for XxxHolder`
/// - `#[holder(use_place_holder)]`
///   - This can be both in field or variant attribute
///   - Specify the field is not a simple type
/// - `#[holder(entity)]` on an EXPRESS entity enables schema-aware wire
///   hydration.
/// - `#[holder(supertype)]` on a field embeds a concrete inherited holder.
/// - `#[holder(name = "STEP_KEYWORD")]`
///   - Specify the exact STEP keyword on a container or SELECT variant.
/// - `#[holder(eq)]`
///   - This is a container attribute
///   - Derive `Eq` for the generated `Holder` type when its fields implement
///     `Eq`.
///   - The macro cannot infer a sibling `#[derive(Eq)]` on the source type.
#[proc_macro_derive(Holder, attributes(holder))]
pub fn derive_holder_entry(input: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(input as syn::DeriveInput);
    finish(derive_holder(&input))
}

fn derive_holder(ast: &syn::DeriveInput) -> syn::Result<TokenStream2> {
    let paths = CratePaths::resolve()?;
    let attr = HolderAttr::parse(&ast.attrs)?;
    let ident = &ast.ident;
    match &ast.data {
        syn::Data::Struct(st) => {
            struct_codegen::derive_holder(ident, st, &attr, &paths)
        }
        syn::Data::Enum(e) => select::derive_holder(ident, e, &attr, &paths),
        syn::Data::Union(_) => Err(syn::Error::new(
            ident.span(),
            "only structs and enums are supported",
        )),
    }
}

/// Get `Holder` struct identifier from `ENTITY` struct identifier
///
/// - e.g. `as_holder!(A)` to `AHolder`
#[proc_macro]
pub fn as_holder(input: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(input as syn::Type);
    finish(as_holder_path(&input).map(|path| quote! { #path }))
}

fn finish(result: syn::Result<TokenStream2>) -> TokenStream {
    result.unwrap_or_else(syn::Error::into_compile_error).into()
}

#[cfg(test)]
mod snapshot_tests {
    use super::derive_holder;

    #[test]
    fn derive_holder_enum() {
        let input: syn::DeriveInput = syn::parse_str(
            r"
            #[holder(table = Table)]
            #[holder(generate_deserialize)]
            pub enum S1 {
                #[holder(use_place_holder)]
                A(Box<A>),
                #[holder(use_place_holder)]
                B(Box<B>),
            }
            ",
        )
        .unwrap();

        let tt = derive_holder(&input).unwrap();
        let out = step_p11::codegen::rust::rustfmt(tt.to_string())
            .expect("format derived Rust");

        insta::assert_snapshot!(out);
    }

    #[test]
    fn derive_holder_enum_any_subsuper() {
        let input: syn::DeriveInput = syn::parse_str(
            r"
            # [holder (table = Tables)]
            #[holder(generate_deserialize)]
            pub enum BaseAny {
                #[holder(use_place_holder)]
                # [holder (field = base)]
                Base(Box<Base>),
                #[holder(use_place_holder)]
                # [holder (field = sub)]
                Sub(Box<SubAny>),
            }
            ",
        )
        .unwrap();

        let tt = derive_holder(&input).unwrap();
        let out = step_p11::codegen::rust::rustfmt(tt.to_string())
            .expect("format derived Rust");

        insta::assert_snapshot!(out);
    }

    #[test]
    fn skip_unrelated_attributes() {
        let input: syn::DeriveInput = syn::parse_str(
            r"
            #[derive(
                Debug, Clone, PartialEq, AsRef, AsMut, Deref, DerefMut, :: derive_new :: new, Holder,
            )]
            # [holder (table = Tables)]
            # [holder (field = sub1)]
            #[holder(generate_deserialize)]
            pub struct Sub1 {
                #[as_ref]
                #[as_mut]
                #[deref]
                #[deref_mut]
                #[holder(use_place_holder)]
                pub base: Base,
                pub y1: f64,
            }
            ",
        )
        .unwrap();

        let tt = derive_holder(&input).unwrap();
        let out = step_p11::codegen::rust::rustfmt(tt.to_string())
            .expect("format derived Rust");

        insta::assert_snapshot!(out);
    }
}

#[cfg(test)]
mod diagnostic_tests {
    use super::*;

    #[test]
    fn invalid_holder_inputs_return_compile_errors() {
        for (input, message) in [
            (
                "#[holder(unknown)] struct A { x: f64 }",
                "invalid #[holder] attribute",
            ),
            ("struct A { x: f64 }", "missing holder table attribute"),
            (
                "#[holder(table = T)] struct A { x: f64 }",
                "missing holder field attribute",
            ),
            (
                "#[holder(table = T)] enum A { X { x: f64 } }",
                "exactly one unnamed field",
            ),
            (
                "#[holder(table = T)] struct A;",
                "Unit struct is not supported",
            ),
            (
                "#[holder(table = T)] #[holder(field = a)] struct A { #[holder(use_place_holder)] x: &u8 }",
                "Unsupported Type",
            ),
        ] {
            let ast = syn::parse_str(input).unwrap();
            let error = derive_holder(&ast).unwrap_err();
            assert!(error.to_string().contains(message), "{error}");
            assert!(
                error
                    .into_compile_error()
                    .to_string()
                    .contains("compile_error")
            );
        }
    }

    #[test]
    fn unsupported_holder_types_are_not_rewritten_into_other_types() {
        for input in ["&A", "<A as B>::Item", "Result<A, B>"] {
            let ty = syn::parse_str(input).unwrap();
            assert!(as_holder_path(&ty).is_err());
        }
    }

    #[test]
    fn unit_table_returns_diagnostic() {
        let input = syn::parse_str("struct T;").unwrap();
        let paths = CratePaths::resolve().unwrap();
        let error = derive_table_init(&input, &paths).unwrap_err();
        assert!(error.to_string().contains("Unit struct is not supported"));
    }
}
