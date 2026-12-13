//! Numeric expression execution shared by schema folding and wire validation.
use super::{
    AttributeSlot,
    expression_value::{ExpressionValue, SequenceKind, SequenceValue},
};
use crate::{
    ast::Parameter,
    error::{Error, Result},
};

/// Exact integer intermediates and binary64 real values. The bit representation
/// allows compiled expression operands to have structural equality and hashing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NumericValue {
    Integer(i128),
    Real(u64),
    Indeterminate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NumericOperator {
    Add,
    Sub,
    Mul,
    Power,
    RealDiv,
    IntegerDiv,
    Mod,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NumericUnary {
    Negate,
    Abs,
    ToReal,
    RequireInteger,
}

impl NumericValue {
    /// Construct a finite real value.
    ///
    /// # Errors
    /// Nonfinite values cannot be represented.
    pub const fn real(value: f64) -> Result<Self> {
        if value.is_finite() {
            Ok(Self::Real(value.to_bits()))
        } else {
            Err(Error::NumericEvaluation("nonfinite real"))
        }
    }

    /// Convert a numeric value to the real representation.
    ///
    /// # Errors
    /// Indeterminate values cannot be converted.
    pub fn as_real(self) -> Result<f64> {
        match self {
            Self::Real(bits) => {
                let value = f64::from_bits(bits);
                if value.is_finite() {
                    Ok(value)
                } else {
                    Err(Error::NumericEvaluation("nonfinite real"))
                }
            }
            Self::Integer(value) => value
                .to_string()
                .parse()
                .map_err(|_| Error::NumericEvaluation("integer to real")),
            Self::Indeterminate => {
                Err(Error::NumericEvaluation("indeterminate real"))
            }
        }
    }

    fn integer_operand(self) -> Result<i128> {
        match self {
            Self::Integer(value) => Ok(value),
            Self::Real(bits) => exact_integer(f64::from_bits(bits).trunc())
                .ok_or(Error::NumericEvaluation("real to integer")),
            Self::Indeterminate => {
                Err(Error::NumericEvaluation("indeterminate integer"))
            }
        }
    }

    /// Reconcile results for the same logical attribute, preserving exact
    /// integer values rather than rounding them through binary64.
    #[must_use = "a missing result signals conflicting derivations"]
    pub(super) fn reconcile(self, other: Self) -> Option<Self> {
        match (self, other) {
            (Self::Indeterminate, Self::Indeterminate) => {
                Some(Self::Indeterminate)
            }
            (Self::Integer(lhs), Self::Integer(rhs)) => {
                (lhs == rhs).then_some(self)
            }
            (Self::Real(lhs), Self::Real(rhs)) => {
                let left = f64::from_bits(lhs);
                let right = f64::from_bits(rhs);
                if !left.is_finite() || !right.is_finite() {
                    None
                } else if left == 0.0 && right == 0.0 {
                    Some(Self::Real(0))
                } else {
                    (lhs == rhs).then_some(self)
                }
            }
            (Self::Integer(integer), Self::Real(bits))
            | (Self::Real(bits), Self::Integer(integer)) => {
                let real = f64::from_bits(bits);
                if !real.is_finite() || real.fract() != 0.0 {
                    return None;
                }
                (exact_integer(real)? == integer)
                    .then_some(Self::Integer(integer))
            }
            _ => None,
        }
    }

    /// Evaluate a numeric unary operator.
    ///
    /// # Errors
    /// Returns an error when the result is out of range.
    pub fn unary(self, operator: NumericUnary) -> Result<Self> {
        match (operator, self) {
            (_, Self::Indeterminate) => return Ok(self),
            (NumericUnary::ToReal, _) => return Self::real(self.as_real()?),
            (NumericUnary::RequireInteger, Self::Integer(_)) => {
                return Ok(self);
            }
            (NumericUnary::RequireInteger, _) => {
                return Err(Error::NumericEvaluation(
                    "derived attribute requires an integer",
                ));
            }
            _ => {}
        }
        match self {
            Self::Integer(value) => match operator {
                NumericUnary::Negate => value.checked_neg(),
                NumericUnary::Abs => value.checked_abs(),
                _ => None,
            }
            .map(Self::Integer)
            .ok_or(Error::NumericEvaluation("integer overflow")),
            Self::Real(bits) => Self::real(match operator {
                NumericUnary::Negate => -f64::from_bits(bits),
                NumericUnary::Abs => f64::from_bits(bits).abs(),
                _ => {
                    return Err(Error::NumericEvaluation(
                        "invalid unary operator",
                    ));
                }
            }),
            Self::Indeterminate => Ok(self),
        }
    }

    /// Evaluate an EXPRESS numeric binary operator.
    ///
    /// # Errors
    /// Rejects overflow, division by zero and nonfinite real results.
    pub fn binary(self, operator: NumericOperator, rhs: Self) -> Result<Self> {
        use NumericOperator::{Add, IntegerDiv, Mod, Mul, Power, RealDiv, Sub};
        if matches!(self, Self::Indeterminate)
            || matches!(rhs, Self::Indeterminate)
        {
            return Ok(Self::Indeterminate);
        }
        let invalid =
            Error::NumericEvaluation("invalid or overflowing arithmetic");
        if matches!(operator, IntegerDiv | Mod) {
            let (quotient, remainder) =
                div_mod(self.integer_operand()?, rhs.integer_operand()?)
                    .ok_or(invalid)?;
            return Ok(Self::Integer(if operator == IntegerDiv {
                quotient
            } else {
                remainder
            }));
        }
        if let (Self::Integer(lhs), Self::Integer(rhs)) = (self, rhs)
            && operator != RealDiv
            && !(operator == Power && rhs < 0)
        {
            let value = match operator {
                Add => lhs.checked_add(rhs),
                Sub => lhs.checked_sub(rhs),
                Mul => lhs.checked_mul(rhs),
                Power => integer_power(lhs, rhs),
                _ => None,
            };
            return value.map(Self::Integer).ok_or(invalid);
        }
        let lhs = self.as_real()?;
        let rhs = rhs.as_real()?;
        Self::real(match operator {
            Add => lhs + rhs,
            Sub => lhs - rhs,
            Mul => lhs * rhs,
            Power => lhs.powf(rhs),
            RealDiv => lhs / rhs,
            _ => return Err(invalid),
        })
    }
}

/// A primitive wire-value observation, before numeric arithmetic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NumericRead {
    Value,
    RealValue,
    IntegerValue,
    SizeOf,
    Length,
    BitLength,
    Sequence(SequenceKind),
    Path {
        steps: &'static [NumericPathStep],
    },
    Access {
        access: NumericAccess,
        steps: &'static [NumericPathStep],
    },
}

/// A qualified graph observation names both the logical attribute and the
/// actual partial entity that must be present in the selected instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NumericPathStep {
    pub candidates: &'static [NumericPathCandidate],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NumericPathCandidate {
    pub attribute: NumericAttribute,
    pub group: &'static str,
    pub access: NumericAccess,
}

/// A cursor into a finite graph of type-directed observation operations.
///
/// Node IDs, rather than recursive references, make equality and hashing
/// finite even when a SELECT alias points back to its own declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NumericAccess {
    pub nodes: &'static [NumericAccessNode],
    pub root: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NumericAccessNode {
    Read(NumericRead),
    Index {
        spec: NumericIndex,
        next: usize,
    },
    Range {
        begin: &'static [NumericInstruction],
        end: &'static [NumericInstruction],
        next: usize,
    },
    Select(&'static [NumericAlternative]),
    Alias {
        keyword: &'static str,
        next: usize,
    },
    Forward(usize),
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NumericAlternative {
    pub keyword: &'static str,
    pub node: usize,
}

impl NumericAccess {
    const fn at(self, root: usize) -> Self {
        Self { root, ..self }
    }

    const fn node(self) -> NumericAccessNode {
        let mut current = self.root;
        let mut remaining = self.nodes.len();
        while remaining != 0 && current < self.nodes.len() {
            match self.nodes[current] {
                NumericAccessNode::Forward(next) => current = next,
                node => return node,
            }
            remaining -= 1;
        }
        NumericAccessNode::Unsupported
    }

    pub(super) const fn read(
        self,
        steps: &'static [NumericPathStep],
    ) -> NumericRead {
        match self.node() {
            NumericAccessNode::Read(read) if steps.is_empty() => read,
            NumericAccessNode::Read(_) => NumericRead::Path { steps },
            _ => NumericRead::Access {
                access: self,
                steps,
            },
        }
    }

    pub(super) fn programs(
        self,
        lower: bool,
    ) -> Vec<&'static [NumericInstruction]> {
        // Every node belongs to this descriptor's reachable compilation
        // graph. Visit each once, including shared and recursive branches.
        let mut programs = Vec::new();
        for node in self.nodes {
            match node {
                NumericAccessNode::Index { spec, .. } => {
                    programs.push(if lower { spec.lower } else { spec.index });
                }
                NumericAccessNode::Range { begin, end, .. } if !lower => {
                    programs.extend([*begin, *end]);
                }
                _ => {}
            }
        }
        programs
    }
}

/// Index expressions are lexical to their originating program; ARRAY
/// lower bounds are evaluated in the owner of the indexed attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NumericIndex {
    pub index: &'static [NumericInstruction],
    pub lower: &'static [NumericInstruction],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IndexOffset {
    At(usize),
    Indeterminate,
}

impl NumericIndex {
    /// Constant subscripts select only one element during capture. Dynamic
    /// programs instead defer the selection until their inputs are known.
    pub(super) fn constant_offset(self) -> Option<IndexOffset> {
        let [NumericInstruction::Constant(index)] = self.index else {
            return None;
        };
        let [NumericInstruction::Constant(lower)] = self.lower else {
            return None;
        };
        index_offset(*index, *lower).ok()
    }
}

pub(super) fn index_offset(
    index: NumericValue,
    lower: NumericValue,
) -> Result<IndexOffset> {
    match (index, lower) {
        (NumericValue::Indeterminate, _) | (_, NumericValue::Indeterminate) => {
            Ok(IndexOffset::Indeterminate)
        }
        (NumericValue::Integer(index), NumericValue::Integer(lower)) => {
            Ok(index
                .checked_sub(lower)
                .and_then(|offset| usize::try_from(offset).ok())
                .map_or(IndexOffset::Indeterminate, IndexOffset::At))
        }
        _ => Err(Error::NumericEvaluation(
            "aggregate index and lower bound require integers",
        )),
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct NumericRange {
    pub begin: &'static [NumericInstruction],
    pub end: &'static [NumericInstruction],
}

impl NumericRange {
    pub(super) const fn constants(
        self,
    ) -> Option<(NumericValue, NumericValue)> {
        let [NumericInstruction::Constant(begin)] = self.begin else {
            return None;
        };
        let [NumericInstruction::Constant(end)] = self.end else {
            return None;
        };
        Some((*begin, *end))
    }
}

/// Inclusive one-based sequence range. Invalid endpoints are indeterminate.
pub(super) fn range_length(
    begin: NumericValue,
    end: NumericValue,
    length: usize,
) -> Result<Option<usize>> {
    match (begin, end) {
        (NumericValue::Indeterminate, _) | (_, NumericValue::Indeterminate) => {
            Ok(None)
        }
        (NumericValue::Integer(begin), NumericValue::Integer(end)) => {
            let (Ok(begin), Ok(end)) =
                (usize::try_from(begin), usize::try_from(end))
            else {
                return Ok(None);
            };
            Ok((begin != 0 && begin <= end && end <= length)
                .then(|| end - begin + 1))
        }
        _ => Err(Error::NumericEvaluation(
            "sequence range endpoints require integers",
        )),
    }
}

impl NumericRead {
    pub(super) const fn indexed_tail(self) -> Option<(NumericIndex, Self)> {
        let Self::Access { access, steps } = self else {
            return None;
        };
        let NumericAccessNode::Index { spec, next } = access.node() else {
            return None;
        };
        Some((spec, access.at(next).read(steps)))
    }

    pub(super) const fn range_tail(self) -> Option<(NumericRange, Self)> {
        let Self::Access { access, steps } = self else {
            return None;
        };
        let NumericAccessNode::Range { begin, end, next } = access.node()
        else {
            return None;
        };
        Some((NumericRange { begin, end }, access.at(next).read(steps)))
    }

    pub(super) fn select_type(self, keyword: &str) -> Result<Self> {
        let Self::Access { access, steps } = self else {
            return Err(Error::NumericEvaluation("missing SELECT observation"));
        };
        let next = match access.node() {
            NumericAccessNode::Select(alternatives) => alternatives
                .iter()
                .find(|alternative| alternative.keyword == keyword)
                .map(|alternative| alternative.node),
            NumericAccessNode::Alias {
                keyword: expected,
                next,
            } if expected == keyword => Some(next),
            _ => None,
        }
        .ok_or(Error::NumericEvaluation("selected type cannot be indexed"))?;
        Ok(access.at(next).read(steps))
    }

    pub(super) const fn alias(self) -> Option<(&'static str, Self)> {
        if let Self::Access { access, steps } = self
            && let NumericAccessNode::Alias { keyword, next } = access.node()
        {
            Some((keyword, access.at(next).read(steps)))
        } else {
            None
        }
    }

    pub(super) const fn selects_type(self) -> bool {
        if let Self::Access { access, .. } = self {
            matches!(
                access.node(),
                NumericAccessNode::Select(_) | NumericAccessNode::Alias { .. }
            )
        } else {
            false
        }
    }

    pub(super) fn needs_sequence_contents(self) -> bool {
        match self {
            Self::Sequence(_) => true,
            Self::Access { access, steps } if steps.is_empty() => {
                access.nodes.iter().any(|node| {
                    matches!(node, NumericAccessNode::Read(Self::Sequence(_)))
                })
            }
            _ => false,
        }
    }

    pub(super) fn read(
        self,
        mut parameter: &Parameter,
    ) -> Result<NumericValue> {
        while let Parameter::Typed {
            parameter: inner, ..
        } = parameter
        {
            parameter = inner;
        }
        if let Parameter::Ref(name) = parameter {
            return Err(Error::PendingNumericReference(name.clone()));
        }
        let count = match (self, parameter) {
            (_, Parameter::NotProvided) => {
                return Ok(NumericValue::Indeterminate);
            }
            (Self::Value | Self::IntegerValue, Parameter::Integer(value)) => {
                return Ok(NumericValue::Integer(i128::from(*value)));
            }
            (Self::RealValue, Parameter::Integer(value)) => {
                return NumericValue::real(
                    NumericValue::Integer(i128::from(*value)).as_real()?,
                );
            }
            (Self::IntegerValue, Parameter::Real(value)) => {
                return exact_integer(*value).map(NumericValue::Integer).ok_or(
                    Error::NumericEvaluation(
                        "narrowed integer value out of range or nonintegral",
                    ),
                );
            }
            (Self::Value | Self::RealValue, Parameter::Real(value)) => {
                return NumericValue::real(*value);
            }
            (Self::SizeOf, Parameter::List(values)) => values.len(),
            (Self::Length, Parameter::String(value)) => value.chars().count(),
            (Self::BitLength, Parameter::Binary(value)) => value.bit_len(),
            _ => {
                return Err(Error::NumericEvaluation(
                    "attribute value unavailable or incompatible",
                ));
            }
        };
        i128::try_from(count)
            .map(NumericValue::Integer)
            .map_err(|_| Error::NumericEvaluation("attribute size overflow"))
    }
}

/// Logical attribute identity: an explicit wire slot or an ordinary DERIVE
/// declaration (which has no wire slot).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NumericAttribute {
    Explicit(AttributeSlot),
    Derived {
        entity: &'static str,
        name: &'static str,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum NumericProgram {
    Code(&'static [NumericInstruction]),
    Unsupported(&'static str),
}

/// A declaration's numeric derivation, potentially overriding an inherited
/// attribute. Non-numeric or unsupported expressions still retain identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NumericDerivation {
    pub attribute: NumericAttribute,
    pub program: NumericProgram,
}

/// A compiled, postfix numeric expression. The compiler resolves each read
/// to the original explicit attribute slot, independent of source spelling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NumericInstruction {
    Constant(NumericValue),
    Text(&'static str),
    Bits(&'static [bool]),
    RequireSequence(SequenceKind),
    ObserveSequence(NumericRead),
    Read(NumericAttribute, NumericRead),
    Unary(NumericUnary),
    Binary(NumericOperator),
}

pub(super) trait NumericContext {
    fn capture_read(
        &self,
        attribute: NumericAttribute,
        read: NumericRead,
    ) -> super::numeric_inputs::CapturedRead {
        super::numeric_inputs::CapturedRead::from_result(
            self.read(attribute, read),
            read,
        )
    }

    fn defer_numeric(&self, _check: super::domain::NumericCheck) -> bool {
        false
    }

    fn reference(&self, _domain: super::Domain, _name: &crate::ast::Name) {}

    fn unique_values(
        &self,
        _keys: Vec<(usize, super::domain::ValueKey<'static>)>,
    ) {
    }

    fn restricted_reference(
        &self,
        _original: super::Domain,
        _narrowed: super::Domain,
        _name: &crate::ast::Name,
    ) {
    }

    fn read(
        &self,
        attribute: NumericAttribute,
        read: NumericRead,
    ) -> Result<ExpressionValue>;
}

pub(super) const fn invalid_program() -> Error {
    Error::NumericEvaluation("invalid expression program")
}

pub(super) fn finish_program(
    stack: &mut Vec<ExpressionValue>,
    base: usize,
) -> Result<ExpressionValue> {
    if stack.len() != base + 1 {
        return Err(invalid_program());
    }
    stack.pop().ok_or_else(invalid_program)
}

/// Execute value instructions for both top-level bound programs and
/// suspended derivations. The frame floor protects outer operands.
pub(super) fn apply_value_instruction(
    instruction: NumericInstruction,
    stack: &mut Vec<ExpressionValue>,
    base: usize,
) -> Result<()> {
    let value = match instruction {
        NumericInstruction::Constant(value) => ExpressionValue::Number(value),
        NumericInstruction::Text(value) => {
            ExpressionValue::Sequence(SequenceValue::Text(value.into()))
        }
        NumericInstruction::Bits(bits) => {
            ExpressionValue::Sequence(SequenceValue::Bits(
                crate::primitive::Binary::from_bits(
                    bits.len(),
                    bits.iter().copied(),
                )
                .map_err(|_| {
                    Error::NumericEvaluation("invalid binary literal")
                })?
                .into(),
            ))
        }
        NumericInstruction::ObserveSequence(read) if stack.len() > base => {
            stack
                .pop()
                .ok_or_else(invalid_program)?
                .observe_sequence(read)?
        }
        NumericInstruction::RequireSequence(kind) if stack.len() > base => {
            stack
                .pop()
                .ok_or_else(invalid_program)?
                .require_sequence(kind)?
        }
        NumericInstruction::Unary(operator) if stack.len() > base => {
            ExpressionValue::Number(
                stack
                    .pop()
                    .ok_or_else(invalid_program)?
                    .number()?
                    .unary(operator)?,
            )
        }
        NumericInstruction::Binary(operator)
            if stack.len().saturating_sub(base) >= 2 =>
        {
            let rhs = stack.pop().ok_or_else(invalid_program)?;
            stack
                .pop()
                .ok_or_else(invalid_program)?
                .binary(operator, rhs)?
        }
        _ => return Err(invalid_program()),
    };
    stack.push(value);
    Ok(())
}

pub(super) fn evaluate(
    program: &[NumericInstruction],
    context: Option<&dyn NumericContext>,
) -> Result<NumericValue> {
    let mut stack = Vec::new();
    for &instruction in program {
        if let NumericInstruction::Read(attribute, read) = instruction {
            stack.push(
                context
                    .ok_or(Error::NumericEvaluation("no entity context"))?
                    .read(attribute, read)?,
            );
        } else {
            apply_value_instruction(instruction, &mut stack, 0)?;
        }
    }
    finish_program(&mut stack, 0)?.number()
}

/// Convert a finite, exactly integral binary64 value without rounding or
/// saturating. Handles the full signed i128 range, including its minimum.
pub(super) fn exact_integer(value: f64) -> Option<i128> {
    if value == 0.0 {
        return Some(0);
    }
    let bits = value.to_bits();
    let exponent = i32::try_from((bits >> 52) & 0x7ff).ok()? - 1023;
    if !value.is_finite() || !(0..=127).contains(&exponent) {
        return None;
    }
    let mantissa = (bits & ((1_u64 << 52) - 1)) | (1_u64 << 52);
    let shift = exponent - 52;
    let magnitude = if shift < 0 {
        let shift = shift.unsigned_abs();
        let mask = (1_u64 << shift) - 1;
        if mantissa & mask != 0 {
            return None;
        }
        u128::from(mantissa >> shift)
    } else {
        u128::from(mantissa) << shift.unsigned_abs()
    };
    if value.is_sign_negative() {
        if magnitude == (1_u128 << 127) {
            Some(i128::MIN)
        } else {
            i128::try_from(magnitude).ok()?.checked_neg()
        }
    } else {
        i128::try_from(magnitude).ok()
    }
}

/// EXPRESS DIV/MOD: remainder has the divisor's sign.
fn div_mod(lhs: i128, rhs: i128) -> Option<(i128, i128)> {
    let quotient = lhs.checked_div(rhs)?;
    let remainder = lhs.checked_rem(rhs)?;
    if remainder != 0 && remainder.signum() != rhs.signum() {
        Some((quotient.checked_sub(1)?, remainder.checked_add(rhs)?))
    } else {
        Some((quotient, remainder))
    }
}

fn integer_power(mut base: i128, exponent: i128) -> Option<i128> {
    let mut exponent = u128::try_from(exponent).ok()?;
    let mut result = 1_i128;
    while exponent != 0 {
        if exponent & 1 == 1 {
            result = result.checked_mul(base)?;
        }
        exponent >>= 1;
        if exponent != 0 {
            base = base.checked_mul(base)?;
        }
    }
    Some(result)
}
