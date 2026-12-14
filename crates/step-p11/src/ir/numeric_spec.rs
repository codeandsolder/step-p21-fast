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
    ExpressionValue, NumericOperator, NumericRead, NumericUnary, NumericValue,
    SequenceKind, SequenceValue,
};

/// Numeric expression instructions resolve attribute names to original wire
/// slots.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Instruction {
    Constant(NumericValue),
    Text(String),
    Bits { bit_len: usize, bytes: Vec<u8> },
    RequireSequence(SequenceKind),
    ObserveSequence(NumericRead),
    Read(AttributeIdentity, NumericRead),
    ReadPath(Vec<Vec<PathAttribute>>),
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
    pub access: ValueAccess,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IndexSpec {
    pub index: Vec<Instruction>,
    pub lower: Vec<Instruction>,
}

/// A finite graph of type-directed qualifier operations. A recursive
/// SELECT alias can revisit a node without consuming another index.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ValueAccess {
    pub nodes: Vec<AccessNode>,
    pub root: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AccessNode {
    Read(NumericRead),
    Index {
        spec: IndexSpec,
        next: usize,
    },
    Range {
        begin: Vec<Instruction>,
        end: Vec<Instruction>,
        next: usize,
    },
    Select(Vec<(String, usize)>),
    Alias {
        keyword: String,
        next: usize,
    },
    Forward(usize),
    Unsupported,
}

struct AccessRequest {
    read: NumericRead,
    terminal: bool,
    scopes: HashSet<Scope>,
    nodes: Vec<AccessNode>,
    named: HashMap<(usize, usize), usize>,
}

impl AccessRequest {
    fn push(&mut self, node: AccessNode) -> usize {
        let index = self.nodes.len();
        self.nodes.push(node);
        index
    }

    fn finish(self, root: usize) -> Option<ValueAccess> {
        // A recursive cycle without a terminal read is not an indexable
        // value. Keep other alternatives, including back edges, intact.
        self.nodes
            .iter()
            .any(|node| matches!(node, AccessNode::Read(_)))
            .then_some(ValueAccess {
                nodes: self.nodes,
                root,
            })
    }
}

struct Subscript {
    begin: Vec<Instruction>,
    end: Option<Vec<Instruction>>,
}

struct AttributeStep<'a> {
    group: Option<&'a str>,
    name: &'a str,
    indices: Vec<(&'a Expression, Option<&'a Expression>)>,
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
            Some(ast::SimpleType::String_ { .. }) => compiler
                .sequence_derivation(scope, &attr.expr, SequenceKind::Text)?,
            Some(ast::SimpleType::Binary { .. }) => compiler
                .sequence_derivation(scope, &attr.expr, SequenceKind::Bits)?,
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
            Value::Known(ExpressionValue::Number(NumericValue::Integer(
                value,
            ))) => i64::try_from(value)
                .map(Self::Integer)
                .map_err(|_| invalid(expr)),
            Value::Known(ExpressionValue::Number(
                NumericValue::Indeterminate,
            )) => Ok(Self::Unbounded),
            Value::Known(_) => Err(invalid(expr)),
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
    Known(ExpressionValue),
    Program(Vec<Instruction>),
    Unsupported,
}

impl Value {
    const fn numeric(value: NumericValue) -> Self {
        Self::Known(ExpressionValue::Number(value))
    }

    fn require_sequence(
        self,
        kind: SequenceKind,
        expr: &Expression,
    ) -> Result<Self, SemanticError> {
        match self {
            Self::Known(value) => value
                .require_sequence(kind)
                .map(Self::Known)
                .map_err(|_| invalid(expr)),
            Self::Program(mut code) => {
                code.push(Instruction::RequireSequence(kind));
                Ok(Self::Program(code))
            }
            Self::Unsupported => Ok(Self::Unsupported),
        }
    }

    fn observe_sequence(
        self,
        read: NumericRead,
        expr: &Expression,
    ) -> Result<Self, SemanticError> {
        match self {
            Self::Known(value) => value
                .observe_sequence(read)
                .map(Self::Known)
                .map_err(|_| invalid(expr)),
            Self::Program(mut code) => {
                code.push(Instruction::ObserveSequence(read));
                Ok(Self::Program(code))
            }
            Self::Unsupported => Ok(Self::Unsupported),
        }
    }

    fn append(self, program: &mut Vec<Instruction>) {
        match self {
            Self::Known(ExpressionValue::Number(value)) => {
                program.push(Instruction::Constant(value));
            }
            Self::Known(ExpressionValue::Sequence(SequenceValue::Text(
                value,
            ))) => program.push(Instruction::Text(value.to_string())),
            Self::Known(ExpressionValue::Sequence(SequenceValue::Bits(
                value,
            ))) => program.push(Instruction::Bits {
                bit_len: value.bit_len(),
                bytes: value.bytes().to_vec(),
            }),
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

fn type_names(ty: &ast::Type) -> &[String] {
    match ty {
        ast::Type::Named(name) => std::slice::from_ref(name),
        ast::Type::Select { types, .. } => types,
        _ => &[],
    }
}

struct Compiler<'a, 'st> {
    namespace: &'a Namespace<'st>,
    active: HashSet<super::Path>,
    memo: HashMap<super::Path, Value>,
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
        self.constant_value(scope, name)?.map_or_else(
            || self.read(scope, None, name, NumericRead::Value),
            Ok,
        )
    }

    fn constant_value(
        &mut self,
        scope: &Scope,
        name: &str,
    ) -> Result<Option<Value>, SemanticError> {
        let Some((constant_path, constant)) =
            self.namespace.constant(scope, name)?
        else {
            return Ok(None);
        };
        if let Some(value) = self.memo.get(&constant_path) {
            return Ok(Some(value.clone()));
        }
        if !self.active.insert(constant_path.clone()) {
            return Err(SemanticError::CyclicConstant(
                constant_path.to_string(),
            ));
        }
        let constant_scope = &constant_path.scope;
        let ty = self.simple_type(constant_scope, &constant.ty)?;
        let value = match ty {
            Some(ast::SimpleType::String_ { .. }) => self.sequence_derivation(
                constant_scope,
                &constant.expr,
                SequenceKind::Text,
            )?,
            Some(ast::SimpleType::Binary { .. }) => self.sequence_derivation(
                constant_scope,
                &constant.expr,
                SequenceKind::Bits,
            )?,
            Some(ast::SimpleType::Integer) => self
                .compile(constant_scope, &constant.expr)?
                .unary(NumericUnary::RequireInteger, &constant.expr)?,
            Some(ast::SimpleType::Real { .. }) => self
                .compile(constant_scope, &constant.expr)?
                .unary(NumericUnary::ToReal, &constant.expr)?,
            Some(ast::SimpleType::Number) => {
                match self.compile(constant_scope, &constant.expr)? {
                    value @ (Value::Known(ExpressionValue::Number(_))
                    | Value::Unsupported) => value,
                    _ => return Err(invalid(&constant.expr)),
                }
            }
            _ => Value::Unsupported,
        };
        if matches!(value, Value::Program(_)) {
            return Err(invalid(&constant.expr));
        }
        self.active.remove(&constant_path);
        self.memo.insert(constant_path, value.clone());
        Ok(Some(value))
    }

    fn simple_type(
        &self,
        scope: &Scope,
        mut ty: &'st ast::Type,
    ) -> Result<Option<&'st ast::SimpleType>, SemanticError> {
        let mut seen = HashSet::new();
        let mut scope = scope.clone();
        while let ast::Type::Named(name) = ty {
            let (path, index) = self.namespace.resolve(&scope, name)?;
            if !seen.insert(index) {
                return Err(SemanticError::CyclicTypeAlias(path));
            }
            let Named::Type(declaration) = self.namespace.at(index)?.1 else {
                return Ok(None);
            };
            scope = path.scope;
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
                _ => return Err(SemanticError::ExpectedNamedType(path)),
            }
        }
        Ok(entities)
    }

    fn navigation_origins(
        &self,
        scopes: &[Scope],
        group: Option<&str>,
        name: &str,
    ) -> Result<Vec<(Scope, Origin)>, SemanticError> {
        let mut candidates = HashSet::new();
        for scope in scopes {
            if let Some(group) = group {
                if let Some(scope) = self.namespace.related_group(scope, group)
                {
                    candidates.insert(scope);
                }
            } else {
                candidates.extend(self.namespace.hierarchical_entities(scope)?);
            }
        }
        let mut result = Vec::new();
        for scope in candidates {
            let Some((_, entity)) = scope.last() else {
                continue;
            };
            let Some(schema) = scope.popped() else {
                continue;
            };
            if let Some(visible) =
                self.namespace.attribute_layouts(&schema)?.get(entity)
            {
                result.extend(
                    visible
                        .declared_origins(name)
                        .map(|origin| (scope.clone(), origin.clone())),
                );
            }
        }
        Ok(result)
    }

    fn index_program(
        &mut self,
        scope: &Scope,
        expr: &Expression,
    ) -> Result<Option<Vec<Instruction>>, SemanticError> {
        let value = self
            .compile(scope, expr)?
            .unary(NumericUnary::RequireInteger, expr)?;
        if matches!(value, Value::Unsupported) {
            return Ok(None);
        }
        let mut program = Vec::new();
        value.append(&mut program);
        Ok(Some(program))
    }

    fn value_access(
        &mut self,
        scope: &Scope,
        ty: &'st ast::Type,
        programs: &[Subscript],
        request: &mut AccessRequest,
    ) -> Result<usize, SemanticError> {
        let Some((subscript, remaining)) = programs.split_first() else {
            let read = if request.terminal
                && request.read == NumericRead::Value
                && matches!(
                    self.simple_type(scope, ty)?,
                    Some(ast::SimpleType::Real { .. })
                ) {
                NumericRead::RealValue
            } else {
                request.read
            };
            if !request.terminal {
                request.scopes.extend(self.entity_scopes(scope, ty)?);
            }
            return Ok(request.push(AccessNode::Read(read)));
        };
        let node = match ty {
            ast::Type::Named(name) => {
                let (path, id) = self.namespace.resolve(scope, name)?;
                let Named::Type(declaration) = self.namespace.at(id)?.1 else {
                    return Ok(request.push(AccessNode::Unsupported));
                };
                let next = self.named_access(
                    id,
                    &path.scope,
                    &declaration.underlying_type,
                    programs,
                    request,
                )?;
                if self
                    .select_alias(&path.scope, &declaration.underlying_type)?
                {
                    AccessNode::Alias {
                        keyword: path.name,
                        next,
                    }
                } else {
                    return Ok(next);
                }
            }
            ast::Type::Select { types, .. } => {
                self.select_access(scope, types, programs, request)?
            }
            _ => {
                if let Some(end) = &subscript.end {
                    if !matches!(
                        ty,
                        ast::Type::Simple(
                            ast::SimpleType::String_ { .. }
                                | ast::SimpleType::Binary { .. }
                        )
                    ) {
                        return Ok(request.push(AccessNode::Unsupported));
                    }
                    let next =
                        self.value_access(scope, ty, remaining, request)?;
                    return Ok(request.push(AccessNode::Range {
                        begin: subscript.begin.clone(),
                        end: end.clone(),
                        next,
                    }));
                }
                let (base, lower) = match ty {
                    ast::Type::Simple(
                        ast::SimpleType::String_ { .. }
                        | ast::SimpleType::Binary { .. },
                    ) => (
                        ty,
                        vec![Instruction::Constant(NumericValue::Integer(1))],
                    ),
                    ast::Type::List { base, .. } => (
                        base.as_ref(),
                        vec![Instruction::Constant(NumericValue::Integer(1))],
                    ),
                    ast::Type::Array {
                        base,
                        bound: Some(bound),
                        ..
                    } => {
                        let Some(lower) =
                            self.index_program(scope, &bound.lower)?
                        else {
                            return Ok(request.push(AccessNode::Unsupported));
                        };
                        (base.as_ref(), lower)
                    }
                    _ => return Ok(request.push(AccessNode::Unsupported)),
                };
                let next =
                    self.value_access(scope, base, remaining, request)?;
                AccessNode::Index {
                    spec: IndexSpec {
                        index: subscript.begin.clone(),
                        lower,
                    },
                    next,
                }
            }
        };
        Ok(request.push(node))
    }

    fn named_access(
        &mut self,
        id: usize,
        scope: &Scope,
        ty: &'st ast::Type,
        programs: &[Subscript],
        request: &mut AccessRequest,
    ) -> Result<usize, SemanticError> {
        let key = (id, programs.len());
        if let Some(&node) = request.named.get(&key) {
            return Ok(node);
        }
        let node = request.push(AccessNode::Unsupported);
        request.named.insert(key, node);
        let next = self.value_access(scope, ty, programs, request)?;
        request.nodes[node] = AccessNode::Forward(next);
        Ok(node)
    }

    /// Only aliases of SELECT declarations require an additional wire
    /// identity before dispatching their payload.
    fn select_alias(
        &self,
        scope: &Scope,
        ty: &'st ast::Type,
    ) -> Result<bool, SemanticError> {
        let ast::Type::Named(_) = ty else {
            return Ok(false);
        };
        let mut scope = scope.clone();
        let mut ty = ty;
        let mut seen = HashSet::new();
        while let ast::Type::Named(name) = ty {
            let (path, id) = self.namespace.resolve(&scope, name)?;
            if !seen.insert(id) {
                return Err(SemanticError::CyclicTypeAlias(path));
            }
            let Named::Type(declaration) = self.namespace.at(id)?.1 else {
                return Ok(false);
            };
            scope = path.scope;
            ty = &declaration.underlying_type;
        }
        Ok(matches!(ty, ast::Type::Select { .. }))
    }

    fn select_access(
        &mut self,
        scope: &Scope,
        types: &[String],
        programs: &[Subscript],
        request: &mut AccessRequest,
    ) -> Result<AccessNode, SemanticError> {
        let mut pending = types
            .iter()
            .map(|name| self.namespace.resolve(scope, name))
            .collect::<Result<Vec<_>, _>>()?;
        let mut seen = HashSet::new();
        let mut alternatives = Vec::new();
        while let Some((path, id)) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Named::Type(declaration) = self.namespace.at(id)?.1 else {
                continue;
            };
            if let ast::Type::Select { types, .. } =
                &declaration.underlying_type
            {
                for name in types {
                    pending.push(self.namespace.resolve(&path.scope, name)?);
                }
            } else {
                let node = self.named_access(
                    id,
                    &path.scope,
                    &declaration.underlying_type,
                    programs,
                    request,
                )?;
                alternatives.push((path.name, node));
            }
        }
        alternatives.sort_unstable();
        Ok(AccessNode::Select(alternatives))
    }

    fn path_candidate(
        &mut self,
        owner: &Scope,
        origin: Origin,
        read: NumericRead,
        terminal: bool,
        programs: &[Subscript],
        next: &mut HashSet<Scope>,
    ) -> Result<Option<PathAttribute>, SemanticError> {
        let Some((decl_scope, ty)) =
            self.namespace.attribute_type(owner, &origin)?
        else {
            return Ok(None);
        };
        let Some(attribute) = AttributeIdentity::from_origin(origin) else {
            return Ok(None);
        };
        let Some((_, group)) = owner.last() else {
            return Ok(None);
        };
        let type_scope = decl_scope.entity(attribute.entity());
        let mut request = AccessRequest {
            read,
            terminal,
            scopes: HashSet::new(),
            nodes: Vec::new(),
            named: HashMap::new(),
        };
        let root =
            self.value_access(&type_scope, ty, programs, &mut request)?;
        next.extend(request.scopes.iter().cloned());
        let Some(access) = request.finish(root) else {
            return Ok(None);
        };
        Ok(Some(PathAttribute {
            attribute,
            group: group.to_owned(),
            access,
        }))
    }

    fn attribute(
        &mut self,
        scope: &Scope,
        expr: &Expression,
        read: NumericRead,
    ) -> Result<Value, SemanticError> {
        let Expression::QualifiableFactor { factor, qualifiers } = expr else {
            return Ok(Value::Unsupported);
        };
        let mut steps = Vec::new();
        match factor {
            QualifiableFactor::Reference(name) => steps.push(AttributeStep {
                group: None,
                name,
                indices: Vec::new(),
            }),
            QualifiableFactor::BuiltInConstant(BuiltInConstant::Self_) => {}
            _ => return Ok(Value::Unsupported),
        }
        let mut group = None;
        for qualifier in qualifiers {
            match qualifier {
                Qualifier::Group(name) if group.is_none() => {
                    group = Some(name.as_str());
                }
                Qualifier::Attribute(name) => steps.push(AttributeStep {
                    group: group.take(),
                    name,
                    indices: Vec::new(),
                }),
                Qualifier::Index(expr) if group.is_none() => {
                    let Some(step) = steps.last_mut() else {
                        return Ok(Value::Unsupported);
                    };
                    step.indices.push((expr, None));
                }
                Qualifier::Range { begin, end } if group.is_none() => {
                    let Some(step) = steps.last_mut() else {
                        return Ok(Value::Unsupported);
                    };
                    step.indices.push((begin, Some(end)));
                }
                _ => return Ok(Value::Unsupported),
            }
        }
        if group.is_some() || steps.is_empty() {
            return Ok(Value::Unsupported);
        }
        if let [step] = steps.as_slice()
            && step.indices.is_empty()
        {
            return self.read(scope, step.group, step.name, read);
        }
        self.attribute_path(scope, &steps, read)
    }

    fn attribute_path(
        &mut self,
        scope: &Scope,
        steps: &[AttributeStep<'_>],
        read: NumericRead,
    ) -> Result<Value, SemanticError> {
        let mut scopes = vec![scope.clone()];
        let mut path = Vec::with_capacity(steps.len());
        for (index, step) in steps.iter().enumerate() {
            let origins = if index == 0 {
                self.namespace
                    .attribute_origin(scope, step.group, step.name)?
                    .map(|origin| (scope.clone(), origin))
                    .into_iter()
                    .collect()
            } else {
                self.navigation_origins(&scopes, step.group, step.name)?
            };
            let mut programs = Vec::new();
            for (begin, end) in &step.indices {
                let Some(program) = self.index_program(scope, begin)? else {
                    return Ok(Value::Unsupported);
                };
                let end = if let Some(end) = end {
                    let Some(program) = self.index_program(scope, end)? else {
                        return Ok(Value::Unsupported);
                    };
                    Some(program)
                } else {
                    None
                };
                programs.push(Subscript {
                    begin: program,
                    end,
                });
            }
            let terminal = index + 1 == steps.len();
            let mut next = HashSet::new();
            let mut candidates = Vec::new();
            for (owner, origin) in origins {
                if let Some(candidate) = self.path_candidate(
                    &owner, origin, read, terminal, &programs, &mut next,
                )? {
                    candidates.push(candidate);
                } else {
                    return Ok(Value::Unsupported);
                }
            }
            if candidates.is_empty() || (!terminal && next.is_empty()) {
                return Ok(Value::Unsupported);
            }
            candidates.sort_unstable();
            candidates.dedup();
            path.push(candidates);
            scopes = next.into_iter().collect();
        }
        Ok(Value::Program(vec![Instruction::ReadPath(path)]))
    }

    fn compile(
        &mut self,
        scope: &Scope,
        expr: &Expression,
    ) -> Result<Value, SemanticError> {
        match expr {
            Expression::Literal(Literal::Integer(value)) => {
                Ok(Value::numeric(NumericValue::Integer(i128::from(*value))))
            }
            Expression::Literal(Literal::Real(value)) => {
                NumericValue::real(*value)
                    .map(Value::numeric)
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
                Ok(Value::numeric(NumericValue::Indeterminate))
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

    fn sequence_derivation(
        &mut self,
        scope: &Scope,
        expr: &Expression,
        kind: SequenceKind,
    ) -> Result<Value, SemanticError> {
        self.sequence_expression(scope, expr, kind)?
            .require_sequence(kind, expr)
    }

    fn sequence_expression(
        &mut self,
        scope: &Scope,
        expr: &Expression,
        kind: SequenceKind,
    ) -> Result<Value, SemanticError> {
        match expr {
            Expression::Literal(Literal::String(value))
                if kind == SequenceKind::Text =>
            {
                Ok(Value::Known(ExpressionValue::Sequence(
                    SequenceValue::Text(value.as_str().into()),
                )))
            }
            Expression::Literal(Literal::Binary(value))
                if kind == SequenceKind::Bits =>
            {
                let value = step_p21::primitive::Binary::from_bits(
                    value.len(),
                    value.iter().copied(),
                )
                .map_err(|_| invalid(expr))?;
                Ok(Value::Known(ExpressionValue::Sequence(
                    SequenceValue::Bits(value.into()),
                )))
            }
            Expression::QualifiableFactor {
                factor:
                    QualifiableFactor::BuiltInConstant(
                        BuiltInConstant::Indeterminate,
                    ),
                qualifiers,
            } if qualifiers.is_empty() => {
                Ok(Value::numeric(NumericValue::Indeterminate))
            }
            Expression::Binary {
                op: BinaryOperator::Add,
                arg1,
                arg2,
            } => self.sequence_expression(scope, arg1, kind)?.binary(
                NumericOperator::Add,
                self.sequence_expression(scope, arg2, kind)?,
                expr,
            ),
            Expression::QualifiableFactor {
                factor: QualifiableFactor::Reference(name),
                qualifiers,
            } if qualifiers.is_empty() => {
                if let Some(value) = self.constant_value(scope, name)? {
                    return value.require_sequence(kind, expr);
                }
                self.attribute(scope, expr, NumericRead::Sequence(kind))
            }
            Expression::QualifiableFactor { .. } => {
                self.attribute(scope, expr, NumericRead::Sequence(kind))
            }
            _ => Ok(Value::Unsupported),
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
        let observed = self.attribute(scope, arg, read)?;
        if !matches!(observed, Value::Unsupported) {
            return Ok(observed);
        }
        let kind = match read {
            NumericRead::Length => SequenceKind::Text,
            NumericRead::BitLength => SequenceKind::Bits,
            _ => return Ok(Value::Unsupported),
        };
        self.sequence_expression(scope, arg, kind)?
            .observe_sequence(read, expr)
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
