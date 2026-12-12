use crate::{
    ast::SimpleType,
    ir::{AggregateKind, BoundValue, TypeDecl, TypeRef},
};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};

pub(super) fn domain_ident(name: &str) -> syn::Ident {
    format_ident!("__step_domain_{name}")
}

pub(super) fn simple_domain(ty: SimpleType, path: &syn::Path) -> TokenStream {
    match ty {
        SimpleType::String_ {
            width_spec: Some(spec),
        } => {
            let width = spec.width;
            let fixed = spec.fixed;
            quote!(#path::tables::Domain::String { width: #width, fixed: #fixed })
        }
        SimpleType::Binary { width_spec } => {
            let width = width_spec.map_or_else(
                || quote!(None),
                |spec| {
                    let width = spec.width;
                    quote!(Some(#width))
                },
            );
            let fixed = width_spec.is_some_and(|spec| spec.fixed);
            quote!(#path::tables::Domain::Binary { width: #width, fixed: #fixed })
        }
        _ => quote!(#path::tables::Domain::Unconstrained),
    }
}

fn bound_tokens(value: &BoundValue, path: &syn::Path) -> TokenStream {
    let bound = quote!(#path::tables::BoundValue);
    match value {
        BoundValue::Integer(value) => quote!(#bound::Integer(#value)),
        BoundValue::Unbounded => quote!(#bound::Unbounded),
        BoundValue::Dynamic(expr) => quote!(#bound::Dynamic(#expr)),
    }
}

pub(super) fn domain_tokens(ty: &TypeRef, path: &syn::Path) -> TokenStream {
    let domain = quote!(#path::tables::Domain);
    match ty {
        TypeRef::SimpleType(ty) => simple_domain(ty.0, path),
        TypeRef::Entity { .. } => quote!(#domain::Entity),
        TypeRef::Named { name, .. } => {
            let keyword = name.to_ascii_uppercase();
            let function = domain_ident(name);
            quote!(#domain::Named { keyword: #keyword, domain: #function })
        }
        TypeRef::Aggregate {
            kind,
            base,
            bound,
            unique,
            optional,
        } => {
            let variant = match kind {
                AggregateKind::List => quote!(List),
                AggregateKind::Set => quote!(Set),
                AggregateKind::Bag => quote!(Bag),
                AggregateKind::Array => quote!(Array),
            };
            let (lower, upper) = bound.as_ref().map_or_else(
                || {
                    (
                        bound_tokens(&BoundValue::Integer(0), path),
                        bound_tokens(&BoundValue::Unbounded, path),
                    )
                },
                |bound| {
                    (
                        bound_tokens(&bound.lower, path),
                        bound_tokens(&bound.upper, path),
                    )
                },
            );
            let element = domain_tokens(base, path);
            let element = if *optional {
                quote!(#domain::Optional(&#element))
            } else {
                element
            };
            quote!(#domain::Aggregate {
                kind: #path::tables::AggregateKind::#variant,
                lower: #lower,
                upper: #upper,
                unique: #unique,
                element: &#element,
            })
        }
    }
}

pub(super) fn declaration_domain(
    decl: &TypeDecl,
    path: &syn::Path,
) -> TokenStream {
    let domain = quote!(#path::tables::Domain);
    match decl {
        TypeDecl::Simple(simple) => simple_domain(simple.ty.0, path),
        TypeDecl::Rename(rename) => domain_tokens(&rename.ty, path),
        TypeDecl::Enumeration(enumeration) => {
            let keyword = enumeration.id.to_ascii_uppercase();
            let members = enumeration
                .items
                .iter()
                .map(|member| member.to_ascii_uppercase());
            quote!(#domain::Enumeration { name: #keyword, members: &[#(#members),*] })
        }
        TypeDecl::Select(select) => {
            let alternatives =
                select.types.iter().map(|ty| domain_tokens(ty, path));
            quote!(#domain::Select(&[#(#alternatives),*]))
        }
    }
}
