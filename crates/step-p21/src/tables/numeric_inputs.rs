//! Capture only the inputs needed for deferred numeric specifications.
use super::{
    AttributeSlot,
    domain::NumericCheck,
    numeric::{
        NumericAttribute, NumericContext, NumericInstruction, NumericProgram,
        NumericRead, NumericValue,
    },
    numeric_evaluation::{Evaluation, GraphLookup},
};
use crate::{
    ast::{Name, Parameter},
    error::{Error, Result},
};
use std::{cell::RefCell, collections::BTreeMap, sync::Arc};

type ReadKey = (NumericAttribute, NumericRead);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum CapturedRead {
    Value(NumericValue),
    Reference(Name, NumericRead),
    Derived(Vec<NumericProgram>),
    Indexed(Arc<[Self]>),
    Failed(String),
}

impl CapturedRead {
    pub(super) fn parameter(
        mut value: &Parameter,
        read: NumericRead,
    ) -> Result<Self> {
        while let Parameter::Typed { parameter, .. } = value {
            value = parameter;
        }
        if let Parameter::Ref(name) = value {
            return Ok(Self::Reference(name.clone(), read));
        }
        if let Some((_, next)) = read.indexed_tail() {
            return match value {
                Parameter::NotProvided => {
                    Ok(Self::Value(NumericValue::Indeterminate))
                }
                Parameter::List(values) => Ok(Self::Indexed(
                    values
                        .iter()
                        .map(|value| {
                            Self::parameter(value, next).unwrap_or_else(
                                |error| Self::Failed(error.to_string()),
                            )
                        })
                        .collect(),
                )),
                _ => Err(Error::NumericEvaluation(
                    "indexed value is not an ordered aggregate",
                )),
            };
        }
        read.read(value).map(Self::Value)
    }

    pub(super) fn from_result(
        result: Result<NumericValue>,
        read: NumericRead,
    ) -> Self {
        match result {
            Ok(value) => Self::Value(value),
            Err(Error::PendingNumericReference(name)) => {
                Self::Reference(name, read)
            }
            Err(error) => Self::Failed(error.to_string()),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct CapturedInputs(BTreeMap<ReadKey, CapturedRead>);

impl CapturedInputs {
    pub(super) const fn new() -> Self {
        Self(BTreeMap::new())
    }

    pub(super) fn capture(
        reads: impl IntoIterator<Item = ReadKey>,
        context: &dyn NumericContext,
    ) -> Self {
        let mut inputs = BTreeMap::new();
        let mut pending: Vec<_> = reads.into_iter().collect();
        while let Some((attribute, read)) = pending.pop() {
            if inputs.contains_key(&(attribute, read)) {
                continue;
            }
            // The declared ARRAY lower bound belongs to this instance,
            // even if the index expression was written in a different one.
            let mut indexed = read;
            while let Some((spec, next)) = indexed.indexed_tail() {
                pending.extend(program_reads(spec.lower));
                indexed = next;
            }
            let input = context.capture_read(attribute, read);
            if let CapturedRead::Derived(programs) = &input {
                for program in programs {
                    if let NumericProgram::Code(code) = program {
                        pending.extend(program_reads(code));
                    }
                }
            }
            inputs.insert((attribute, read), input);
        }
        Self(inputs)
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn extend(&mut self, other: Self) {
        self.0.extend(other.0);
    }

    pub(super) fn get(
        &self,
        attribute: NumericAttribute,
        read: NumericRead,
    ) -> CapturedRead {
        self.0.get(&(attribute, read)).cloned().unwrap_or_else(|| {
            CapturedRead::Failed(
                "unavailable captured numeric input".to_owned(),
            )
        })
    }

    pub(super) fn evaluate<'a>(
        &'a self,
        lookup: &'a dyn GraphLookup,
    ) -> CapturedEvaluation<'a> {
        CapturedEvaluation {
            inputs: self,
            lookup,
            state: RefCell::new(Evaluation::default()),
        }
    }
}

pub(super) fn program_reads(
    program: &[NumericInstruction],
) -> impl Iterator<Item = ReadKey> {
    // All subscript expressions are evaluated in the lexical source
    // instance, including expressions embedded in later graph hops.
    let mut reads = Vec::new();
    let mut programs = vec![program];
    while let Some(program) = programs.pop() {
        for instruction in program {
            if let NumericInstruction::Read(attribute, read) = instruction {
                reads.push((*attribute, *read));
                match read {
                    NumericRead::Indexed { indices, steps, .. } => {
                        programs
                            .extend(indices.iter().map(|index| index.index));
                        path_index_programs(steps, &mut programs);
                    }
                    NumericRead::Path { steps } => {
                        path_index_programs(steps, &mut programs);
                    }
                    _ => {}
                }
            }
        }
    }
    reads.into_iter()
}

fn path_index_programs(
    steps: &[super::numeric::NumericPathStep],
    programs: &mut Vec<&[NumericInstruction]>,
) {
    programs.extend(
        steps
            .iter()
            .flat_map(|step| step.candidates.iter())
            .flat_map(|candidate| candidate.indices.iter())
            .map(|index| index.index),
    );
}

pub(super) struct CapturedEvaluation<'a> {
    inputs: &'a CapturedInputs,
    lookup: &'a dyn GraphLookup,
    state: RefCell<Evaluation>,
}

impl NumericContext for CapturedEvaluation<'_> {
    fn read(
        &self,
        attribute: NumericAttribute,
        read: NumericRead,
    ) -> Result<NumericValue> {
        self.state.borrow_mut().read(
            attribute,
            read,
            |address| Ok(self.inputs.get(address.attribute, address.read)),
            self.lookup,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct DeferredNumericCheck {
    pub source: u64,
    pub slot: Option<AttributeSlot>,
    pub check: NumericCheck,
    pub inputs: CapturedInputs,
}

impl DeferredNumericCheck {
    pub(super) fn validate(
        &self,
        lookup: &dyn GraphLookup,
    ) -> Result<Option<Name>> {
        let context = self.inputs.evaluate(lookup);
        match self.check.evaluate(Some(&context)) {
            Ok(()) => Ok(None),
            Err(Error::PendingNumericReference(name)) => Ok(Some(name)),
            Err(source) => Err(Error::ReferencedNumericDomain {
                source_id: self.source,
                slot: self.slot,
                source: Box::new(source),
            }),
        }
    }
}
