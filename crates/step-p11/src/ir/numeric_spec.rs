//! Compile numeric specifications into constants or instance expressions.
use super::{AttributeSlot, Named, Namespace, Scope, SemanticError};
use crate::ast::{
    self, BinaryOperator, BuiltInConstant, BuiltInFunction, Expression,
    FunctionCallName, Literal, QualifiableFactor, Qualifier, UnaryOperator,
};
use std::collections::{HashMap, HashSet};
use step_p21::tables::{
    NumericOperator, NumericRead, NumericUnary, NumericValue,
};

/// Numeric expression instructions resolve attribute names to original wire
/// slots.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Instruction {
    Constant(NumericValue),
    Read(AttributeSlot, NumericRead),
    Unary(NumericUnary),
    Binary(NumericOperator),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BoundValue {
    Integer(i64),
    Unbounded,
    Dynamic(Vec<Instruction>),
    Unsupported(String),
}

impl BoundValue {
    pub(super) fn from_expression(
        ns: &Namespace,
        scope: &Scope,
        expr: &Expression,
    ) -> Result<Self, SemanticError> {
        match Compiler::new(ns).compile(scope, expr)? {
            Value::Known(NumericValue::Integer(value)) => i64::try_from(value)
                .map(Self::Integer)
                .map_err(|_| invalid(expr)),
            Value::Known(NumericValue::Indeterminate) => Ok(Self::Unbounded),
            Value::Known(NumericValue::Real(_)) => Err(invalid(expr)),
            Value::Program(program) => Ok(Self::Dynamic(program)),
            Value::Unsupported => Ok(Self::Unsupported(format!("{expr:?}"))),
        }
    }
}

fn invalid(expr: &Expression) -> SemanticError {
    SemanticError::UnsupportedConstruct {
        context: "numeric type specification evaluation",
        detail: format!("{expr:?}"),
    }
}

#[derive(Clone)]
enum Value {
    Known(NumericValue),
    Program(Vec<Instruction>),
    Unsupported,
}

impl Value {
    fn append(self, program: &mut Vec<Instruction>) {
        match self {
            Self::Known(value) => program.push(Instruction::Constant(value)),
            Self::Program(instructions) => program.extend(instructions),
            Self::Unsupported => {}
        }
    }

    fn unary(
        self,
        operator: NumericUnary,
        expr: &Expression,
    ) -> Result<Self, SemanticError> {
        match self {
            Self::Known(value) => value
                .unary(operator)
                .map(Self::Known)
                .map_err(|_| invalid(expr)),
            Self::Program(mut program) => {
                program.push(Instruction::Unary(operator));
                Ok(Self::Program(program))
            }
            Self::Unsupported => Ok(Self::Unsupported),
        }
    }

    fn binary(
        self,
        operator: NumericOperator,
        rhs: Self,
        expr: &Expression,
    ) -> Result<Self, SemanticError> {
        match (self, rhs) {
            (Self::Unsupported, _) | (_, Self::Unsupported) => {
                Ok(Self::Unsupported)
            }
            (Self::Known(lhs), Self::Known(rhs)) => lhs
                .binary(operator, rhs)
                .map(Self::Known)
                .map_err(|_| invalid(expr)),
            (lhs, rhs) => {
                let mut program = Vec::new();
                lhs.append(&mut program);
                rhs.append(&mut program);
                program.push(Instruction::Binary(operator));
                Ok(Self::Program(program))
            }
        }
    }
}

struct Compiler<'a, 'st> {
    namespace: &'a Namespace<'st>,
    active: HashSet<String>,
    memo: HashMap<String, Value>,
}

impl<'a, 'st> Compiler<'a, 'st> {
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
            return self.read(scope, None, name, NumericRead::Value);
        };
        if let Some(value) = self.memo.get(name) {
            return Ok(value.clone());
        }
        if !self.active.insert(name.to_owned()) {
            return Err(SemanticError::CyclicConstant(name.to_owned()));
        }
        let value = self.compile(&constant_scope, &constant.expr)?;
        let ty = self.simple_type(&constant_scope, &constant.ty)?;
        let value = match (ty, value) {
            (Some(ast::SimpleType::Number), value)
            | (
                _,
                value @ (Value::Known(NumericValue::Indeterminate)
                | Value::Unsupported),
            )
            | (
                Some(ast::SimpleType::Integer),
                value @ Value::Known(NumericValue::Integer(_)),
            ) => value,
            (Some(ast::SimpleType::Real { .. }), Value::Known(value)) => {
                Value::Known(
                    NumericValue::real(
                        value.as_real().map_err(|_| invalid(&constant.expr))?,
                    )
                    .map_err(|_| invalid(&constant.expr))?,
                )
            }
            _ => return Err(invalid(&constant.expr)),
        };
        self.active.remove(name);
        self.memo.insert(name.to_owned(), value.clone());
        Ok(value)
    }

    fn simple_type(
        &self,
        scope: &Scope,
        mut ty: &'st ast::Type,
    ) -> Result<Option<&'st ast::SimpleType>, SemanticError> {
        let mut seen = HashSet::new();
        while let ast::Type::Named(name) = ty {
            let (path, index) = self.namespace.resolve(scope, name)?;
            if !seen.insert(index) {
                return Err(SemanticError::CyclicTypeAlias(path));
            }
            let Named::Type(declaration) = self.namespace.at(index)?.1 else {
                return Ok(None);
            };
            ty = &declaration.underlying_type;
        }
        if let ast::Type::Simple(ty) = ty {
            Ok(Some(ty))
        } else {
            Ok(None)
        }
    }

    fn read(
        &self,
        scope: &Scope,
        group: Option<&str>,
        name: &str,
        mut read: NumericRead,
    ) -> Result<Value, SemanticError> {
        let Some(slot) = self.namespace.explicit_slot(scope, group, name)?
        else {
            return Ok(Value::Unsupported);
        };
        if read == NumericRead::Value
            && let Some((schema, ty)) =
                self.namespace.slot_type(scope, &slot)?
            && matches!(
                self.simple_type(&schema, ty)?,
                Some(ast::SimpleType::Real { .. })
            )
        {
            read = NumericRead::RealValue;
        }
        Ok(Value::Program(vec![Instruction::Read(slot, read)]))
    }

    fn attribute(
        &self,
        scope: &Scope,
        expr: &Expression,
        read: NumericRead,
    ) -> Result<Value, SemanticError> {
        match expr {
            Expression::QualifiableFactor {
                factor: QualifiableFactor::Reference(name),
                qualifiers,
            } if qualifiers.is_empty() => self.read(scope, None, name, read),
            Expression::QualifiableFactor {
                factor:
                    QualifiableFactor::BuiltInConstant(BuiltInConstant::Self_),
                qualifiers,
            } => match qualifiers.as_slice() {
                [Qualifier::Attribute(name)] => {
                    self.read(scope, None, name, read)
                }
                [Qualifier::Group(group), Qualifier::Attribute(name)] => {
                    self.read(scope, Some(group), name, read)
                }
                _ => Ok(Value::Unsupported),
            },
            _ => Ok(Value::Unsupported),
        }
    }

    fn compile(
        &mut self,
        scope: &Scope,
        expr: &Expression,
    ) -> Result<Value, SemanticError> {
        match expr {
            Expression::Literal(Literal::Integer(value)) => {
                Ok(Value::Known(NumericValue::Integer(i128::from(*value))))
            }
            Expression::Literal(Literal::Real(value)) => {
                NumericValue::real(*value)
                    .map(Value::Known)
                    .map_err(|_| invalid(expr))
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
            } if qualifiers.is_empty() => {
                Ok(Value::Known(NumericValue::Indeterminate))
            }
            Expression::QualifiableFactor {
                factor:
                    QualifiableFactor::FunctionCall {
                        name: FunctionCallName::BuiltInFunction(function),
                        args,
                    },
                qualifiers,
            } if qualifiers.is_empty() => {
                self.function(scope, function, args, expr)
            }
            Expression::Unary { op, arg } => {
                let value = self.compile(scope, arg)?;
                match op {
                    UnaryOperator::Plus => Ok(value),
                    UnaryOperator::Minus => {
                        value.unary(NumericUnary::Negate, expr)
                    }
                    UnaryOperator::Not => Err(invalid(expr)),
                }
            }
            Expression::Binary { op, arg1, arg2 } => {
                let Some(operator) = numeric_operator(*op) else {
                    return Ok(Value::Unsupported);
                };
                self.compile(scope, arg1)?.binary(
                    operator,
                    self.compile(scope, arg2)?,
                    expr,
                )
            }
            _ => self.attribute(scope, expr, NumericRead::Value),
        }
    }

    fn function(
        &mut self,
        scope: &Scope,
        function: &BuiltInFunction,
        args: &[Expression],
        expr: &Expression,
    ) -> Result<Value, SemanticError> {
        let [arg] = args else {
            return Ok(Value::Unsupported);
        };
        let read = match function {
            BuiltInFunction::Abs => {
                return self
                    .compile(scope, arg)?
                    .unary(NumericUnary::Abs, expr);
            }
            BuiltInFunction::Sizeof => NumericRead::SizeOf,
            BuiltInFunction::Length => NumericRead::Length,
            BuiltInFunction::Blength => NumericRead::BitLength,
            _ => return Ok(Value::Unsupported),
        };
        self.attribute(scope, arg, read)
    }
}

const fn numeric_operator(op: BinaryOperator) -> Option<NumericOperator> {
    Some(match op {
        BinaryOperator::Add => NumericOperator::Add,
        BinaryOperator::Sub => NumericOperator::Sub,
        BinaryOperator::Mul => NumericOperator::Mul,
        BinaryOperator::Power => NumericOperator::Power,
        BinaryOperator::RealDiv => NumericOperator::RealDiv,
        BinaryOperator::IntegerDiv => NumericOperator::IntegerDiv,
        BinaryOperator::Mod => NumericOperator::Mod,
        _ => return None,
    })
}
