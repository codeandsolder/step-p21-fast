use check_keyword::CheckKeyword;
use inflector::Inflector;
use proc_macro2::TokenStream;
use quote::{TokenStreamExt, format_ident, quote};

use crate::ir::{Enumeration, Rename, Select, Simple, TypeDecl, TypeRef};

impl TypeDecl {
    pub(super) fn emit(
        &self,
        tokens: &mut TokenStream,
        supports_eq: bool,
        path: &syn::Path,
        indirection: &super::indirection::Indirection<'_>,
    ) {
        match self {
            Self::Simple(simple) => simple.emit(tokens, supports_eq, path),
            Self::Rename(rename) => rename.emit(
                tokens,
                supports_eq,
                path,
                indirection.box_reference(&rename.id, &rename.ty),
            ),
            Self::Enumeration(e) => e.emit(tokens, supports_eq),
            Self::Select(select) => select.emit(tokens, supports_eq),
        }
    }
}

impl Simple {
    fn emit(
        &self,
        tokens: &mut TokenStream,
        supports_eq: bool,
        path: &syn::Path,
    ) {
        let eq = supports_eq.then(|| quote! { #[derive(Eq)] #[holder(eq)] });
        let field_name = format_ident!("{}", self.id.as_str().into_safe());
        let wire_name = self.id.to_ascii_uppercase();
        let id = format_ident!("{}", &self.id.to_pascal_case());
        let ty = &self.ty;
        let (derive, _) = simple_meta(&field_name);
        let domain = super::domain::simple_domain(&self.ty, path);
        tokens.append_all(quote! {
            #derive
            #eq
            #[holder(name = #wire_name)]
            #[holder(domain = #domain)]
            pub struct #id(pub #ty);
        });
    }
}

impl Rename {
    fn emit(
        &self,
        tokens: &mut TokenStream,
        supports_eq: bool,
        path: &syn::Path,
        boxed: bool,
    ) {
        let eq = supports_eq.then(|| quote! { #[derive(Eq)] #[holder(eq)] });
        let field_name = format_ident!("{}", self.id.as_str().into_safe());
        let wire_name = self.id.to_ascii_uppercase();
        let id = format_ident!("{}", &self.id.to_pascal_case());
        let ty = &self.ty;
        let (derive, use_place_holder) = if super::entity::use_place_holder(ty)
        {
            rename_meta(&field_name)
        } else {
            simple_meta(&field_name)
        };
        let domain = super::domain::domain_tokens(ty, path);
        let ty = if boxed { quote!(Box<#ty>) } else { quote!(#ty) };
        tokens.append_all(quote! {
            #derive
            #eq
            #[holder(name = #wire_name)]
            #[holder(domain = #domain)]
            pub struct #id(#use_place_holder pub #ty);
        });
    }
}

fn simple_meta(field_name: &syn::Ident) -> (TokenStream, TokenStream) {
    (
        quote! {
            #[derive(Clone, Debug, PartialEq, AsRef, Deref, DerefMut, Into, From, ::step_p21_derive::Holder)]
            #[holder(table = Tables)]
            #[holder(field = #field_name)]
            #[holder(generate_deserialize)]
        },
        quote! {},
    )
}

fn rename_meta(field_name: &syn::Ident) -> (TokenStream, TokenStream) {
    (
        quote! {
            #[derive(Clone, Debug, PartialEq, AsRef, Deref, DerefMut, Into, From, ::step_p21_derive::Holder)]
            #[holder(table = Tables)]
            #[holder(field = #field_name)]
            #[holder(generate_deserialize)]
        },
        quote! {#[holder(use_place_holder)]},
    )
}

impl Enumeration {
    fn emit(&self, tokens: &mut TokenStream, supports_eq: bool) {
        let eq = supports_eq.then(|| quote! { #[derive(Eq)] });
        let id = format_ident!("{}", &self.id.to_pascal_case());
        let wire_names: Vec<_> = self
            .items
            .iter()
            .map(|name| name.to_ascii_uppercase())
            .collect();
        let bases: Vec<_> =
            self.items.iter().map(Inflector::to_pascal_case).collect();
        let reserved: std::collections::HashSet<_> =
            bases.iter().map(String::as_str).collect();
        let mut used = std::collections::HashSet::new();
        let items: Vec<_> = bases
            .iter()
            .enumerate()
            .map(|(index, base)| {
                if used.insert(base.clone()) {
                    return format_ident!("{base}");
                }
                let mut suffix = index + 1;
                loop {
                    let candidate = format!("{base}Variant{suffix}");
                    if !reserved.contains(candidate.as_str())
                        && used.insert(candidate.clone())
                    {
                        break format_ident!("{candidate}");
                    }
                    suffix += 1;
                }
            })
            .collect();
        tokens.append_all(quote! {
            #[derive(Debug, Clone, PartialEq, ::serde::Deserialize, ::serde::Serialize)]
            #eq
            pub enum #id {
                #( #[serde(rename = #wire_names)] #items ),*
            }
        });
    }
}

impl Select {
    fn emit(&self, tokens: &mut TokenStream, supports_eq: bool) {
        let eq = supports_eq.then(|| quote! { #[derive(Eq)] #[holder(eq)] });
        let id = format_ident!("{}", &self.id.to_pascal_case());
        let wire_name = self.id.to_ascii_uppercase();
        let mut entries = Vec::new();
        let mut wire_names = Vec::new();
        let mut entry_types = Vec::new();
        let mut use_place_holder = Vec::new();
        for ty in &self.types {
            match ty {
                TypeRef::Entity { name, .. } => {
                    let concrete = format_ident!("{}", name.to_pascal_case());
                    entries.push(concrete.clone());
                    wire_names.push(name.to_ascii_uppercase());
                    entry_types.push(quote! { Box<#concrete> });
                    use_place_holder
                        .push(quote! { #[holder(use_place_holder)] });
                }
                TypeRef::Named {
                    name, is_enumerate, ..
                } => {
                    entries.push(format_ident!("{}", name.to_pascal_case()));
                    wire_names.push(name.to_ascii_uppercase());
                    if *is_enumerate {
                        entry_types.push(quote! { #ty });
                        use_place_holder.push(quote! {});
                    } else {
                        entry_types.push(quote! { Box<#ty> });
                        use_place_holder
                            .push(quote! { #[holder(use_place_holder)] });
                    }
                }
                unsupported => {
                    let detail = format!(
                        "SELECT alternative must be a declared type or entity: {unsupported:?}"
                    );
                    tokens.append_all(quote! { compile_error!(#detail); });
                    return;
                }
            }
        }
        tokens.append_all(quote! {
            #[derive(Debug, Clone, PartialEq, Holder)]
            #eq
            #[holder(table = Tables)]
            #[holder(name = #wire_name)]
            #[holder(generate_deserialize)]
            pub enum #id {
                #(
                #use_place_holder
                #[holder(name = #wire_names)]
                #entries(#entry_types)
                ),*
            }
        });
    }
}
