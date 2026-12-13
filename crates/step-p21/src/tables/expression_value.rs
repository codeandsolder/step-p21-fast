//! Actual expression values, distinct from numeric observations of them.
use super::numeric::{NumericOperator, NumericRead, NumericValue};
use crate::{
    ast::Parameter,
    error::{Error, Result},
    primitive::Binary,
};
use std::sync::Arc;

/// Simple sequence types in EXPRESS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SequenceKind {
    Text,
    Bits,
}

impl SequenceKind {
    pub(super) fn parameter_length(value: &Parameter) -> Option<(Self, usize)> {
        match value {
            Parameter::String(value) => {
                Some((Self::Text, value.chars().count()))
            }
            Parameter::Binary(value) => Some((Self::Bits, value.bit_len())),
            _ => None,
        }
    }

    pub(super) fn observe_length(
        self,
        length: usize,
        read: NumericRead,
    ) -> Result<NumericValue> {
        if matches!(
            (self, read),
            (Self::Text, NumericRead::Length)
                | (Self::Bits, NumericRead::BitLength)
        ) {
            i128::try_from(length)
                .map(NumericValue::Integer)
                .map_err(|_| {
                    Error::NumericEvaluation("sequence length overflow")
                })
        } else {
            Err(Error::NumericEvaluation(
                "incompatible sequence observation",
            ))
        }
    }
}

/// Actual sequence contents shared between compiler and runtime evaluation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum SequenceValue {
    Text(Arc<str>),
    Bits(Arc<Binary>),
}

impl SequenceValue {
    pub(super) fn parameter(value: &Parameter) -> Option<Self> {
        match value {
            Parameter::String(value) => {
                Some(Self::Text(Arc::from(value.as_str())))
            }
            Parameter::Binary(value) => {
                Some(Self::Bits(Arc::new(value.clone())))
            }
            _ => None,
        }
    }

    pub(super) const fn kind(&self) -> SequenceKind {
        match self {
            Self::Text(_) => SequenceKind::Text,
            Self::Bits(_) => SequenceKind::Bits,
        }
    }

    pub(super) fn len(&self) -> usize {
        match self {
            Self::Text(value) => value.chars().count(),
            Self::Bits(value) => value.bit_len(),
        }
    }

    pub(super) fn slice(&self, start: usize, count: usize) -> Result<Self> {
        match self {
            Self::Text(value) => {
                let mut boundaries = value
                    .char_indices()
                    .map(|(index, _)| index)
                    .chain(std::iter::once(value.len()));
                let begin = boundaries
                    .nth(start)
                    .ok_or(Error::NumericEvaluation("invalid string range"))?;
                let end = if count == 0 {
                    begin
                } else {
                    boundaries.nth(count - 1).ok_or(
                        Error::NumericEvaluation("invalid string range"),
                    )?
                };
                Ok(Self::Text(Arc::from(&value[begin..end])))
            }
            Self::Bits(value) => value
                .slice_bits(start, count)
                .map(|value| Self::Bits(Arc::new(value)))
                .map_err(|_| Error::NumericEvaluation("invalid binary range")),
        }
    }

    fn concat(&self, other: &Self) -> Result<Self> {
        match (self, other) {
            (Self::Text(lhs), Self::Text(rhs)) => {
                let capacity = lhs.len().checked_add(rhs.len()).ok_or(
                    Error::NumericEvaluation("string length overflow"),
                )?;
                let mut value = String::with_capacity(capacity);
                value.push_str(lhs);
                value.push_str(rhs);
                Ok(Self::Text(Arc::from(value)))
            }
            (Self::Bits(lhs), Self::Bits(rhs)) => lhs
                .concat_bits(rhs)
                .map(|value| Self::Bits(Arc::new(value)))
                .map_err(|_| {
                    Error::NumericEvaluation("binary length overflow")
                }),
            _ => Err(Error::NumericEvaluation(
                "incompatible sequence concatenation",
            )),
        }
    }

    pub(super) fn observe(self, read: NumericRead) -> Result<ExpressionValue> {
        if matches!(read, NumericRead::Sequence(expected) if self.kind() == expected)
        {
            Ok(ExpressionValue::Sequence(self))
        } else {
            self.kind()
                .observe_length(self.len(), read)
                .map(ExpressionValue::Number)
        }
    }
}

/// A value of an expression, prior to any numeric observation.
#[derive(Debug, Clone)]
pub enum ExpressionValue {
    Number(NumericValue),
    Sequence(SequenceValue),
}

impl ExpressionValue {
    /// Extract a numeric or indeterminate value.
    ///
    /// # Errors
    /// Rejects sequence values.
    pub fn number(self) -> Result<NumericValue> {
        match self {
            Self::Number(value) => Ok(value),
            Self::Sequence(_) => Err(Error::NumericEvaluation(
                "numeric expression requires a number",
            )),
        }
    }

    /// Evaluate a length or bit-length observation.
    ///
    /// # Errors
    /// Rejects incompatible operand types.
    pub fn observe_sequence(self, read: NumericRead) -> Result<Self> {
        match self {
            Self::Number(NumericValue::Indeterminate) => Ok(self),
            Self::Sequence(value) => value.observe(read),
            Self::Number(_) => Err(Error::NumericEvaluation(
                "sequence observation requires STRING or BINARY",
            )),
        }
    }

    /// Check the declared sequence result type.
    ///
    /// # Errors
    /// Rejects a result of a different type.
    pub fn require_sequence(self, expected: SequenceKind) -> Result<Self> {
        if matches!(&self, Self::Sequence(value) if value.kind() == expected)
            || matches!(self, Self::Number(NumericValue::Indeterminate))
        {
            Ok(self)
        } else {
            Err(Error::NumericEvaluation(
                "derived attribute requires a compatible sequence",
            ))
        }
    }

    /// Evaluate a numeric unary operator.
    ///
    /// # Errors
    /// Rejects incompatible operands or overflowing arithmetic.
    pub fn unary(self, operator: super::numeric::NumericUnary) -> Result<Self> {
        self.number()?.unary(operator).map(Self::Number)
    }

    pub(super) fn reconcile(self, other: Self) -> Option<Self> {
        match (self, other) {
            (Self::Number(lhs), Self::Number(rhs)) => {
                lhs.reconcile(rhs).map(Self::Number)
            }
            (Self::Sequence(lhs), Self::Sequence(rhs)) if lhs == rhs => {
                Some(Self::Sequence(lhs))
            }
            _ => None,
        }
    }

    /// Evaluate arithmetic or sequence concatenation.
    ///
    /// # Errors
    /// Rejects incompatible operands or overflowing arithmetic.
    pub fn binary(self, operator: NumericOperator, rhs: Self) -> Result<Self> {
        match (self, rhs) {
            (Self::Number(lhs), Self::Number(rhs)) => {
                lhs.binary(operator, rhs).map(Self::Number)
            }
            (Self::Number(NumericValue::Indeterminate), _)
            | (_, Self::Number(NumericValue::Indeterminate)) => {
                Ok(Self::Number(NumericValue::Indeterminate))
            }
            (Self::Sequence(lhs), Self::Sequence(rhs))
                if operator == NumericOperator::Add =>
            {
                lhs.concat(&rhs).map(Self::Sequence)
            }
            _ => Err(Error::NumericEvaluation(
                "incompatible expression operands",
            )),
        }
    }
}
