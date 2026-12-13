//! Capture only the inputs needed for deferred numeric specifications.
use super::{
    AttributeSlot,
    domain::NumericCheck,
    numeric::{
        IndexOffset, NumericAttribute, NumericContext, NumericInstruction,
        NumericProgram, NumericRead, NumericValue,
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
    Selected(NumericRead, Box<Self>),
    Uniform { length: usize, element: Arc<Self> },
    Failed(String),
}

impl CapturedRead {
    pub(super) fn parameter(
        mut value: &Parameter,
        read: NumericRead,
    ) -> Result<Self> {
        let original = read;
        let mut read = read;
        loop {
            if let Some((keyword, next)) = read.alias() {
                if let Parameter::Ref(name) = value {
                    return Ok(Self::selected(
                        read,
                        Self::Reference(name.clone(), read),
                    ));
                }
                if let Parameter::Typed {
                    keyword: actual,
                    parameter,
                } = value
                    && actual.as_ref() == keyword
                {
                    value = parameter;
                }
                read = next;
            } else if read.selects_type() {
                match value {
                    Parameter::Typed { keyword, parameter } => {
                        read = read.select_type(keyword)?;
                        value = parameter;
                    }
                    Parameter::Ref(name) => {
                        return Ok(Self::selected(
                            read,
                            Self::Reference(name.clone(), read),
                        ));
                    }
                    Parameter::NotProvided => return Ok(Self::indeterminate()),
                    _ => {
                        return Err(Error::NumericEvaluation(
                            "selected type cannot be indexed",
                        ));
                    }
                }
            } else {
                break;
            }
        }
        let input = Self::parameter_payload(value, read)?;
        Ok(if original == read {
            input
        } else {
            Self::selected(read, input)
        })
    }

    fn parameter_payload(
        mut value: &Parameter,
        read: NumericRead,
    ) -> Result<Self> {
        while let Parameter::Typed { parameter, .. } = value {
            value = parameter;
        }
        if let Parameter::Ref(name) = value {
            return Ok(Self::Reference(name.clone(), read));
        }
        if let Some((index, next)) = read.indexed_tail() {
            if let Some(offset) = index.constant_offset() {
                let selected = match offset {
                    IndexOffset::At(offset) => {
                        Self::element(value, offset, next)?
                    }
                    IndexOffset::Indeterminate => Self::indeterminate(),
                };
                return Ok(Self::selected(next, selected));
            }
            return match value {
                Parameter::NotProvided => Ok(Self::indeterminate()),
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
                Parameter::String(value) => Ok(Self::uniform(
                    value.chars().count(),
                    NumericRead::Length,
                    next,
                )),
                Parameter::Binary(value) => Ok(Self::uniform(
                    value.bit_len(),
                    NumericRead::BitLength,
                    next,
                )),
                _ => Err(Error::NumericEvaluation(
                    "indexed value is not an indexable sequence",
                )),
            };
        }
        read.read(value).map(Self::Value)
    }

    pub(super) const fn indeterminate() -> Self {
        Self::Value(NumericValue::Indeterminate)
    }

    pub(super) fn selected(read: NumericRead, value: Self) -> Self {
        match value {
            Self::Value(_) | Self::Failed(_) | Self::Selected(..) => value,
            _ => Self::Selected(read, Box::new(value)),
        }
    }

    /// The supported numeric observations of an individual character or
    /// bit depend only on its length, not its contents. Avoid allocating
    /// a captured observation for every character or bit in a sequence.
    fn uniform(length: usize, kind: NumericRead, read: NumericRead) -> Self {
        Self::Uniform {
            length,
            element: Arc::new(Self::unit(kind, read)),
        }
    }

    fn unit(kind: NumericRead, read: NumericRead) -> Self {
        if let Some((index, next)) = read.indexed_tail() {
            if let Some(offset) = index.constant_offset() {
                return if offset == IndexOffset::At(0) {
                    Self::selected(next, Self::unit(kind, next))
                } else {
                    Self::indeterminate()
                };
            }
            return Self::uniform(1, kind, next);
        }
        if read == kind {
            Self::Value(NumericValue::Integer(1))
        } else {
            Self::Failed(
                "attribute value unavailable or incompatible".to_owned(),
            )
        }
    }

    pub(super) fn element(
        value: &Parameter,
        offset: usize,
        read: NumericRead,
    ) -> Result<Self> {
        match value {
            Parameter::List(values) => values.get(offset).map_or_else(
                || Ok(Self::indeterminate()),
                |value| Self::parameter(value, read),
            ),
            Parameter::String(value) => {
                Ok(if value.chars().nth(offset).is_some() {
                    Self::unit(NumericRead::Length, read)
                } else {
                    Self::indeterminate()
                })
            }
            Parameter::Binary(value) => Ok(if offset < value.bit_len() {
                Self::unit(NumericRead::BitLength, read)
            } else {
                Self::indeterminate()
            }),
            Parameter::NotProvided => Ok(Self::indeterminate()),
            _ => Err(Error::NumericEvaluation(
                "indexed value is not an indexable sequence",
            )),
        }
    }

    pub(super) fn select(self, offset: usize) -> Option<Self> {
        match self {
            Self::Indexed(values) => Some(
                values
                    .get(offset)
                    .cloned()
                    .unwrap_or_else(Self::indeterminate),
            ),
            Self::Uniform { length, element } => Some(if offset < length {
                (*element).clone()
            } else {
                Self::indeterminate()
            }),
            _ => None,
        }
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
            if let NumericRead::Access { access, .. } = read {
                for program in access.programs(true) {
                    pending.extend(program_reads(program));
                }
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
                    NumericRead::Access { access, steps } => {
                        programs.extend(access.programs(false));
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
            .flat_map(|candidate| candidate.access.programs(false)),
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
