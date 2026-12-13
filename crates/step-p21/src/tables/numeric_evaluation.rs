//! Iterative evaluation of local and graph-dependent numeric reads.
use super::{
    expression_value::ExpressionValue,
    numeric::{
        self, IndexOffset, NumericAttribute, NumericInstruction,
        NumericProgram, NumericRead, NumericValue,
    },
    numeric_inputs::CapturedRead,
};
use crate::{
    ast::Name,
    error::{Error, Result},
};
use std::collections::{HashMap, HashSet};

/// None identifies the currently evaluated source instance. Graph targets
/// have their own identity even when their declarations are identical.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct ReadAddress {
    pub entity: Option<u64>,
    pub scope: Option<u64>,
    pub attribute: NumericAttribute,
    pub read: NumericRead,
}

/// Qualifiers and lexical index scopes do not alter the actual value
/// produced by an attribute's effective derivation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct DerivedAddress {
    entity: Option<u64>,
    attribute: NumericAttribute,
}

impl From<ReadAddress> for DerivedAddress {
    fn from(address: ReadAddress) -> Self {
        Self {
            entity: address.entity,
            attribute: address.attribute,
        }
    }
}

pub(super) enum ResolvedReference {
    Value(ExpressionValue),
    Read(ReadAddress),
}

pub(super) trait GraphLookup {
    fn reference(
        &self,
        name: &Name,
        read: NumericRead,
    ) -> Result<ResolvedReference>;
    fn input(&self, address: ReadAddress) -> Result<CapturedRead>;
    fn select_type(
        &self,
        name: &Name,
        read: NumericRead,
    ) -> Result<CapturedRead>;
    fn sequence(&self, name: &Name, read: NumericRead) -> Result<CapturedRead>;
    fn index(
        &self,
        name: &Name,
        offset: usize,
        read: NumericRead,
    ) -> Result<CapturedRead>;
}

/// Local decoding can discover graph dependencies, but cannot resolve them
/// until the record has been staged in the reference index.
pub(super) struct Unresolved;

impl GraphLookup for Unresolved {
    fn reference(
        &self,
        name: &Name,
        _read: NumericRead,
    ) -> Result<ResolvedReference> {
        Err(Error::PendingNumericReference(name.clone()))
    }

    fn input(&self, _address: ReadAddress) -> Result<CapturedRead> {
        Err(Error::NumericEvaluation("no graph observation context"))
    }

    fn select_type(
        &self,
        name: &Name,
        _read: NumericRead,
    ) -> Result<CapturedRead> {
        Err(Error::PendingNumericReference(name.clone()))
    }

    fn sequence(
        &self,
        name: &Name,
        _read: NumericRead,
    ) -> Result<CapturedRead> {
        Err(Error::PendingNumericReference(name.clone()))
    }

    fn index(
        &self,
        name: &Name,
        _offset: usize,
        _read: NumericRead,
    ) -> Result<CapturedRead> {
        Err(Error::PendingNumericReference(name.clone()))
    }
}

#[derive(Default)]
pub(super) struct Evaluation {
    values: HashMap<ReadAddress, ExpressionValue>,
    derived: HashMap<DerivedAddress, ExpressionValue>,
}

enum Frame {
    Read(ReadAddress),
    Finish(ReadAddress),
    Program {
        entity: Option<u64>,
        code: &'static [NumericInstruction],
        base: usize,
    },
    Index {
        address: ReadAddress,
        input: CapturedRead,
        next: NumericRead,
    },
    Range {
        address: ReadAddress,
        input: CapturedRead,
        next: NumericRead,
    },
    Derive {
        address: ReadAddress,
        remaining: std::vec::IntoIter<NumericProgram>,
        previous: Option<ExpressionValue>,
        awaiting: bool,
    },
}

struct Execution<'a, F> {
    cache: &'a mut Evaluation,
    local: F,
    graph: &'a dyn GraphLookup,
    frames: Vec<Frame>,
    stack: Vec<ExpressionValue>,
    active: HashSet<ReadAddress>,
    active_derived: HashSet<DerivedAddress>,
}

impl Evaluation {
    pub(super) fn read(
        &mut self,
        attribute: NumericAttribute,
        read: NumericRead,
        local: impl Fn(ReadAddress) -> Result<CapturedRead>,
        graph: &dyn GraphLookup,
    ) -> Result<ExpressionValue> {
        let address = ReadAddress {
            entity: None,
            scope: None,
            attribute,
            read,
        };
        if let Some(value) = self.values.get(&address) {
            return Ok(value.clone());
        }
        let input = local(address)?;
        // Ordinary explicit bounds do not allocate an evaluator stack or
        // populate a memo table. Most numeric reads are just observations.
        if let CapturedRead::Value(value) = input {
            return Ok(ExpressionValue::Number(value));
        }
        let mut execution = Execution {
            cache: self,
            local,
            graph,
            frames: Vec::new(),
            stack: Vec::new(),
            active: HashSet::new(),
            active_derived: HashSet::new(),
        };
        execution.enter(address, input)?;
        while let Some(frame) = execution.frames.pop() {
            execution.step(frame)?;
        }
        numeric::finish_program(&mut execution.stack, 0)
    }
}

impl<F: Fn(ReadAddress) -> Result<CapturedRead>> Execution<'_, F> {
    fn step(&mut self, frame: Frame) -> Result<()> {
        match frame {
            Frame::Read(address) => self.read(address)?,
            Frame::Finish(address) => {
                let value = self
                    .stack
                    .last()
                    .cloned()
                    .ok_or_else(numeric::invalid_program)?;
                self.active.remove(&address);
                self.cache.values.insert(address, value);
            }
            Frame::Program { entity, code, base } => {
                self.program(entity, code, base)?;
            }
            Frame::Index {
                address,
                input,
                next,
            } => self.index(address, input, next)?,
            Frame::Range {
                address,
                input,
                next,
            } => {
                let end = self
                    .stack
                    .pop()
                    .ok_or_else(numeric::invalid_program)?
                    .number()?;
                let begin = self
                    .stack
                    .pop()
                    .ok_or_else(numeric::invalid_program)?
                    .number()?;
                let selected = self.range(input, begin, end, next)?;
                self.observe(address, next, selected)?;
            }
            Frame::Derive {
                address,
                remaining,
                previous,
                awaiting,
            } => self.derive(address, remaining, previous, awaiting)?,
        }
        Ok(())
    }

    fn read(&mut self, address: ReadAddress) -> Result<()> {
        if let Some(value) = self.cache.values.get(&address) {
            self.stack.push(value.clone());
            return Ok(());
        }
        let input = if address.entity.is_some() {
            self.graph.input(address)?
        } else {
            (self.local)(address)?
        };
        self.enter(address, input)
    }

    fn enter(
        &mut self,
        address: ReadAddress,
        input: CapturedRead,
    ) -> Result<()> {
        if !self.active.insert(address) {
            return Err(Error::CyclicDerivedAttribute(address.attribute));
        }
        self.frames.push(Frame::Finish(address));
        self.observe(address, address.read, input)
    }

    fn observe(
        &mut self,
        address: ReadAddress,
        read: NumericRead,
        input: CapturedRead,
    ) -> Result<()> {
        let mut read = read;
        let mut input = input;
        loop {
            if let CapturedRead::Selected(next, selected) = input {
                read = next;
                input = *selected;
                continue;
            }
            if read.selects_type()
                && let CapturedRead::Reference(name, selected) = &input
            {
                input = self.graph.select_type(name, *selected)?;
                continue;
            }
            if let Some((range, next)) = read.range_tail()
                && matches!(
                    input,
                    CapturedRead::Sequence { .. }
                        | CapturedRead::Content(_)
                        | CapturedRead::Reference(_, _)
                )
            {
                if let Some((begin, end)) = range.constants() {
                    input = self.range(input, begin, end, next)?;
                    read = next;
                    continue;
                }
                let base = self.stack.len();
                self.frames.push(Frame::Range {
                    address,
                    input,
                    next,
                });
                self.frames.push(Frame::Program {
                    entity: address.scope,
                    code: range.end,
                    base: base + 1,
                });
                self.frames.push(Frame::Program {
                    entity: address.scope,
                    code: range.begin,
                    base,
                });
                return Ok(());
            }
            let Some((index, next)) = read.indexed_tail() else {
                break;
            };
            if !matches!(
                input,
                CapturedRead::Indexed(_)
                    | CapturedRead::Sequence { .. }
                    | CapturedRead::Content(_)
                    | CapturedRead::Reference(_, _)
            ) {
                break;
            }
            if let Some(offset) = index.constant_offset() {
                input = self.select(input, offset, next)?;
                read = next;
                continue;
            }
            let base = self.stack.len();
            self.frames.push(Frame::Index {
                address,
                input,
                next,
            });
            self.frames.push(Frame::Program {
                entity: address.entity,
                code: index.lower,
                base: base + 1,
            });
            self.frames.push(Frame::Program {
                entity: address.scope,
                code: index.index,
                base,
            });
            return Ok(());
        }
        self.finish_observation(address, read, input)
    }

    fn finish_observation(
        &mut self,
        address: ReadAddress,
        read: NumericRead,
        input: CapturedRead,
    ) -> Result<()> {
        match input {
            CapturedRead::Value(value) => {
                self.stack.push(ExpressionValue::Number(value));
            }
            CapturedRead::Content(value) => {
                self.stack.push(value.observe(read)?);
            }
            CapturedRead::Reference(name, read) => {
                match self.graph.reference(&name, read)? {
                    ResolvedReference::Value(value) => self.stack.push(value),
                    ResolvedReference::Read(mut target) => {
                        target.scope = address.scope;
                        self.frames.push(Frame::Read(target));
                    }
                }
            }
            CapturedRead::Derived(programs) => {
                self.enter_derivation(address, programs)?;
            }
            CapturedRead::Indexed(_)
            | CapturedRead::Sequence { .. }
            | CapturedRead::Selected(..) => {
                return Err(numeric::invalid_program());
            }
            CapturedRead::Failed(reason) => {
                return Err(Error::CapturedNumericInput {
                    attribute: address.attribute,
                    read: address.read,
                    reason,
                });
            }
        }
        Ok(())
    }

    fn index(
        &mut self,
        address: ReadAddress,
        input: CapturedRead,
        next: NumericRead,
    ) -> Result<()> {
        let lower = self
            .stack
            .pop()
            .ok_or_else(numeric::invalid_program)?
            .number()?;
        let index = self
            .stack
            .pop()
            .ok_or_else(numeric::invalid_program)?
            .number()?;
        let selected =
            self.select(input, numeric::index_offset(index, lower)?, next)?;
        self.observe(address, next, selected)
    }

    fn select(
        &self,
        input: CapturedRead,
        offset: IndexOffset,
        read: NumericRead,
    ) -> Result<CapturedRead> {
        let IndexOffset::At(offset) = offset else {
            return Ok(CapturedRead::indeterminate());
        };
        match input {
            CapturedRead::Reference(name, _) => {
                self.graph.index(&name, offset, read)
            }
            input => input.select(offset, read),
        }
    }

    fn range(
        &self,
        input: CapturedRead,
        begin: NumericValue,
        end: NumericValue,
        read: NumericRead,
    ) -> Result<CapturedRead> {
        let input = match input {
            CapturedRead::Reference(name, _) => {
                self.graph.sequence(&name, read)?
            }
            input => input,
        };
        input.range(begin, end, read)
    }

    fn program(
        &mut self,
        entity: Option<u64>,
        code: &'static [NumericInstruction],
        base: usize,
    ) -> Result<()> {
        let Some((&instruction, rest)) = code.split_first() else {
            if self.stack.len() != base + 1 {
                return Err(numeric::invalid_program());
            }
            return Ok(());
        };
        self.frames.push(Frame::Program {
            entity,
            code: rest,
            base,
        });
        if let NumericInstruction::Read(attribute, read) = instruction {
            self.frames.push(Frame::Read(ReadAddress {
                entity,
                scope: entity,
                attribute,
                read,
            }));
        } else {
            numeric::apply_value_instruction(
                instruction,
                &mut self.stack,
                base,
            )?;
        }
        Ok(())
    }

    fn enter_derivation(
        &mut self,
        address: ReadAddress,
        programs: Vec<NumericProgram>,
    ) -> Result<()> {
        let derived = DerivedAddress::from(address);
        if let Some(value) = self.cache.derived.get(&derived) {
            return self.observe_derived(address, value.clone());
        }
        if !self.active_derived.insert(derived) {
            return Err(Error::CyclicDerivedAttribute(address.attribute));
        }
        self.frames.push(Frame::Derive {
            address,
            remaining: programs.into_iter(),
            previous: None,
            awaiting: false,
        });
        Ok(())
    }

    fn observe_derived(
        &mut self,
        address: ReadAddress,
        value: ExpressionValue,
    ) -> Result<()> {
        match value {
            ExpressionValue::Sequence(value) => self.observe(
                address,
                address.read,
                CapturedRead::Content(value),
            ),
            ExpressionValue::Number(value)
                if matches!(value, NumericValue::Indeterminate)
                    || matches!(
                        address.read,
                        NumericRead::Value
                            | NumericRead::RealValue
                            | NumericRead::IntegerValue
                    ) =>
            {
                self.stack.push(ExpressionValue::Number(value));
                Ok(())
            }
            ExpressionValue::Number(_) => Err(Error::NumericEvaluation(
                "incompatible numeric observation",
            )),
        }
    }

    fn derive(
        &mut self,
        address: ReadAddress,
        mut remaining: std::vec::IntoIter<NumericProgram>,
        previous: Option<ExpressionValue>,
        awaiting: bool,
    ) -> Result<()> {
        let previous = if awaiting {
            let next = self.stack.pop().ok_or_else(numeric::invalid_program)?;
            Some(match previous {
                Some(previous) => previous.reconcile(next).ok_or(
                    Error::AmbiguousDerivedAttribute(address.attribute),
                )?,
                None => next,
            })
        } else {
            previous
        };
        match remaining.next() {
            Some(NumericProgram::Code(code)) => {
                self.frames.push(Frame::Derive {
                    address,
                    remaining,
                    previous,
                    awaiting: true,
                });
                self.frames.push(Frame::Program {
                    entity: address.entity,
                    code,
                    base: self.stack.len(),
                });
            }
            Some(NumericProgram::Unsupported(expression)) => {
                return Err(Error::UnsupportedDerivation(expression));
            }
            None => {
                let value = previous.ok_or(Error::NumericEvaluation(
                    "missing derived declaration",
                ))?;
                let derived = DerivedAddress::from(address);
                self.active_derived.remove(&derived);
                self.cache.derived.insert(derived, value.clone());
                self.observe_derived(address, value)?;
            }
        }
        Ok(())
    }
}
