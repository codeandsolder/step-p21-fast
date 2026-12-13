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
                quote!(#domain::String { width: #bound, fixed: #fixed })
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
        SimpleType::Number | SimpleType::Real { precision: None } => {
            quote!(#domain::Scalar(#path::tables::ScalarDomain::Number))
        }
        SimpleType::Integer => {
            quote!(#domain::Scalar(#path::tables::ScalarDomain::Integer))
        }
        SimpleType::Logical => {
            quote!(#domain::Scalar(#path::tables::ScalarDomain::Logical))
        }
        SimpleType::Boolean => {
            quote!(#domain::Scalar(#path::tables::ScalarDomain::Boolean))
        }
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
        Instruction::Text(text) => quote!(#token::Text(#text)),
        Instruction::Bits { bit_len, bytes } => {
            let bytes = bytes.iter();
            quote!(#token::Bits { bit_len: #bit_len, bytes: &[#(#bytes),*] })
        }
        Instruction::ObserveSequence(read) => {
            let read = read_tokens(*read, path);
            quote!(#token::ObserveSequence(#read))
        }
        Instruction::RequireSequence(kind) => {
            let kind = format_ident!("{kind:?}");
            quote!(#token::RequireSequence(#path::tables::SequenceKind::#kind))
        }
        Instruction::Read(attribute, read) => {
            let attribute = attribute_tokens(attribute, path);
            let read = read_tokens(*read, path);
            quote!(#token::Read(#attribute, #read))
        }
        Instruction::ReadPath(steps) => {
            let (attribute, read) = path_tokens(
                &steps[0][0].attribute,
                &steps[0][0].access,
                &steps[1..],
                path,
            );
            quote!(#token::Read(#attribute, #read))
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

fn read_tokens(
    read: step_p21::tables::NumericRead,
    path: &syn::Path,
) -> TokenStream {
    if let step_p21::tables::NumericRead::Sequence(kind) = read {
        let kind = format_ident!("{kind:?}");
        quote!(#path::tables::NumericRead::Sequence(#path::tables::SequenceKind::#kind))
    } else {
        let read = format_ident!("{read:?}");
        quote!(#path::tables::NumericRead::#read)
    }
}

fn access_tokens(
    access: &crate::ir::ValueAccess,
    path: &syn::Path,
) -> TokenStream {
    use crate::ir::AccessNode;
    let kind = quote!(#path::tables::NumericAccessNode);
    let nodes = access.nodes.iter().map(|node| match node {
        AccessNode::Read(read) => {
            let read = read_tokens(*read, path);
            quote!(#kind::Read(#read))
        }
        AccessNode::Index { spec, next } => {
            let index = spec.index.iter().map(|instruction| instruction_tokens(instruction, path));
            let lower = spec.lower.iter().map(|instruction| instruction_tokens(instruction, path));
            quote!(#kind::Index { spec: #path::tables::NumericIndex { index: &[#(#index),*], lower: &[#(#lower),*] }, next: #next })
        }
        AccessNode::Range { begin, end, next } => {
            let begin = begin.iter().map(|instruction| instruction_tokens(instruction, path));
            let end = end.iter().map(|instruction| instruction_tokens(instruction, path));
            quote!(#kind::Range { begin: &[#(#begin),*], end: &[#(#end),*], next: #next })
        }
        AccessNode::Alias { keyword, next } => {
            let keyword = keyword.to_ascii_uppercase();
            quote!(#kind::Alias { keyword: #keyword, next: #next })
        }
        AccessNode::Select(alternatives) => {
            let alternatives = alternatives.iter().map(|(keyword, access)| {
                let keyword = keyword.to_ascii_uppercase();
                quote!(#path::tables::NumericAlternative { keyword: #keyword, node: #access })
            });
            quote!(#kind::Select(&[#(#alternatives),*]))
        }
        AccessNode::Forward(next) => quote!(#kind::Forward(#next)),
        AccessNode::Unsupported => quote!(#kind::Unsupported),
    });
    let root = access.root;
    quote!(#path::tables::NumericAccess { nodes: &[#(#nodes),*], root: #root })
}

pub(super) fn path_tokens(
    first: &crate::ir::AttributeIdentity,
    access: &crate::ir::ValueAccess,
    remaining: &[Vec<crate::ir::PathAttribute>],
    path: &syn::Path,
) -> (TokenStream, TokenStream) {
    let attribute = attribute_tokens(first, path);
    let kind = quote!(#path::tables::NumericRead);
    let steps = remaining.iter().map(|alternatives| {
        let candidates = alternatives.iter().map(|candidate| {
            let attribute = attribute_tokens(&candidate.attribute, path);
            let group = candidate.group.to_ascii_uppercase();
            let access = access_tokens(&candidate.access, path);
            quote!(#path::tables::NumericPathCandidate { attribute: #attribute, group: #group, access: #access })
        });
        quote!(#path::tables::NumericPathStep { candidates: &[#(#candidates),*] })
    });
    let read = if let Some(crate::ir::AccessNode::Read(read)) =
        access.nodes.get(access.root)
    {
        if remaining.is_empty() {
            read_tokens(*read, path)
        } else {
            quote!(#kind::Path { steps: &[#(#steps),*] })
        }
    } else {
        let access = access_tokens(access, path);
        quote!(#kind::Access { access: #access, steps: &[#(#steps),*] })
    };
    (attribute, read)
}

fn attribute_tokens(
    attribute: &crate::ir::AttributeIdentity,
    path: &syn::Path,
) -> TokenStream {
    use crate::ir::AttributeIdentity;
    let kind = quote!(#path::tables::NumericAttribute);
    match attribute {
        AttributeIdentity::Explicit(slot) => {
            let entity = slot.entity.to_ascii_uppercase();
            let index = slot.index;
            quote!(#kind::Explicit(#path::tables::AttributeSlot { entity: #entity, index: #index }))
        }
        AttributeIdentity::Derived { entity, name } => {
            let entity = entity.to_ascii_uppercase();
            quote!(#kind::Derived { entity: #entity, name: #name })
        }
    }
}

pub(super) fn derivation_tokens(
    derivation: &crate::ir::Derivation,
    path: &syn::Path,
) -> TokenStream {
    use crate::ir::DerivationProgram;
    let attribute = attribute_tokens(&derivation.attribute, path);
    let kind = quote!(#path::tables::NumericProgram);
    let program = match &derivation.program {
        DerivationProgram::Code(program) => {
            let instructions = program
                .iter()
                .map(|instruction| instruction_tokens(instruction, path));
            quote!(#kind::Code(&[#(#instructions),*]))
        }
        DerivationProgram::Unsupported(expression) => {
            quote!(#kind::Unsupported(#expression))
        }
    };
    quote!(#path::tables::NumericDerivation { attribute: #attribute, program: #program })
}

pub(super) fn domain_tokens(ty: &TypeRef, path: &syn::Path) -> TokenStream {
    let domain = quote!(#path::tables::Domain);
    match ty {
        TypeRef::SimpleType(ty) => simple_domain(ty, path),
        TypeRef::Entity { name, .. } => {
            let name = name.to_ascii_uppercase();
            quote!(#domain::Entity(#name))
        }
        TypeRef::Named { name, .. } => {
            let keyword = name.to_ascii_uppercase();
            let function = domain_ident(name);
            quote!(#domain::Named(#path::tables::NamedDomain { keyword: #keyword, resolve: #function }))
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
