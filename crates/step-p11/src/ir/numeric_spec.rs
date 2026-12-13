//! Compile numeric specifications into constants or instance expressions.
use super::{
    AttributeSlot, Named, Namespace, Scope, SemanticError,
    attribute_mapping::Origin,
};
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
    Read(AttributeIdentity, NumericRead),
    ReadPath(Vec<PathAttribute>, NumericRead),
    Unary(NumericUnary),
    Binary(NumericOperator),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AttributeIdentity {
    Explicit(AttributeSlot),
    Derived { entity: String, name: String },
}

/// A graph hop carries the original logical slot and the entity group
/// required by the qualifier. These can differ for inherited attributes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PathAttribute {
    pub attribute: AttributeIdentity,
    pub group: String,
}

impl AttributeIdentity {
    pub(crate) fn entity(&self) -> &str {
        match self {
            Self::Explicit(slot) => &slot.entity,
            Self::Derived { entity, .. } => entity,
        }
    }

    fn from_origin(origin: Origin) -> Option<Self> {
        match origin {
            Origin::Explicit(slot) => Some(Self::Explicit(slot)),
            Origin::Derived { entity, name } => {
                Some(Self::Derived { entity, name })
            }
            Origin::Inverse { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DerivationProgram {
    Code(Vec<Instruction>),
    Unsupported(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Derivation {
    pub attribute: AttributeIdentity,
    pub program: DerivationProgram,
}

pub(super) fn derivations(
    ns: &Namespace,
    scope: &Scope,
    entity: &ast::Entity,
) -> Result<Vec<Derivation>, SemanticError> {
    let Some(clause) = &entity.derive_clause else {
        return Ok(Vec::new());
    };
    let mut result = Vec::with_capacity(clause.attributes.len());
    for attr in &clause.attributes {
        let origin = match &attr.attr {
            ast::AttributeDecl::Reference(name) => Some(Origin::Derived {
                entity: entity.name.clone(),
                name: name.clone(),
            }),
            ast::AttributeDecl::Qualified {
                group, attribute, ..
            } => ns.attribute_origin(scope, Some(group), attribute)?,
        };
        let Some(attribute) = origin.and_then(AttributeIdentity::from_origin)
        else {
            return Err(invalid(&attr.expr));
        };
        let mut compiler = Compiler::new(ns);
        // All derivations retain their identity, even when their return
        // type or expression is outside the numeric evaluator's scope.
        let ty = compiler.simple_type(
            &scope.popped().ok_or_else(|| invalid(&attr.expr))?,
            &attr.ty,
        )?;
        let expression_value = match ty {
            Some(ast::SimpleType::Integer) => compiler
                .compile(scope, &attr.expr)?
                .unary(NumericUnary::RequireInteger, &attr.expr)?,
            Some(ast::SimpleType::Real { .. }) => compiler
                .compile(scope, &attr.expr)?
                .unary(NumericUnary::ToReal, &attr.expr)?,
            Some(ast::SimpleType::Number) => {
                compiler.compile(scope, &attr.expr)?
            }
            _ => Value::Unsupported,
        };
        let program = match expression_value {
            Value::Unsupported => {
                DerivationProgram::Unsupported(format!("{:?}", attr.expr))
            }
            value => {
                let mut program = Vec::new();
                value.append(&mut program);
                DerivationProgram::Code(program)
            }
        };
        result.push(Derivation { attribute, program });
    }
    Ok(result)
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

enum NavigationOrigin {
    Missing,
    Ambiguous,
    Unique(Scope, Origin),
}

impl NavigationOrigin {
    fn unique(self) -> Option<(Scope, Origin)> {
        if let Self::Unique(scope, origin) = self {
            Some((scope, origin))
        } else {
            None
        }
    }
}

fn type_names(ty: &ast::Type) -> &[String] {
    match ty {
        ast::Type::Named(name) => std::slice::from_ref(name),
        ast::Type::Select { types, .. } => types,
        _ => &[],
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
        let Some(origin) =
            self.namespace.attribute_origin(scope, group, name)?
        else {
            return Ok(Value::Unsupported);
        };
        if read == NumericRead::Value
            && let Some((schema, ty)) =
                self.namespace.attribute_type(scope, &origin)?
            && matches!(
                self.simple_type(&schema, ty)?,
                Some(ast::SimpleType::Real { .. })
            )
        {
            read = NumericRead::RealValue;
        }
        let Some(attribute) = AttributeIdentity::from_origin(origin) else {
            return Ok(Value::Unsupported);
        };
        Ok(Value::Program(vec![Instruction::Read(attribute, read)]))
    }

    fn entity_scopes(
        &self,
        scope: &Scope,
        ty: &'st ast::Type,
    ) -> Result<Vec<Scope>, SemanticError> {
        let mut visited = HashSet::new();
        let mut pending: Vec<_> = type_names(ty)
            .iter()
            .map(|name| (scope.clone(), name.as_str()))
            .collect();
        let mut entities = Vec::new();
        while let Some((scope, name)) = pending.pop() {
            let (path, index) = self.namespace.resolve(&scope, name)?;
            if !visited.insert(index) {
                continue;
            }
            match self.namespace.at(index)?.1 {
                Named::Entity(_) => {
                    entities.push(path.scope.entity(&path.name));
                }
                Named::Type(declaration) => pending.extend(
                    type_names(&declaration.underlying_type)
                        .iter()
                        .map(|name| (path.scope.clone(), name.as_str())),
                ),
            }
        }
        Ok(entities)
    }

    fn unique_origin(
        &self,
        scopes: &[Scope],
        name: &str,
    ) -> Result<NavigationOrigin, SemanticError> {
        let mut result = NavigationOrigin::Missing;
        for scope in scopes {
            let Some((_, entity)) = scope.last() else {
                continue;
            };
            let Some(schema) = scope.popped() else {
                continue;
            };
            let Some(visible) =
                self.namespace.attribute_layouts(&schema)?.get(entity)
            else {
                continue;
            };
            let Some(origin) = visible.origin(name) else {
                if visible.contains(name) {
                    return Ok(NavigationOrigin::Ambiguous);
                }
                continue;
            };
            if let NavigationOrigin::Unique(previous_scope, previous) = &result
            {
                // Slots are schema-local. Equal spellings in different
                // schemas do not identify a common attribute.
                if *previous != origin
                    || Some(schema) != previous_scope.popped()
                {
                    return Ok(NavigationOrigin::Ambiguous);
                }
            } else {
                result = NavigationOrigin::Unique(scope.clone(), origin);
            }
        }
        Ok(result)
    }

    fn navigation_origin(
        &self,
        scopes: &[Scope],
        group: Option<&str>,
        name: &str,
    ) -> Result<Option<(Scope, Origin)>, SemanticError> {
        if let Some(group) = group {
            for scope in scopes
                .iter()
                .filter_map(|scope| self.namespace.related_group(scope, group))
            {
                if let Some(origin) =
                    self.namespace.declared_attribute_origin(&scope, name)?
                {
                    return Ok(Some((scope, origin)));
                }
            }
            return Ok(None);
        }
        let direct = self.unique_origin(scopes, name)?;
        if matches!(direct, NavigationOrigin::Missing) {
            // An attribute declared on a possible supertype or subtype
            // is a valid observation when present.
            let mut candidates = Vec::new();
            for scope in scopes {
                candidates.extend(self.namespace.hierarchical_entities(scope)?);
            }
            Ok(self.unique_origin(&candidates, name)?.unique())
        } else {
            Ok(direct.unique())
        }
    }

    fn attribute(
        &self,
        scope: &Scope,
        expr: &Expression,
        read: NumericRead,
    ) -> Result<Value, SemanticError> {
        let Expression::QualifiableFactor { factor, qualifiers } = expr else {
            return Ok(Value::Unsupported);
        };
        let mut steps = Vec::new();
        match factor {
            QualifiableFactor::Reference(name) => {
                steps.push((None, name.as_str()));
            }
            QualifiableFactor::BuiltInConstant(BuiltInConstant::Self_) => {}
            _ => return Ok(Value::Unsupported),
        }
        let mut group = None;
        for qualifier in qualifiers {
            match qualifier {
                Qualifier::Group(name) if group.is_none() => {
                    group = Some(name.as_str());
                }
                Qualifier::Attribute(name) => {
                    steps.push((group.take(), name.as_str()));
                }
                _ => return Ok(Value::Unsupported),
            }
        }
        if group.is_some() || steps.is_empty() {
            return Ok(Value::Unsupported);
        }
        if let [(group, name)] = steps.as_slice() {
            return self.read(scope, *group, name, read);
        }
        self.attribute_path(scope, &steps, read)
    }

    fn attribute_path(
        &self,
        scope: &Scope,
        steps: &[(Option<&str>, &str)],
        mut read: NumericRead,
    ) -> Result<Value, SemanticError> {
        let mut scopes = vec![scope.clone()];
        let mut path = Vec::with_capacity(steps.len());
        for (index, (group, name)) in steps.iter().enumerate() {
            let origin = if index == 0 {
                self.namespace
                    .attribute_origin(scope, *group, name)?
                    .map(|origin| (scope.clone(), origin))
            } else {
                self.navigation_origin(&scopes, *group, name)?
            };
            let Some((owner, origin)) = origin else {
                return Ok(Value::Unsupported);
            };
            let Some((decl_scope, ty)) =
                self.namespace.attribute_type(&owner, &origin)?
            else {
                return Ok(Value::Unsupported);
            };
            let Some(attribute) = AttributeIdentity::from_origin(origin) else {
                return Ok(Value::Unsupported);
            };
            let group = group
                .map_or_else(|| attribute.entity().to_owned(), str::to_owned);
            path.push(PathAttribute { attribute, group });
            if index + 1 == steps.len() {
                if read == NumericRead::Value
                    && matches!(
                        self.simple_type(&decl_scope, ty)?,
                        Some(ast::SimpleType::Real { .. })
                    )
                {
                    read = NumericRead::RealValue;
                }
            } else {
                scopes = self.entity_scopes(&decl_scope, ty)?;
                if scopes.is_empty() {
                    return Ok(Value::Unsupported);
                }
            }
        }
        Ok(Value::Program(vec![Instruction::ReadPath(path, read)]))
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
