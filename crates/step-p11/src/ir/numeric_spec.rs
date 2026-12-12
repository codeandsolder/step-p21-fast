//! Checked constant evaluation shared by aggregate bounds and primitive
//! domains.
use super::{Named, Namespace, Scope, SemanticError};
use crate::ast::{
    self, BinaryOperator, Expression, Literal, QualifiableFactor, UnaryOperator,
};
use std::collections::{HashMap, HashSet};

/// A bound that can be checked statically, is indeterminate, or requires
/// instance-dependent EXPRESS evaluation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BoundValue {
    Integer(i64),
    Unbounded,
    Dynamic(String),
}

impl BoundValue {
    pub(super) fn from_expression(
        ns: &Namespace,
        scope: &Scope,
        expr: &Expression,
    ) -> Result<Self, SemanticError> {
        match Evaluator::new(ns).evaluate(scope, expr)? {
            Value::Integer(value) => i64::try_from(value)
                .map(Self::Integer)
                .map_err(|_| invalid(expr)),
            Value::Indeterminate => Ok(Self::Unbounded),
            Value::Dynamic => Ok(Self::Dynamic(format!("{expr:?}"))),
            Value::Real(_) => Err(invalid(expr)),
        }
    }
}

fn invalid(expr: &Expression) -> SemanticError {
    SemanticError::UnsupportedConstruct {
        context: "numeric type specification evaluation",
        detail: format!("{expr:?}"),
    }
}

#[derive(Clone, Copy)]
enum Value {
    Integer(i128),
    Real(f64),
    Indeterminate,
    Dynamic,
}

impl Value {
    fn real(self, expr: &Expression) -> Result<f64, SemanticError> {
        match self {
            Self::Real(value) => Ok(value),
            Self::Integer(value) => {
                value.to_string().parse().map_err(|_| invalid(expr))
            }
            _ => Err(invalid(expr)),
        }
    }

    fn integer_operand(self, expr: &Expression) -> Result<i128, SemanticError> {
        match self {
            Self::Integer(value) => Ok(value),
            // Format the already-integral binary floating-point value exactly;
            // this is not a lossy or saturating float-to-integer cast.
            Self::Real(value) => format!("{:.0}", value.trunc())
                .parse()
                .map_err(|_| invalid(expr)),
            _ => Err(invalid(expr)),
        }
    }

    fn finite(value: f64, expr: &Expression) -> Result<Self, SemanticError> {
        if value.is_finite() {
            Ok(Self::Real(value))
        } else {
            Err(invalid(expr))
        }
    }
}

struct Evaluator<'a, 'st> {
    namespace: &'a Namespace<'st>,
    active: HashSet<String>,
    memo: HashMap<String, Value>,
}

impl<'a, 'st> Evaluator<'a, 'st> {
    fn new(namespace: &'a Namespace<'st>) -> Self {
        Self {
            namespace,
            active: HashSet::new(),
            memo: HashMap::new(),
        }
    }

    fn reference(
        &mut self,
        scope: &Scope,
        name: &str,
    ) -> Result<Value, SemanticError> {
        let Some((constant_scope, constant)) =
            self.namespace.constant(scope, name)?
        else {
            return Ok(Value::Dynamic);
        };
        if let Some(value) = self.memo.get(name) {
            return Ok(*value);
        }
        if !self.active.insert(name.to_owned()) {
            return Err(SemanticError::CyclicConstant(name.to_owned()));
        }
        let value = self.evaluate(&constant_scope, &constant.expr)?;
        let ty = self.constant_type(&constant_scope, constant)?;
        let value = match (ty, value) {
            (ast::SimpleType::Number, value)
            | (_, value @ (Value::Indeterminate | Value::Dynamic)) => value,
            (ast::SimpleType::Integer, value @ Value::Integer(_)) => value,
            (ast::SimpleType::Real { .. }, value) => {
                Value::Real(value.real(&constant.expr)?)
            }
            _ => return Err(invalid(&constant.expr)),
        };
        self.active.remove(name);
        self.memo.insert(name.to_owned(), value);
        Ok(value)
    }

    fn constant_type(
        &self,
        scope: &Scope,
        constant: &'st ast::Constant,
    ) -> Result<&'st ast::SimpleType, SemanticError> {
        let mut ty = &constant.ty;
        let mut seen = HashSet::new();
        while let ast::Type::Named(name) = ty {
            let (path, index) = self.namespace.resolve(scope, name)?;
            if !seen.insert(index) {
                return Err(SemanticError::CyclicTypeAlias(path));
            }
            let Named::Type(declaration) = self.namespace.at(index)?.1 else {
                return Err(invalid(&constant.expr));
            };
            ty = &declaration.underlying_type;
        }
        if let ast::Type::Simple(
            ty @ (ast::SimpleType::Integer
            | ast::SimpleType::Number
            | ast::SimpleType::Real { .. }),
        ) = ty
        {
            Ok(ty)
        } else {
            Err(invalid(&constant.expr))
        }
    }

    fn evaluate(
        &mut self,
        scope: &Scope,
        expr: &Expression,
    ) -> Result<Value, SemanticError> {
        use ast::BuiltInConstant;
        match expr {
            Expression::Literal(Literal::Integer(value)) => {
                Ok(Value::Integer(i128::from(*value)))
            }
            Expression::Literal(Literal::Real(value)) => {
                Value::finite(*value, expr)
            }
            Expression::Literal(_) => Err(invalid(expr)),
            Expression::QualifiableFactor {
                factor: QualifiableFactor::Reference(name),
                qualifiers,
            } if qualifiers.is_empty() => self.reference(scope, name),
            Expression::QualifiableFactor {
                factor:
                    QualifiableFactor::BuiltInConstant(
                        BuiltInConstant::Indeterminate,
                    ),
                qualifiers,
            } if qualifiers.is_empty() => Ok(Value::Indeterminate),
            Expression::Unary { op, arg } => {
                match (op, self.evaluate(scope, arg)?) {
                    (UnaryOperator::Plus, value) => Ok(value),
                    (UnaryOperator::Minus, Value::Integer(value)) => value
                        .checked_neg()
                        .map(Value::Integer)
                        .ok_or_else(|| invalid(expr)),
                    (UnaryOperator::Minus, Value::Real(value)) => {
                        Ok(Value::Real(-value))
                    }
                    (UnaryOperator::Minus, value) => Ok(value),
                    (UnaryOperator::Not, _) => Err(invalid(expr)),
                }
            }
            Expression::Binary { op, arg1, arg2 } => {
                self.binary(scope, *op, arg1, arg2, expr)
            }
            _ => Ok(Value::Dynamic),
        }
    }

    fn binary(
        &mut self,
        scope: &Scope,
        op: BinaryOperator,
        arg1: &Expression,
        arg2: &Expression,
        expr: &Expression,
    ) -> Result<Value, SemanticError> {
        use BinaryOperator::{Add, IntegerDiv, Mod, Mul, Power, RealDiv, Sub};
        if !matches!(op, Add | Sub | Mul | Power | RealDiv | IntegerDiv | Mod) {
            return Ok(Value::Dynamic);
        }
        let lhs = self.evaluate(scope, arg1)?;
        let rhs = self.evaluate(scope, arg2)?;
        match (lhs, rhs) {
            (Value::Indeterminate, _) | (_, Value::Indeterminate) => {
                return Ok(Value::Indeterminate);
            }
            (Value::Dynamic, _) | (_, Value::Dynamic) => {
                return Ok(Value::Dynamic);
            }
            _ => {}
        }
        if matches!(op, IntegerDiv | Mod) {
            let (quotient, remainder) =
                div_mod(lhs.integer_operand(expr)?, rhs.integer_operand(expr)?)
                    .ok_or_else(|| invalid(expr))?;
            return Ok(Value::Integer(if op == IntegerDiv {
                quotient
            } else {
                remainder
            }));
        }
        if let (Value::Integer(lhs), Value::Integer(rhs)) = (lhs, rhs)
            && op != RealDiv
        {
            let value = match op {
                Add => lhs.checked_add(rhs),
                Sub => lhs.checked_sub(rhs),
                Mul => lhs.checked_mul(rhs),
                Power => integer_power(lhs, rhs),
                _ => None,
            };
            return value.map(Value::Integer).ok_or_else(|| invalid(expr));
        }
        let lhs = lhs.real(expr)?;
        let rhs = rhs.real(expr)?;
        let value = match op {
            Add => lhs + rhs,
            Sub => lhs - rhs,
            Mul => lhs * rhs,
            Power => lhs.powf(rhs),
            RealDiv => lhs / rhs,
            _ => return Err(invalid(expr)),
        };
        Value::finite(value, expr)
    }
}

/// EXPRESS 12.1: remainder has the divisor's sign, not the dividend's.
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
