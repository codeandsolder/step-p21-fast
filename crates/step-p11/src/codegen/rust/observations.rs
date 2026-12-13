//! Compile target-side graph observations from all entity domain programs.
use crate::ir::{
    AttributeIdentity, BoundValue, DerivationProgram, Instruction,
    PathAttribute, Schema, SimpleType, TypeRef, ValueAccess,
};
use proc_macro2::TokenStream;
use quote::quote;
use std::collections::{BTreeMap, BTreeSet};

type PathReads =
    BTreeSet<(AttributeIdentity, ValueAccess, Vec<Vec<PathAttribute>>)>;

pub(super) fn collect(
    schema: &Schema,
    path: &syn::Path,
) -> BTreeMap<String, TokenStream> {
    let mut reads = PathReads::new();
    for entity in &schema.entities {
        for attribute in &entity.attributes {
            type_reads(&attribute.ty, &mut reads);
        }
        for restriction in &entity.redeclarations {
            type_reads(&restriction.original, &mut reads);
            type_reads(&restriction.narrowed, &mut reads);
        }
        for derivation in &entity.derivations {
            if let DerivationProgram::Code(program) = &derivation.program {
                program_reads(program, &mut reads);
            }
        }
    }
    let mut result = BTreeMap::<String, TokenStream>::new();
    for (first, access, remaining) in reads {
        let entity = first.entity();
        let (attribute, read) =
            super::domain::path_tokens(&first, &access, &remaining, path);
        result.entry(entity.to_owned()).or_default().extend(
            quote!(#[holder(numeric_observation = (#attribute, #read))]),
        );
    }
    result
}

fn program_reads(program: &[Instruction], reads: &mut PathReads) {
    for instruction in program {
        if let Instruction::ReadPath(steps) = instruction {
            for candidate in steps.iter().flatten() {
                access_reads(&candidate.access, reads);
            }
            // Each candidate of each hop may be the selected target.
            for index in 1..steps.len() {
                for candidate in &steps[index] {
                    reads.insert((
                        candidate.attribute.clone(),
                        candidate.access.clone(),
                        steps[index + 1..].to_vec(),
                    ));
                }
            }
        }
    }
}

fn access_reads(access: &ValueAccess, reads: &mut PathReads) {
    match access {
        ValueAccess::Index { spec, next } => {
            program_reads(&spec.index, reads);
            program_reads(&spec.lower, reads);
            access_reads(next, reads);
        }
        ValueAccess::Select(alternatives) => {
            for (_, access) in alternatives {
                access_reads(access, reads);
            }
        }
        ValueAccess::Alias { next, .. } => access_reads(next, reads),
        ValueAccess::Read(_) => {}
    }
}

fn bound_reads(bound: &BoundValue, reads: &mut PathReads) {
    if let BoundValue::Dynamic(program) = bound {
        program_reads(program, reads);
    }
}

fn type_reads(ty: &TypeRef, reads: &mut PathReads) {
    match ty {
        TypeRef::SimpleType(SimpleType::Real {
            precision: Some(bound),
        }) => bound_reads(bound, reads),
        TypeRef::SimpleType(
            SimpleType::String { width: Some(width) }
            | SimpleType::Binary { width: Some(width) },
        ) => bound_reads(&width.count, reads),
        TypeRef::Aggregate { base, bound, .. } => {
            if let Some(bound) = bound {
                bound_reads(&bound.lower, reads);
                bound_reads(&bound.upper, reads);
            }
            type_reads(base, reads);
        }
        _ => {}
    }
}
