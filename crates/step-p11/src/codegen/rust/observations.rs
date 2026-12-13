//! Compile target-side graph observations from all entity domain programs.
use crate::ir::{
    AttributeIdentity, BoundValue, DerivationProgram, Instruction, Schema,
    SimpleType, TypeRef,
};
use proc_macro2::TokenStream;
use quote::quote;
use std::collections::{BTreeMap, BTreeSet};
use step_p21::tables::NumericRead;

type PathReads = BTreeSet<(Vec<AttributeIdentity>, NumericRead)>;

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
    for (attributes, read) in reads {
        let entity = match &attributes[0] {
            AttributeIdentity::Explicit(slot) => &slot.entity,
            AttributeIdentity::Derived { entity, .. } => entity,
        };
        let (attribute, read) =
            super::domain::path_tokens(&attributes, read, path);
        result.entry(entity.clone()).or_default().extend(
            quote!(#[holder(numeric_observation = (#attribute, #read))]),
        );
    }
    result
}

fn program_reads(program: &[Instruction], reads: &mut PathReads) {
    for instruction in program {
        if let Instruction::ReadPath(attributes, read) = instruction {
            // Every hop can be a forward reference to another record.
            for index in 1..attributes.len() {
                reads.insert((attributes[index..].to_vec(), *read));
            }
        }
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
