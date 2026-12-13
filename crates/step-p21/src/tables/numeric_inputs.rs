//! Capture only the inputs needed for deferred numeric specifications.
use super::{
    AttributeSlot,
    domain::NumericCheck,
    numeric::{
        self, NumericAttribute, NumericContext, NumericInstruction,
        NumericProgram, NumericRead, NumericValue,
    },
};
use crate::{
    ast::Name,
    error::{Error, Result},
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
};

type ReadKey = (NumericAttribute, NumericRead);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum CapturedRead {
    Value(NumericValue),
    Reference(Name, NumericRead),
    Derived(Vec<NumericProgram>),
    Failed(String),
}

impl CapturedRead {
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
        lookup: &'a dyn Fn(&Name, NumericRead) -> Result<NumericValue>,
    ) -> CapturedEvaluation<'a> {
        CapturedEvaluation {
            inputs: self,
            lookup,
            state: RefCell::new(EvaluationState::default()),
        }
    }
}

pub(super) fn program_reads(
    program: &[NumericInstruction],
) -> impl Iterator<Item = ReadKey> + '_ {
    program.iter().filter_map(|instruction| match instruction {
        NumericInstruction::Read(attribute, read) => Some((*attribute, *read)),
        _ => None,
    })
}

#[derive(Default)]
struct EvaluationState {
    active: HashSet<ReadKey>,
    values: HashMap<ReadKey, NumericValue>,
}

pub(super) struct CapturedEvaluation<'a> {
    inputs: &'a CapturedInputs,
    lookup: &'a dyn Fn(&Name, NumericRead) -> Result<NumericValue>,
    state: RefCell<EvaluationState>,
}

impl NumericContext for CapturedEvaluation<'_> {
    fn read(
        &self,
        attribute: NumericAttribute,
        read: NumericRead,
    ) -> Result<NumericValue> {
        let key = (attribute, read);
        {
            let mut state = self.state.borrow_mut();
            if let Some(value) = state.values.get(&key) {
                return Ok(*value);
            }
            if !state.active.insert(key) {
                return Err(Error::CyclicDerivedAttribute(attribute));
            }
        }
        let result = match self.inputs.get(attribute, read) {
            CapturedRead::Value(value) => Ok(value),
            CapturedRead::Reference(name, read) => (self.lookup)(&name, read),
            CapturedRead::Derived(programs) => {
                numeric::evaluate_derivations(attribute, &programs, self)
            }
            CapturedRead::Failed(reason) => Err(Error::CapturedNumericInput {
                attribute,
                read,
                reason,
            }),
        };
        let mut state = self.state.borrow_mut();
        state.active.remove(&key);
        if let Ok(value) = result {
            state.values.insert(key, value);
        }
        result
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
        lookup: &dyn Fn(&Name, NumericRead) -> Result<NumericValue>,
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
