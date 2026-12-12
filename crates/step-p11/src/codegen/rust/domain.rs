use crate::ir::{
    AggregateKind, BoundValue, Instruction, SimpleType, TypeDecl, TypeRef,
};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};

pub(super) fn domain_ident(name: &str) -> syn::Ident {
    format_ident!("__step_domain_{name}")
}

pub(super) fn simple_domain(ty: &SimpleType, path: &syn::Path) -> TokenStream {
    let domain = quote!(#path::tables::Domain);
    match ty {
        SimpleType::String { width } | SimpleType::Binary { width } => {
            let (bound, fixed) = width.as_ref().map_or_else(
                || (quote!(None), false),
                |spec| {
                    let bound = bound_tokens(&spec.count, path);
                    (quote!(Some(#bound)), spec.fixed)
                },
            );
            if matches!(ty, SimpleType::String { .. }) {
                // Unconstrained STRING was already checked by the typed
                // deserializer. Retain the compact descriptor in that case.
                if width.is_none() {
                    quote!(#domain::Unconstrained)
                } else {
                    quote!(#domain::String { width: #bound, fixed: #fixed })
                }
            } else {
                quote!(#domain::Binary { width: #bound, fixed: #fixed })
            }
        }
        SimpleType::Real {
            precision: Some(precision),
        } => {
            let precision = bound_tokens(precision, path);
            quote!(#domain::RealPrecision(#precision))
        }
        _ => quote!(#domain::Unconstrained),
    }
}

fn bound_tokens(value: &BoundValue, path: &syn::Path) -> TokenStream {
    let bound = quote!(#path::tables::BoundValue);
    match value {
        BoundValue::Integer(value) => quote!(#bound::Integer(#value)),
        BoundValue::Unbounded => quote!(#bound::Unbounded),
        BoundValue::Dynamic(program) => {
            let instructions = program
                .iter()
                .map(|instruction| instruction_tokens(instruction, path));
            quote!(#bound::Dynamic(&[#(#instructions),*]))
        }
        BoundValue::Unsupported(expr) => quote!(#bound::Unsupported(#expr)),
    }
}

fn instruction_tokens(
    instruction: &Instruction,
    path: &syn::Path,
) -> TokenStream {
    use step_p21::tables::NumericValue;
    let token = quote!(#path::tables::NumericInstruction);
    let value = quote!(#path::tables::NumericValue);
    match instruction {
        Instruction::Constant(constant) => {
            let constant = match constant {
                NumericValue::Integer(n) => quote!(#value::Integer(#n)),
                NumericValue::Real(bits) => quote!(#value::Real(#bits)),
                NumericValue::Indeterminate => quote!(#value::Indeterminate),
            };
            quote!(#token::Constant(#constant))
        }
        Instruction::Read(slot, read) => {
            let entity = slot.entity.to_ascii_uppercase();
            let index = slot.index;
            let read = format_ident!("{read:?}");
            quote!(#token::Read(#path::tables::AttributeSlot { entity: #entity, index: #index }, #path::tables::NumericRead::#read))
        }
        Instruction::Unary(operator) => {
            let operator = format_ident!("{operator:?}");
            quote!(#token::Unary(#path::tables::NumericUnary::#operator))
        }
        Instruction::Binary(operator) => {
            let operator = format_ident!("{operator:?}");
            quote!(#token::Binary(#path::tables::NumericOperator::#operator))
        }
    }
}

pub(super) fn domain_tokens(ty: &TypeRef, path: &syn::Path) -> TokenStream {
    let domain = quote!(#path::tables::Domain);
    match ty {
        TypeRef::SimpleType(ty) => simple_domain(ty, path),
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
        TypeDecl::Simple(simple) => simple_domain(&simple.ty, path),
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
