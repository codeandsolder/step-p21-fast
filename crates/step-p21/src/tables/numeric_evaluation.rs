//! Iterative evaluation of local and graph-dependent numeric reads.
use super::{
    numeric::{
        self, NumericAttribute, NumericInstruction, NumericProgram,
        NumericRead, NumericValue,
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
    pub attribute: NumericAttribute,
    pub read: NumericRead,
}

pub(super) enum ResolvedReference {
    Value(NumericValue),
    Read(ReadAddress),
}

pub(super) trait GraphLookup {
    fn reference(
        &self,
        name: &Name,
        read: NumericRead,
    ) -> Result<ResolvedReference>;
    fn input(&self, address: ReadAddress) -> Result<CapturedRead>;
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
}

#[derive(Default)]
pub(super) struct Evaluation {
    values: HashMap<ReadAddress, NumericValue>,
}

enum Frame {
    Read(ReadAddress),
    Finish(ReadAddress),
    Program {
        entity: Option<u64>,
        code: &'static [NumericInstruction],
        base: usize,
    },
    Derive {
        address: ReadAddress,
        remaining: std::vec::IntoIter<NumericProgram>,
        previous: Option<NumericValue>,
        awaiting: bool,
    },
}

struct Execution<'a, F> {
    cache: &'a mut Evaluation,
    local: F,
    graph: &'a dyn GraphLookup,
    frames: Vec<Frame>,
    stack: Vec<NumericValue>,
    active: HashSet<ReadAddress>,
}

impl Evaluation {
    pub(super) fn read(
        &mut self,
        attribute: NumericAttribute,
        read: NumericRead,
        local: impl Fn(ReadAddress) -> Result<CapturedRead>,
        graph: &dyn GraphLookup,
    ) -> Result<NumericValue> {
        let address = ReadAddress {
            entity: None,
            attribute,
            read,
        };
        if let Some(value) = self.values.get(&address) {
            return Ok(*value);
        }
        let input = local(address)?;
        // Ordinary explicit bounds do not allocate an evaluator stack or
        // populate a memo table. Most numeric reads are just observations.
        if let CapturedRead::Value(value) = input {
            return Ok(value);
        }
        let mut execution = Execution {
            cache: self,
            local,
            graph,
            frames: Vec::new(),
            stack: Vec::new(),
            active: HashSet::new(),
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
                    .copied()
                    .ok_or_else(numeric::invalid_program)?;
                self.active.remove(&address);
                self.cache.values.insert(address, value);
            }
            Frame::Program { entity, code, base } => {
                self.program(entity, code, base)?;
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
            self.stack.push(*value);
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
        match input {
            CapturedRead::Value(value) => self.stack.push(value),
            CapturedRead::Reference(name, read) => {
                match self.graph.reference(&name, read)? {
                    ResolvedReference::Value(value) => self.stack.push(value),
                    ResolvedReference::Read(target) => {
                        self.frames.push(Frame::Read(target));
                    }
                }
            }
            CapturedRead::Derived(programs) => {
                self.frames.push(Frame::Derive {
                    address,
                    remaining: programs.into_iter(),
                    previous: None,
                    awaiting: false,
                });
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

    fn derive(
        &mut self,
        address: ReadAddress,
        mut remaining: std::vec::IntoIter<NumericProgram>,
        previous: Option<NumericValue>,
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
            None => self.stack.push(previous.ok_or(
                Error::NumericEvaluation("missing derived declaration"),
            )?),
        }
        Ok(())
    }
}
