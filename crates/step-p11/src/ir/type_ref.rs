use super::{
    Constraints, Legalize, SemanticError,
    namespace::{Named, Namespace},
    scope::{Path, Scope, ScopeType},
};
use crate::ast;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SimpleType(pub ast::SimpleType);

impl Legalize for SimpleType {
    type Input = ast::SimpleType;

    fn legalize(
        _ns: &Namespace,
        _ss: &Constraints,
        _scope: &Scope,
        input: &Self::Input,
    ) -> Result<Self, SemanticError> {
        Ok(Self(*input))
    }
}

/// A bound that can be checked statically, is unbounded, or requires EXPRESS
/// evaluation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BoundValue {
    Integer(i64),
    Unbounded,
    Dynamic(String),
}

impl BoundValue {
    fn from_expression(expr: &ast::Expression) -> Result<Self, SemanticError> {
        use ast::{BuiltInConstant, Expression, QualifiableFactor};
        if matches!(expr, Expression::QualifiableFactor { factor: QualifiableFactor::BuiltInConstant(BuiltInConstant::Indeterminate), qualifiers } if qualifiers.is_empty())
        {
            Ok(Self::Unbounded)
        } else if let Some(value) = integer_expression(expr)? {
            i64::try_from(value)
                .map(Self::Integer)
                .map_err(|_| invalid_bound(expr))
        } else {
            Ok(Self::Dynamic(format!("{expr:?}")))
        }
    }
}

fn invalid_bound(expr: &ast::Expression) -> SemanticError {
    SemanticError::UnsupportedConstruct {
        context: "aggregate bound integer evaluation",
        detail: format!("{expr:?}"),
    }
}

fn integer_expression(
    expr: &ast::Expression,
) -> Result<Option<i128>, SemanticError> {
    use ast::{BinaryOperator, Expression, Literal, UnaryOperator};
    let checked = |value: Option<i128>| {
        value.map(Some).ok_or_else(|| invalid_bound(expr))
    };
    match expr {
        Expression::Literal(Literal::Integer(value)) => {
            Ok(Some(i128::from(*value)))
        }
        Expression::Literal(_) => Err(invalid_bound(expr)),
        Expression::Unary { op, arg } => {
            let Some(value) = integer_expression(arg)? else {
                return Ok(None);
            };
            match op {
                UnaryOperator::Plus => Ok(Some(value)),
                UnaryOperator::Minus => checked(value.checked_neg()),
                UnaryOperator::Not => Err(invalid_bound(expr)),
            }
        }
        Expression::Binary { op, arg1, arg2 }
            if matches!(
                op,
                BinaryOperator::Add
                    | BinaryOperator::Sub
                    | BinaryOperator::Mul
                    | BinaryOperator::Power
            ) =>
        {
            let (Some(lhs), Some(rhs)) =
                (integer_expression(arg1)?, integer_expression(arg2)?)
            else {
                return Ok(None);
            };
            match op {
                BinaryOperator::Add => checked(lhs.checked_add(rhs)),
                BinaryOperator::Sub => checked(lhs.checked_sub(rhs)),
                BinaryOperator::Mul => checked(lhs.checked_mul(rhs)),
                BinaryOperator::Power => checked(
                    u32::try_from(rhs)
                        .ok()
                        .and_then(|power| lhs.checked_pow(power)),
                ),
                _ => Ok(None),
            }
        }
        _ => Ok(None),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Bound {
    pub lower: BoundValue,
    pub upper: BoundValue,
}

impl TryFrom<&ast::Bound> for Bound {
    type Error = SemanticError;

    fn try_from(bound: &ast::Bound) -> Result<Self, Self::Error> {
        Ok(Self {
            lower: BoundValue::from_expression(&bound.lower)?,
            upper: BoundValue::from_expression(&bound.upper)?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AggregateKind {
    List,
    Set,
    Bag,
    Array,
}

impl Bound {
    fn validate(&self, kind: AggregateKind) -> Result<(), SemanticError> {
        use BoundValue::{Integer, Unbounded};
        let invalid = matches!(self.lower, Unbounded)
            || (kind == AggregateKind::Array
                && matches!(self.upper, Unbounded))
            || (kind != AggregateKind::Array
                && (matches!(self.lower, Integer(n) if n < 0)
                    || matches!(self.upper, Integer(n) if n < 0)))
            || matches!((&self.lower, &self.upper), (Integer(lower), Integer(upper)) if upper < lower);
        if invalid {
            return Err(SemanticError::UnsupportedConstruct {
                context: "aggregate bounds",
                detail: format!("{kind:?} {self:?}"),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TypeRef {
    SimpleType(SimpleType),
    Named {
        name: String,

        /// Scope where the named type is declared
        scope: Scope,

        /// True if the underlying type of named type is a simple type:
        ///
        /// ```text
        /// TYPE a = INTEGER; ENDTYPE;
        /// TYPE b = a; ENDTYPE;
        /// ```
        ///
        /// Then both `a` and `b` are simple.
        is_simple: bool,
        /// Enumeration, declared by `TYPE a = ENUMERATION OF (..); END_TYPE;`.
        is_enumerate: bool,
    },

    /* Declared as `ENTITY` */
    Entity {
        name: String,
        scope: Scope,
        is_supertype: bool,
    },

    Aggregate {
        kind: AggregateKind,
        base: Box<Self>,
        bound: Option<Bound>,
        unique: bool,
        optional: bool,
    },
}

impl TypeRef {
    /// Returns `true` iff `self` is:
    /// - a simple type,
    /// - a named type whose underlying type is simple, or,
    /// - a set or list of a type `x` such that `x.is_simple() == true`.
    #[must_use = "the predicate distinguishes simple type references"]
    pub fn is_simple(&self) -> bool {
        match self {
            Self::SimpleType(..) => true,
            Self::Named { is_simple, .. } => *is_simple,
            Self::Aggregate { base, .. } => base.is_simple(),
            Self::Entity { .. } => false,
        }
    }

    ///
    /// # Errors
    /// Returns a semantic analysis error if types, entities, or constraints
    /// cannot be resolved.
    pub fn from_path(
        ns: &Namespace,
        ss: &Constraints,
        path: &Path,
    ) -> Result<Self, SemanticError> {
        match path.ty {
            ScopeType::Entity => {
                let is_supertype = ss.is_supertype(path);
                Ok(Self::Entity {
                    name: path.name.clone(),
                    scope: path.scope.clone(),
                    is_supertype,
                })
            }
            ScopeType::Type => {
                let mut p = path.clone();
                let mut visited = std::collections::HashSet::new();
                let is_simple = loop {
                    let (declaration, index) = ns.get(&p)?;
                    match declaration {
                        Named::Type(ast::TypeDecl {
                            underlying_type, ..
                        }) => match underlying_type {
                            // Enumeration e.g.
                            //
                            // ```
                            // TYPE null_style = ENUMERATION OF (null); END_TYPE;
                            // ```
                            //
                            // should be simple because it will be expressed as
                            // single integer.
                            ast::Type::Simple(_)
                            | ast::Type::Enumeration { .. } => break true,
                            ast::Type::Named(name) => {
                                if !visited.insert(index) {
                                    return Err(
                                        SemanticError::CyclicTypeAlias(p),
                                    );
                                }
                                p = ns.resolve(&p.scope, name)?.0;
                            }
                            _ => break false,
                        },
                        Named::Entity(_) => break false,
                    }
                };
                let is_enumerate = match ns.get(path)?.0 {
                    Named::Type(ast::TypeDecl {
                        underlying_type, ..
                    }) => match underlying_type {
                        // Enumeration e.g.
                        //
                        // ```
                        // TYPE null_style = ENUMERATION OF (null); END_TYPE;
                        // ```
                        //
                        // should be simple because it will be expressed as
                        // single integer.
                        ast::Type::Enumeration { .. } => true,
                        _ => false,
                    },
                    Named::Entity(_) => false,
                };
                Ok(Self::Named {
                    scope: path.scope.clone(),
                    name: path.name.clone(),
                    is_simple,
                    is_enumerate,
                })
            }
            other => Err(SemanticError::UnsupportedConstruct {
                context: "scope kind in type reference",
                detail: format!("{other:?}"),
            }),
        }
    }
}

impl Legalize for TypeRef {
    type Input = ast::Type;

    fn legalize(
        ns: &Namespace,
        ss: &Constraints,
        scope: &Scope,
        ty: &ast::Type,
    ) -> Result<Self, SemanticError> {
        use ast::Type::{Array, Bag, List, Named, Set, Simple};
        Ok(match ty {
            Simple(ty) => Self::SimpleType(SimpleType(*ty)),
            Named(name) => {
                let (path, _index) = ns.resolve(scope, name)?;
                Self::from_path(ns, ss, &path)?
            }
            Set { base, bound }
            | Bag { base, bound }
            | List { base, bound, .. }
            | Array { base, bound, .. } => {
                let (kind, unique, optional) = match ty {
                    Set { .. } => (AggregateKind::Set, true, false),
                    Bag { .. } => (AggregateKind::Bag, false, false),
                    List { unique, .. } => {
                        (AggregateKind::List, *unique, false)
                    }
                    Array {
                        unique, optional, ..
                    } => (AggregateKind::Array, *unique, *optional),
                    _ => unreachable!(),
                };
                let bound = bound.as_ref().map(Bound::try_from).transpose()?;
                if let Some(bound) = &bound {
                    bound.validate(kind)?;
                }
                Self::Aggregate {
                    kind,
                    unique,
                    optional,
                    bound,
                    base: Box::new(Self::legalize(ns, ss, scope, base)?),
                }
            }
            unsupported => {
                return Err(SemanticError::UnsupportedConstruct {
                    context: "attribute type",
                    detail: format!("{unsupported:?}"),
                });
            }
        })
    }
}

#[cfg(test)]
mod alias_cycle_tests {
    use crate::{
        ast::SyntaxTree,
        ir::{IR, SemanticError},
    };

    #[test]
    fn aggregate_bounds_retain_kind_and_signed_indices() {
        use super::{AggregateKind, Bound, BoundValue, TypeRef};
        use crate::ir::TypeDecl;
        let tree = SyntaxTree::parse("SCHEMA(*header*) s; TYPE numbers = LIST [1+1:2**3] OF INTEGER; END_TYPE; TYPE alias_numbers = numbers; END_TYPE; ENTITY item; indexed : ARRAY [-2:1] OF OPTIONAL UNIQUE INTEGER; END_ENTITY; END_SCHEMA;").unwrap();
        let ir = IR::from_syntax_tree(&tree).unwrap();
        let TypeDecl::Rename(numbers) = &ir.schemas[0].types[0] else {
            panic!("expected aggregate type")
        };
        assert!(matches!(
            &numbers.ty,
            TypeRef::Aggregate {
                kind: AggregateKind::List,
                bound: Some(Bound {
                    lower: BoundValue::Integer(2),
                    upper: BoundValue::Integer(8)
                }),
                ..
            }
        ));
        assert!(matches!(
            &ir.schemas[0].entities[0].attributes[0].ty,
            TypeRef::Aggregate {
                kind: AggregateKind::Array,
                bound: Some(Bound {
                    lower: BoundValue::Integer(-2),
                    upper: BoundValue::Integer(1)
                }),
                optional: true,
                unique: true,
                ..
            }
        ));
    }

    #[test]
    fn static_bounds_keep_large_integers_and_signed_minimum_exact() {
        use super::{AggregateKind, Bound, BoundValue, TypeRef};
        let source = "SCHEMA s; ENTITY item; a : LIST [9007199254740993:9007199254740994] OF INTEGER; b : ARRAY [-9223372036854775808:-9223372036854775807] OF INTEGER; END_ENTITY; END_SCHEMA;";
        let tree = SyntaxTree::parse(source).unwrap();
        let ir = IR::from_syntax_tree(&tree).unwrap();
        let attributes = &ir.schemas[0].entities[0].attributes;
        assert!(matches!(
            &attributes[0].ty,
            TypeRef::Aggregate {
                kind: AggregateKind::List,
                bound: Some(Bound {
                    lower: BoundValue::Integer(9_007_199_254_740_993),
                    upper: BoundValue::Integer(9_007_199_254_740_994)
                }),
                ..
            }
        ));
        assert!(matches!(
            &attributes[1].ty,
            TypeRef::Aggregate {
                kind: AggregateKind::Array,
                bound: Some(Bound {
                    lower: BoundValue::Integer(i64::MIN),
                    upper: BoundValue::Integer(-9_223_372_036_854_775_807)
                }),
                ..
            }
        ));
    }

    #[test]
    fn invalid_static_bounds_are_semantic_errors() {
        for ty in [
            "LIST [-1:3] OF INTEGER",
            "SET [4:3] OF INTEGER",
            "BAG [?:4] OF INTEGER",
            "ARRAY [0:?] OF INTEGER",
            "LIST [0:9223372036854775808] OF INTEGER",
            "LIST [0:2**128] OF INTEGER",
            "LIST [0:1.5] OF INTEGER",
        ] {
            let input = format!(
                "SCHEMA s; ENTITY item; values : {ty}; END_ENTITY; END_SCHEMA;"
            );
            let tree = SyntaxTree::parse(&input).unwrap();
            assert!(IR::from_syntax_tree(&tree).is_err(), "{ty}");
        }
    }

    #[test]
    fn alias_cycles_fail_instead_of_looping() {
        for input in [
            "SCHEMA s; TYPE a = a; END_TYPE; END_SCHEMA;",
            "SCHEMA s; TYPE a = b; END_TYPE; TYPE b = a; END_TYPE; END_SCHEMA;",
        ] {
            let tree = SyntaxTree::parse(input).unwrap();
            assert!(matches!(
                IR::from_syntax_tree(&tree),
                Err(SemanticError::CyclicTypeAlias(_))
            ));
        }
    }

    #[test]
    fn acyclic_alias_chains_are_valid() {
        let tree = SyntaxTree::parse("SCHEMA s; TYPE a = b; END_TYPE; TYPE b = c; END_TYPE; TYPE c = INTEGER; END_TYPE; END_SCHEMA;").unwrap();
        assert!(IR::from_syntax_tree(&tree).is_ok());
    }
}
